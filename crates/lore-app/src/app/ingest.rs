use super::*;

impl LoreApp {
    pub(crate) fn queue_ingest(&mut self, path: PathBuf) {
        let parent_name = path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str());
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let subject = parent_name
            .and_then(lore_core::infer_subject)
            .or_else(|| stem.and_then(lore_core::infer_subject))
            .unwrap_or_default();
        let grades = parent_name
            .map(lore_core::infer_grades_from_category)
            .unwrap_or_default();
        self.queue_ingest_with(
            path,
            subject,
            grades,
            String::new(),
            String::new(),
            None,
            None,
            false,
        );
    }

    /// Re-run extraction for a book from its vault copy. The source hash makes
    /// this idempotent, and `force` bypasses the "already ready" shortcut.
    pub(crate) fn reingest_book(&mut self, book: &Book) {
        let lang = self.ui_language;
        if self.jobs.iter().any(|job| job.state == JobState::Running) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis der laufende Auftrag beendet ist",
                    "Wait for the running job to finish first",
                ),
                true,
            );
            return;
        }
        let book_dir = self.vault.book_dir(&book.slug);
        let source = match self.vault.book_source(&book.slug) {
            Ok(path) => path,
            Err(error) => {
                self.set_toast(error.to_string(), true);
                return;
            }
        };
        if !source.is_file() {
            self.set_toast(
                t(
                    lang,
                    "Die Tresor-Kopie dieses Materials fehlt",
                    "The vault copy of this material is missing",
                ),
                true,
            );
            return;
        }
        // Preserve a partial ingest range recorded by the original extraction.
        let pages = if lore_core::SourceFormat::from_path(&source).ok()
            == Some(lore_core::SourceFormat::Docx)
        {
            None
        } else {
            std::fs::read_to_string(book_dir.join("meta.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|meta| {
                    let first = meta.get("first_page")?.as_u64()? as u32;
                    let last = meta.get("last_page")?.as_u64()? as u32;
                    Some((first, last))
                })
        };
        self.queue_ingest_with(
            source,
            book.subject.clone(),
            book.effective_grades(),
            book.material_type.clone(),
            book.language.clone(),
            Some(book.title.clone()),
            pages,
            true,
        );
        self.screen = Screen::Jobs;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_ingest_with(
        &mut self,
        path: PathBuf,
        subject: String,
        grades: Vec<u8>,
        material_type: String,
        language: String,
        title: Option<String>,
        pages: Option<(u32, u32)>,
        force: bool,
    ) {
        let lang = self.ui_language;
        if !self.deleting_models.is_empty()
            || !self.semantic_tag_jobs.is_empty()
            || self.model_job_running()
        {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Modellaufgabe beendet ist",
                    "Wait for current model work to finish",
                ),
                true,
            );
            return;
        }
        if !self.sidecar.available() {
            self.set_toast(
                t(
                    lang,
                    "Kein Python 3.11+ mit PyMuPDF gefunden. Führe unter macOS scripts/setup-macos.sh aus oder setze LORE_PYTHON / erstelle sidecar/.venv.",
                    "No Python 3.11+ with PyMuPDF found. On macOS run scripts/setup-macos.sh, or set LORE_PYTHON / create sidecar/.venv.",
                ),
                true,
            );
            return;
        }

        self.invalidate_search();
        let run = self.next_run;
        self.next_run += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_jobs.insert(run, cancel.clone());

        let job_title = title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("Untitled")
                    .replace(['_', '-'], " ")
            });

        self.jobs.insert(
            0,
            JobView {
                run,
                title: job_title,
                progress: 0.0,
                page: 0,
                total: 0,
                state: JobState::Running,
                message: "queued".to_string(),
            },
        );

        let mut request = IngestRequest::new(&path);
        request.title = title;
        request.subject = subject;
        request.grade = grades.first().copied();
        request.grades = grades;
        request.material_type = material_type;
        request.language = language;
        request.dpi = self.vault_config.dpi;
        request.ocr_dpi = self.vault_config.ocr_dpi;
        request.page_images = self.vault_config.page_images;
        request.figures = self.vault_config.figures;
        // The pipeline resolves the saved book override before the vault default.
        request.docling_device = self.vault_config.docling_device.clone();
        request.docling_ocr = self.vault_config.docling_ocr.clone();
        request.ocr_language = self.vault_config.resolved_ocr_language();
        request.first_page = pages.map(|(first, _)| first);
        request.last_page = pages.map(|(_, last)| last);
        request.force = force;
        request.cancel = Some(cancel.clone());

        let vault = self.vault.clone();
        let sidecar = self.sidecar.clone();
        let tx = self.tx.clone();
        let embedding_model = self.vault_config.embedding_model.clone();
        let models_dir = self.models_dir.clone();
        let cancel_for_thread = cancel.clone();

        std::thread::spawn(move || {
            let _serial = INGEST_SERIAL
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let store = match Store::open(vault.db_path()) {
                Ok(store) => store,
                Err(error) => {
                    let _ = tx.send(UiEvent::Failed {
                        run,
                        message: error.to_string(),
                    });
                    return;
                }
            };

            let result = {
                let mut emit = |event: PipelineEvent| {
                    let mapped = match event {
                        PipelineEvent::StageStarted { stage, .. } => {
                            UiEvent::StageStarted { run, stage }
                        }
                        PipelineEvent::StageFinished { message, .. } => {
                            UiEvent::StageFinished { run, message }
                        }
                        PipelineEvent::Extract { event, .. } => UiEvent::Extract { run, event },
                        PipelineEvent::AlreadyPresent { title, .. } => {
                            UiEvent::AlreadyPresent { run, title }
                        }
                        PipelineEvent::Finished { .. } => UiEvent::StageFinished {
                            run,
                            message: "indexed".to_string(),
                        },
                        PipelineEvent::Failed { message, .. } => UiEvent::Failed { run, message },
                    };
                    let _ = tx.send(mapped);
                };

                ingest(&vault, &store, &sidecar, &request, &mut emit)
            };

            match result {
                Ok(book_id) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::Canceled { run });
                        return;
                    }
                    let mut note = if lore_infer::default_llama_server().is_none() {
                        "keyword index only · no llama.cpp runtime".to_string()
                    } else if models::by_id(&embedding_model)
                        .is_none_or(|spec| !spec.installed(&models_dir))
                    {
                        "keyword index only · embedding model not installed".to_string()
                    } else {
                        "keyword index only".to_string()
                    };

                    // Embed straight after ingest when the selected model is
                    // installed. Embedding is still a cache: a failure leaves
                    // the keyword index usable.
                    if let Some(book) = store.get_book(book_id).ok().flatten() {
                        let spec = models::by_id(&embedding_model);
                        if let Some(spec) = spec.filter(|spec| spec.installed(&models_dir))
                            && let Some(binary) = lore_infer::default_llama_server()
                        {
                            let _ = store.begin_stage(book_id, lore_core::Stage::Embed);
                            let _ = tx.send(UiEvent::ModelJob {
                                run,
                                progress: 0.0,
                                message: format!("loading {}", spec.label),
                            });
                            let options =
                                server_options(spec, lore_infer::Mode::Embedding, &models_dir);
                            match lore_infer::LlamaServer::start_with_options(
                                &binary,
                                &spec.path(&models_dir),
                                &options,
                            ) {
                                Ok(server) => {
                                    if cancel_for_thread.load(Ordering::Relaxed) {
                                        let _ = store.finish_stage(
                                            book_id,
                                            lore_core::Stage::Embed,
                                            lore_core::StageStatus::Failed,
                                            Some("Canceled by user"),
                                            None,
                                        );
                                        let _ = tx.send(UiEvent::Canceled { run });
                                        return;
                                    }
                                    let embedding = lore_extract::LlamaServerEmbedding {
                                        server: &server,
                                        document_prefix: &spec.server.document_prefix,
                                    };
                                    match lore_extract::embed_book_with_cancel(
                                        &embedding,
                                        &store,
                                        &vault,
                                        &book,
                                        &spec.id,
                                        Some(&cancel_for_thread),
                                        &mut |progress, message| {
                                            let _ = tx.send(UiEvent::ModelJob {
                                                run,
                                                progress,
                                                message: message.to_string(),
                                            });
                                        },
                                    ) {
                                        Ok(outcome) => {
                                            note = format!("{} passages indexed", outcome.chunks);
                                        }
                                        Err(error) => {
                                            let canceled =
                                                cancel_for_thread.load(Ordering::Relaxed);
                                            let message = if canceled {
                                                "Canceled by user"
                                            } else {
                                                "embedding failed"
                                            };
                                            let _ = store.finish_stage(
                                                book_id,
                                                lore_core::Stage::Embed,
                                                lore_core::StageStatus::Failed,
                                                Some(message),
                                                None,
                                            );
                                            if canceled {
                                                let _ = tx.send(UiEvent::Canceled { run });
                                                return;
                                            }
                                            note = format!("embedding skipped: {error}");
                                        }
                                    }
                                }
                                Err(error) => {
                                    let _ = store.finish_stage(
                                        book_id,
                                        lore_core::Stage::Embed,
                                        lore_core::StageStatus::Failed,
                                        Some(&error.to_string()),
                                        None,
                                    );
                                    note = format!("embedding skipped: {error}");
                                }
                            }
                        }
                    }

                    if let Some(book) = store.get_book(book_id).ok().flatten() {
                        let _ = tx.send(UiEvent::Finished {
                            run,
                            pages: book.page_count,
                            chunks: book.chunk_count,
                            figures: book.figure_count,
                        });
                        let _ = tx.send(UiEvent::StageFinished {
                            run,
                            message: format!(
                                "{} pages · {} passages · {} figures · {note}",
                                book.page_count, book.chunk_count, book.figure_count
                            ),
                        });
                    }
                    let _ = tx.send(UiEvent::Ingested { run, book_id });
                }
                Err(error) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::Canceled { run });
                    } else {
                        let _ = tx.send(UiEvent::Failed {
                            run,
                            message: error.to_string(),
                        });
                    }
                }
            }
        });

        self.screen = Screen::Jobs;
    }

    pub(crate) fn add_book_dialog(&mut self) {
        self.upload_open = true;
        self.upload_title.clear();
        self.upload_subject.clear();
        self.upload_grade.clear();
        self.upload_type.clear();
        self.upload_language.clear();
        self.upload_pages.clear();
        self.upload_all_pages = true;
        self.upload_review_open = false;
        self.pending_uploads.clear();
        self.pending_titles.clear();
    }

    /// One-step picker: choose files or a folder first, then optionally override
    /// inferred metadata. The default path needs no form filling.
    /// First step: choose the files or folder. Nothing is processed yet.
    pub(crate) fn upload_dialog(&mut self, ctx: &egui::Context) {
        if !self.upload_open {
            return;
        }

        let mut open = true;
        let mut cancel = false;
        let mut choose_files = false;
        let mut choose_folder = false;

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "add-material-modal",
            t(lang, "Material hinzufügen", "Add material"),
            theme::DIALOG_FORM,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Wähle Dateien oder einen Ordner. Im nächsten Schritt kannst du Fach, Klasse und Titel vorab anpassen.",
                        "Choose files or a folder. On the next screen you can set subject, grade and each title before anything is processed.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_MD);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, t(lang, "Dateien wählen…", "Add files…"))
                        .clicked()
                    {
                        choose_files = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Ordner wählen…", "Add folder…"))
                        .clicked()
                    {
                        choose_folder = true;
                    }
                    ui.label(
                        RichText::new(t(
                            lang,
                            "PDF · DOCX · PPTX · Bilder",
                            "PDF · DOCX · PPTX · images",
                        ))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                });
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Es wird noch nichts verarbeitet, bevor du im nächsten Schritt auf Verarbeiten klickst.",
                        "Nothing is processed until you press Process on the next screen.",
                    ))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if cancel || !open {
            self.upload_open = false;
            return;
        }
        if !choose_files && !choose_folder {
            return;
        }

        let paths = if choose_folder {
            let Some(folder) = rfd::FileDialog::new()
                .set_title(t(
                    lang,
                    "Ordner mit Materialien wählen",
                    "Add a folder of materials",
                ))
                .pick_folder()
            else {
                return;
            };
            let mut paths = collect_folder_sources(&folder);
            paths.sort();
            if paths.is_empty() {
                self.set_toast(
                    t(
                        lang,
                        "Keine unterstützten Materialien in diesem Ordner gefunden",
                        "No supported materials found in that folder",
                    ),
                    true,
                );
                return;
            }
            paths
        } else {
            let Some(paths) = rfd::FileDialog::new()
                .set_title(t(lang, "Material(ien) hinzufügen", "Add material(s)"))
                .add_filter(
                    t(lang, "Lehrmaterialien", "Teaching materials"),
                    lore_core::SOURCE_EXTENSIONS,
                )
                .pick_files()
            else {
                return;
            };
            paths
        };
        if paths.is_empty() {
            return;
        }

        self.upload_open = false;
        self.pending_titles = paths
            .iter()
            .map(|path| default_upload_title(path))
            .collect();
        self.pending_uploads = paths;
        self.upload_review_open = true;
    }

    /// Second step: review metadata and per-file titles, then start processing.
    pub(crate) fn upload_review_dialog(&mut self, ctx: &egui::Context) {
        if !self.upload_review_open {
            return;
        }
        if self.pending_uploads.is_empty() {
            self.upload_review_open = false;
            return;
        }

        let mut open = true;
        let mut cancel = false;
        let mut process = false;

        let areas: Vec<(String, Vec<u8>)> = {
            let mut areas: Vec<(String, Vec<u8>)> = Vec::new();
            for book in &self.books {
                let area = (book.subject.clone(), book.effective_grades());
                if !areas.contains(&area) {
                    areas.push(area);
                }
            }
            areas.truncate(6);
            areas
        };

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "review-process-modal",
            t(lang, "Prüfen und verarbeiten", "Review and process"),
            theme::DIALOG_WIDE,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Lege Fach, Klassenstufe und Titel fest. Leere Felder werden automatisch aus dem Datei- oder Ordnernamen erkannt.",
                        "Set the subject, grade and titles you want. Leave any field blank to infer it from the file or folder name.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_SM);

                if !areas.is_empty() {
                    ui.label(
                        RichText::new(t(lang, "Vorhandene Bereiche", "Existing areas"))
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.add_space(theme::SPACE_XS);
                    ui.horizontal_wrapped(|ui| {
                        for (subject, grades) in &areas {
                            let label = if grades.is_empty() {
                                subject.clone()
                            } else {
                                format!("{subject} · {}", i18n::grades_display(lang, grades))
                            };
                            let grade_text = lore_core::format_grades(grades);
                            if widgets::chip(
                                ui,
                                self.upload_subject == *subject && self.upload_grade == grade_text,
                                label,
                            )
                            .clicked()
                            {
                                self.upload_subject = subject.clone();
                                self.upload_grade = grade_text;
                            }
                        }
                    });
                    ui.add_space(theme::SPACE_SM);
                }

                let label_w = 104.0;
                ui.spacing_mut().item_spacing.y = 10.0;

                widgets::form_row(ui, label_w, t(lang, "Fach", "Subject"), |ui| {
                    let w = ui.available_width();
                    widgets::input_field(
                        ui,
                        &mut self.upload_subject,
                        t(
                            lang,
                            "wird aus Datei-/Ordnernamen erkannt",
                            "inferred from the file or folder name",
                        ),
                        w,
                    );
                });

                widgets::form_row(ui, label_w, t(lang, "Klassenstufe", "Grade"), |ui| {
                    widgets::input_field(
                        ui,
                        &mut self.upload_grade,
                        t(lang, "9, 9/10 oder 5-7", "9, 9/10 or 5-7"),
                        210.0,
                    );
                });

                widgets::form_row(ui, label_w, t(lang, "Art", "Type"), |ui| {
                    let w = ui.available_width();
                    widgets::input_field(
                        ui,
                        &mut self.upload_type,
                        t(
                            lang,
                            "automatisch oder leer für Buch",
                            "inferred, or leave blank for book",
                        ),
                        w,
                    );
                });

                widgets::form_row(ui, label_w, t(lang, "Sprache", "Language"), |ui| {
                    widgets::language_input_localized(ui, &mut self.upload_language, lang);
                });

                widgets::form_row(ui, label_w, t(lang, "Seiten", "Pages"), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if widgets::chip(
                        ui,
                        self.upload_all_pages,
                        t(lang, "Alle Seiten", "All pages"),
                    )
                    .clicked()
                    {
                        self.upload_all_pages = true;
                    }
                    if widgets::chip(
                        ui,
                        !self.upload_all_pages,
                        t(lang, "Seitenbereich", "Page range"),
                    )
                    .clicked()
                    {
                        self.upload_all_pages = false;
                    }
                });

                if !self.upload_all_pages {
                    widgets::form_row(ui, label_w, t(lang, "Bereich", "Range"), |ui| {
                        widgets::input_field(ui, &mut self.upload_pages, "1-24", 210.0);
                    });
                }

                ui.add_space(theme::SPACE_XS);
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        i18n::count_files(lang, self.pending_uploads.len()),
                        t(
                            lang,
                            "Titel bearbeiten oder Dateinamen übernehmen",
                            "edit a title or leave it as the file name",
                        )
                    ))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
                );
                egui::ScrollArea::vertical()
                    .id_salt("upload-review-files")
                    .max_height(190.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        for (index, path) in self.pending_uploads.iter().enumerate() {
                            let name = path
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("file");
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.label(
                                    RichText::new(widgets::truncate(name, 72))
                                        .size(theme::FONT_MICRO)
                                        .color(theme::TEXT_SOFT),
                                )
                                .on_hover_text(name);
                                if let Some(title) = self.pending_titles.get_mut(index) {
                                    let w = ui.available_width();
                                    widgets::input_field(ui, title, t(lang, "Titel", "Title"), w);
                                }
                            });
                        }
                    });

                widgets::modal_actions(ui, |ui| {
                    if widgets::primary_button(ui, t(lang, "Verarbeiten", "Process")).clicked() {
                        process = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if cancel || !open {
            self.upload_review_open = false;
            self.pending_uploads.clear();
            self.pending_titles.clear();
            return;
        }
        if !process {
            return;
        }

        let grades = match lore_core::parse_grades(&self.upload_grade) {
            Ok(grades) => grades,
            Err(error) => {
                self.set_toast(error, true);
                return;
            }
        };
        let subject = self.upload_subject.trim().to_string();
        let material_type = if self.upload_type.trim().is_empty() {
            String::new()
        } else {
            self.upload_type.trim().to_lowercase()
        };
        let language = lore_core::normalize_language(&self.upload_language);
        let pages = if self.upload_all_pages {
            None
        } else {
            match parse_page_range(&self.upload_pages) {
                Ok(pages) => pages,
                Err(message) => {
                    self.set_toast(message, true);
                    return;
                }
            }
        };

        let paths = std::mem::take(&mut self.pending_uploads);
        let titles = std::mem::take(&mut self.pending_titles);
        self.upload_review_open = false;
        for (index, path) in paths.into_iter().enumerate() {
            let title = titles
                .get(index)
                .map(|title| title.trim().to_string())
                .filter(|title| !title.is_empty());
            self.queue_ingest_with(
                path,
                subject.clone(),
                grades.clone(),
                material_type.clone(),
                language.clone(),
                title,
                pages,
                false,
            );
        }
    }
}
