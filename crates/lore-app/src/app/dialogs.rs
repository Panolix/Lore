use super::*;

impl LoreApp {
    pub(crate) fn open_export_dialog(
        &mut self,
        book: Option<String>,
        subject: Option<String>,
        grade: Option<u8>,
    ) {
        self.export_open = true;
        self.export_book = book;
        self.export_subject = subject;
        self.export_grade = grade;
        self.export_name_custom = false;
        self.export_name = suggested_bundle_name(
            self.export_book.as_deref(),
            self.export_subject.as_deref(),
            self.export_grade,
            &today_iso_date(),
        );
        if self.export_dir.is_none() {
            self.export_dir = self.vault.root().parent().map(Path::to_path_buf);
        }
    }

    pub(crate) fn pick_and_import_bundle(&mut self) {
        let lang = self.ui_language;
        if self.vault_write_busy() {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Tresor-Aktion beendet ist",
                    "Wait for the current vault operation to finish",
                ),
                true,
            );
            return;
        }
        let Some(bundle_dir) = rfd::FileDialog::new()
            .set_title(t(
                lang,
                "Exportierten Lore-Paketordner wählen",
                "Choose an exported Lore bundle folder",
            ))
            .pick_folder()
        else {
            return;
        };
        match inspect_bundle_collisions(&bundle_dir, &self.vault) {
            Ok((manifest, collisions)) if collisions.is_empty() => {
                self.start_import_bundle(bundle_dir, false, manifest.books);
            }
            Ok((manifest, collisions)) => {
                self.import_confirm = Some((bundle_dir, manifest, collisions));
            }
            Err(error) => self.set_toast(error, true),
        }
    }

    fn start_import_bundle(&mut self, bundle_dir: PathBuf, force: bool, expected_books: usize) {
        let lang = self.ui_language;
        self.submit_vault(
            match lang {
                i18n::UiLanguage::De => {
                    format!(
                        "Importiere Paket ({})…",
                        i18n::count_materials(lang, expected_books)
                    )
                }
                i18n::UiLanguage::En => {
                    format!("Importing bundle ({expected_books} material(s))…")
                }
            },
            move |vault, store, _ctx| {
                let report = lore_core::import(&bundle_dir, vault, store, force)
                    .map_err(|error| error.to_string())?;
                Ok(VaultOutcome {
                    changed: report.books,
                    failed: 0,
                    message: match lang {
                        i18n::UiLanguage::De => format!(
                            "{}, {} importiert",
                            i18n::count_materials(lang, report.books),
                            i18n::count_units(lang, report.units)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Imported {} material(s), {} unit(s)",
                            report.books, report.units
                        ),
                    },
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: true,
                    search_dirty: true,
                })
            },
        );
    }

    pub(crate) fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_open {
            return;
        }

        let mut open = true;
        let mut choose = false;
        let mut reveal_last = false;
        let mut run = false;
        let mut cancel = false;
        let books: Vec<(String, String)> = self
            .books
            .iter()
            .map(|book| (book.slug.clone(), book.title.clone()))
            .collect();
        let mut subjects: Vec<String> = self
            .books
            .iter()
            .map(|book| book.subject.clone())
            .filter(|subject| !subject.trim().is_empty())
            .collect();
        subjects.sort_by_key(|subject| subject.to_lowercase());
        subjects.dedup();
        let mut grades: Vec<u8> = self
            .books
            .iter()
            .filter(|book| {
                self.export_subject
                    .as_deref()
                    .is_none_or(|subject| book.subject == subject)
            })
            .flat_map(|book| book.effective_grades())
            .collect();
        grades.sort_unstable();
        grades.dedup();

        let scope_before = (
            self.export_book.clone(),
            self.export_subject.clone(),
            self.export_grade,
        );

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "export-bundle-modal",
            t(lang, "Paket exportieren", "Export bundle"),
            theme::DIALOG_WIDE,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Exportiert einen portablen Ordner (Manifest, book.json, Passagen mit Quellenverweisen, Tags sowie optional Bilder, Vektoren und Quelldateien). Ideal für KI-Assistenten.",
                        "Exports a portable folder (manifest, book.json, units with citations, tags, and optional images/vectors/sources). Works standalone or with AI agents.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_MD);

                let label_w = 104.0;
                ui.spacing_mut().item_spacing.y = 10.0;

                widgets::form_row(ui, label_w, t(lang, "Speichern in", "Save in"), |ui| {
                    let label = self
                        .export_dir
                        .as_ref()
                        .map(|path| short_path(path))
                        .unwrap_or_else(|| t(lang, "Ordner wählen…", "Choose folder…").to_string());
                    if widgets::secondary_button(ui, label)
                        .on_hover_text(
                            self.export_dir
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| {
                                    t(lang, "Zielordner wählen", "Pick destination folder")
                                        .to_string()
                                }),
                        )
                        .clicked()
                    {
                        choose = true;
                    }
                    if self.last_export_dir.is_some()
                        && widgets::ghost_button(ui, t(lang, "Letzten öffnen", "Open last"))
                            .clicked()
                    {
                        reveal_last = true;
                    }
                });

                widgets::form_row(ui, label_w, t(lang, "Ordnername", "Folder name"), |ui| {
                    let w = ui.available_width();
                    if widgets::input_field(
                        ui,
                        &mut self.export_name,
                        t(
                            lang,
                            "leer lassen, um direkt in den gewählten Ordner zu exportieren",
                            "leave blank to export directly into chosen folder",
                        ),
                        w,
                    )
                    .changed()
                    {
                        self.export_name_custom = true;
                    }
                });

                let preview_target = self
                    .export_dir
                    .as_deref()
                    .map(|base| resolve_export_path(base, &self.export_name));
                if let Some(target) = &preview_target {
                    egui::Frame::NONE
                        .fill(theme::BG)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(t(lang, "Zielpfad", "Output path"))
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_SOFT),
                            );
                            ui.label(
                                RichText::new(target.display().to_string())
                                    .monospace()
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                }

                let all_materials = t(lang, "Alle Materialien", "All materials");
                widgets::form_row(ui, label_w, "Material", |ui| {
                    let selected_book_label = self
                        .export_book
                        .as_deref()
                        .map(|slug| {
                            books
                                .iter()
                                .find(|(s, _)| s == slug)
                                .map(|(s, title)| format!("{title} ({s})"))
                                .unwrap_or_else(|| slug.to_string())
                        })
                        .unwrap_or_else(|| all_materials.to_string());
                    widgets::suite_combo("export-book")
                        .selected_text(widgets::truncate(&selected_book_label, 42))
                        .show_ui(ui, |ui| {
                            if widgets::combo_option(ui, self.export_book.is_none(), all_materials)
                                .clicked()
                            {
                                self.export_book = None;
                            }
                            for (slug, title) in &books {
                                if widgets::combo_option(
                                    ui,
                                    self.export_book.as_deref() == Some(slug),
                                    format!("{title} ({slug})"),
                                )
                                .clicked()
                                {
                                    self.export_book = Some(slug.clone());
                                    self.export_subject = None;
                                    self.export_grade = None;
                                }
                            }
                        });
                });

                let all_subjects = t(lang, "Alle Fächer", "All subjects");
                let all_grades = t(lang, "Alle Klassen", "All grades");
                widgets::form_row(ui, label_w, t(lang, "Kategorie", "Category"), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    widgets::suite_combo("export-subject")
                        .selected_text(self.export_subject.as_deref().unwrap_or(all_subjects))
                        .show_ui(ui, |ui| {
                            if widgets::combo_option(
                                ui,
                                self.export_subject.is_none(),
                                all_subjects,
                            )
                            .clicked()
                            {
                                self.export_subject = None;
                                self.export_grade = None;
                                self.export_book = None;
                            }
                            for subject in &subjects {
                                if widgets::combo_option(
                                    ui,
                                    self.export_subject.as_deref() == Some(subject),
                                    subject.clone(),
                                )
                                .clicked()
                                {
                                    self.export_subject = Some(subject.clone());
                                    self.export_grade = None;
                                    self.export_book = None;
                                }
                            }
                        });
                    widgets::suite_combo("export-grade")
                        .selected_text(
                            self.export_grade
                                .map(|grade| i18n::grade_label(lang, grade))
                                .unwrap_or_else(|| all_grades.to_string()),
                        )
                        .show_ui(ui, |ui| {
                            if widgets::combo_option(ui, self.export_grade.is_none(), all_grades)
                                .clicked()
                            {
                                self.export_grade = None;
                                self.export_book = None;
                            }
                            for grade in &grades {
                                if widgets::combo_option(
                                    ui,
                                    self.export_grade == Some(*grade),
                                    i18n::grade_label(lang, *grade),
                                )
                                .clicked()
                                {
                                    self.export_grade = Some(*grade);
                                    self.export_book = None;
                                }
                            }
                        });
                });
                ui.label(
                    RichText::new(t(
                        lang,
                        "Eine Kategorie exportiert nur ihre Materialien. Ein gewähltes Material überschreibt die Kategorie.",
                        "A category exports only its materials. A selected material overrides the category.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
                );

                ui.add_space(theme::SPACE_XS);
                egui::CollapsingHeader::new(
                    RichText::new(t(
                        lang,
                        "Erweiterte Exportoptionen",
                        "Advanced export options",
                    ))
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT_SOFT),
                )
                .id_salt("export-advanced")
                .default_open(false)
                .show(ui, |ui| {
                    widgets::form_row(ui, label_w, t(lang, "Zielsystem", "Harness"), |ui| {
                        widgets::suite_combo("export-target")
                            .selected_text(match self.export_target {
                                1 => "opencode",
                                2 => "Claude Desktop",
                                _ => t(lang, "allgemein", "generic"),
                            })
                            .show_ui(ui, |ui| {
                                for (value, label) in [
                                    (0, t(lang, "allgemein", "generic")),
                                    (1, "opencode"),
                                    (2, "Claude Desktop"),
                                ] {
                                    if widgets::combo_option(ui, self.export_target == value, label)
                                        .clicked()
                                    {
                                        self.export_target = value;
                                    }
                                }
                            });
                    });

                    ui.add_space(theme::SPACE_XS);
                    ui.spacing_mut().item_spacing.y = theme::SPACE_XS;
                    let _ = widgets::custom_checkbox(
                        ui,
                        &mut self.export_exclude_ai,
                        t(
                            lang,
                            "KI-Bildtexte und Zusammenfassungen ausschließen",
                            "Exclude AI captions and summaries",
                        ),
                    );
                    let _ = widgets::custom_checkbox(
                        ui,
                        &mut self.export_images,
                        t(
                            lang,
                            "Seitenbilder und Abbildungen einschließen",
                            "Include page images and figure crops",
                        ),
                    );
                    let _ = widgets::custom_checkbox(
                        ui,
                        &mut self.export_embeddings,
                        t(
                            lang,
                            "Gespeicherte Vektoren einschließen",
                            "Include stored vectors",
                        ),
                    );
                    let _ = widgets::custom_checkbox(
                        ui,
                        &mut self.export_source,
                        t(
                            lang,
                            "Originaldateien (PDF/Office) einschließen",
                            "Include original source files",
                        ),
                    );
                });

                let folder_conflict = preview_target
                    .as_ref()
                    .is_some_and(|target| target.exists() && is_non_empty_dir(target));
                if self.export_dir.is_none() {
                    ui.add_space(theme::SPACE_XS);
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Bitte zuerst einen Zielordner wählen.",
                            "Choose a destination folder first.",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                    );
                } else if folder_conflict {
                    ui.add_space(theme::SPACE_XS);
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Dieser Ordner enthält bereits Dateien – bitte einen anderen Ordnernamen wählen.",
                            "That folder already contains files — change the folder name to avoid overwriting.",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                    );
                }

                widgets::modal_actions(ui, |ui| {
                    let ready = self.export_dir.is_some() && !folder_conflict;
                    if ui
                        .add_enabled_ui(ready, |ui| {
                            widgets::primary_button(ui, t(lang, "Exportieren", "Export"))
                        })
                        .inner
                        .clicked()
                    {
                        run = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if !self.export_name_custom
            && scope_before
                != (
                    self.export_book.clone(),
                    self.export_subject.clone(),
                    self.export_grade,
                )
        {
            self.export_name = suggested_bundle_name(
                self.export_book.as_deref(),
                self.export_subject.as_deref(),
                self.export_grade,
                &today_iso_date(),
            );
        }

        if cancel {
            open = false;
        }
        if reveal_last && let Some(dir) = &self.last_export_dir {
            reveal(dir);
        }
        if choose
            && let Some(folder) = rfd::FileDialog::new()
                .set_title("Choose destination folder for the bundle")
                .pick_folder()
        {
            self.export_dir = Some(folder);
        }
        if open && run {
            if let Some(base) = self.export_dir.clone() {
                let target = resolve_export_path(&base, &self.export_name);
                if target.exists() && is_non_empty_dir(&target) {
                    self.set_toast(
                        t(
                            lang,
                            "Exportordner existiert bereits und ist nicht leer; wähle einen neuen Ordnernamen",
                            "Export folder already exists and is not empty; pick a new folder name",
                        ),
                        true,
                    );
                } else {
                    self.start_export(target);
                    open = false;
                }
            } else {
                self.set_toast(
                    t(
                        lang,
                        "Bitte wähle zuerst einen Zielordner",
                        "Choose a destination folder first",
                    ),
                    true,
                );
            }
        }
        self.export_open = open;
    }

    fn start_export(&mut self, dir: PathBuf) {
        let mut options = ExportOptions::new(dir.clone());
        options.book = self.export_book.clone();
        options.subject = self.export_subject.clone();
        options.grade = self.export_grade;
        options.exclude_ai = self.export_exclude_ai;
        options.include_images = self.export_images;
        options.include_embeddings = self.export_embeddings;
        options.include_source = self.export_source;
        options.target = match self.export_target {
            1 => ExportTarget::Opencode,
            2 => ExportTarget::ClaudeDesktop,
            _ => ExportTarget::Generic,
        };

        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = Store::open(&db).and_then(|store| {
                lore_core::export(&vault, &store, &options)
                    .map_err(|error| lore_core::CoreError::msg(error.to_string()))
            });
            let (message, ok, out_dir) = match result {
                Ok(report) => {
                    let parent = report.manifest.parent().map(Path::to_path_buf);
                    let display = parent
                        .as_deref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| dir.display().to_string());
                    (
                        format!(
                            "Exported {} books, {} units to {}",
                            report.books, report.units, display
                        ),
                        true,
                        parent.or(Some(dir)),
                    )
                }
                Err(error) => (format!("Export failed: {error}"), false, None),
            };
            let _ = tx.send(UiEvent::ExportDone {
                message,
                ok,
                dir: out_dir,
            });
        });
    }

    pub(super) fn import_confirm_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some((bundle_dir, manifest, collisions)) = self.import_confirm.take() else {
            return;
        };

        let mut open = true;
        let mut overwrite = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "import-confirm-modal",
            t(
                lang,
                "Vorhandene Materialien überschreiben?",
                "Overwrite existing materials?",
            ),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dieses Paket enthält {}, und {} davon existieren bereits im aktuellen Tresor:",
                            i18n::count_materials(lang, manifest.books),
                            collisions.len()
                        ),
                        i18n::UiLanguage::En => format!(
                            "This bundle contains {} material(s), and {} already exist in the current vault:",
                            manifest.books,
                            collisions.len()
                        ),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(theme::SPACE_XS);
                for slug in collisions.iter().take(6) {
                    ui.label(
                        RichText::new(format!("• {slug}"))
                            .monospace()
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                }
                if collisions.len() > 6 {
                    ui.label(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => {
                                format!("… und {} weitere", collisions.len() - 6)
                            }
                            i18n::UiLanguage::En => format!("… and {} more", collisions.len() - 6),
                        })
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                    );
                }
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Beim Fortfahren werden diese Materialordner durch das Paket ersetzt und der Such-Cache neu aufgebaut.",
                        "Continuing replaces those material folders from the bundle and rebuilds the search cache.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(
                        ui,
                        t(lang, "Überschreiben & importieren", "Overwrite & import"),
                    )
                    .clicked()
                    {
                        overwrite = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if overwrite {
            self.start_import_bundle(bundle_dir, true, manifest.books);
        } else if open && !cancel {
            self.import_confirm = Some((bundle_dir, manifest, collisions));
        }
    }

    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(id) = self.confirm_delete else {
            return;
        };
        let Some(book) = self.books.iter().find(|book| book.id == id).cloned() else {
            self.confirm_delete = None;
            return;
        };

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "confirm-remove-material",
            t(lang, "Material entfernen", "Remove material"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => {
                            format!("„{}“ aus dem Tresor entfernen?", book.title)
                        }
                        i18n::UiLanguage::En => format!("Remove “{}” from the vault?", book.title),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Dadurch werden die extrahierten Dateien und der Suchindex für dieses Material gelöscht. Deine Originaldatei außerhalb des Tresors bleibt unberührt.",
                        "This deletes the extracted files and the search index for this material. The original file outside the vault is untouched.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Entfernen", "Remove")).clicked() {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            self.delete_book(id);
            self.confirm_delete = None;
        } else if cancel || !open {
            self.confirm_delete = None;
        }
    }

    pub(super) fn confirm_model_delete_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(id) = self.confirm_model_delete.clone() else {
            return;
        };
        let Some(spec) = lore_core::models::by_id(&id) else {
            self.confirm_model_delete = None;
            return;
        };
        let bytes = spec.disk_bytes(&self.models_dir);

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "confirm-delete-model",
            t(lang, "Modell löschen", "Delete model"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => {
                            format!("„{}“ vom Datenträger löschen?", spec.label)
                        }
                        i18n::UiLanguage::En => format!("Delete “{}” from disk?", spec.label),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dadurch werden {} frei. Du kannst es hier jederzeit erneut herunterladen.",
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "This frees {}. Download it again from this screen whenever you need it.",
                            lore_core::models::human_bytes(bytes)
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Löschen", "Delete")).clicked() {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            if self.downloads.contains_key(&spec.id) {
                self.set_toast(
                    t(
                        lang,
                        "Brich den Download vor dem Löschen ab",
                        "Cancel the download before deleting it",
                    ),
                    true,
                );
                self.confirm_model_delete = None;
                return;
            }

            if self.jobs.iter().any(|job| job.state == JobState::Running) {
                self.set_toast(
                    t(
                        lang,
                        "Bitte warte auf laufende Aufträge, bevor du Modelle löschst",
                        "Wait for running jobs before deleting models",
                    ),
                    true,
                );
                self.confirm_model_delete = None;
                return;
            }
            if self.deleting_models.insert(spec.id.clone()) {
                self.search.clear_results();
                match self.search_worker.delete_model(
                    spec.id.clone(),
                    self.models_dir.clone(),
                    bytes,
                ) {
                    Ok(()) => self.set_toast(
                        match lang {
                            i18n::UiLanguage::De => format!(
                                "Lösche {} · warte auf Beendigung aktiver Suchen",
                                spec.label
                            ),
                            i18n::UiLanguage::En => format!(
                                "Deleting {} · waiting for any active search to finish",
                                spec.label
                            ),
                        },
                        false,
                    ),
                    Err(error) => {
                        self.deleting_models.remove(&spec.id);
                        self.set_toast(error, true);
                    }
                }
            }
            self.confirm_model_delete = None;
        } else if cancel || !open {
            self.confirm_model_delete = None;
        }
    }

    pub(super) fn confirm_runtime_delete_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(id) = self.confirm_runtime_delete.clone() else {
            return;
        };
        let Some(spec) = lore_core::runtime::by_id(&id) else {
            self.confirm_runtime_delete = None;
            return;
        };
        let bytes = lore_core::runtime::disk_bytes(spec);

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "confirm-delete-runtime",
            t(
                lang,
                "llama.cpp-Runtime löschen",
                "Delete llama.cpp runtime",
            ),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => {
                            format!("„{}“ vom Datenträger löschen?", spec.label)
                        }
                        i18n::UiLanguage::En => format!("Delete “{}” from disk?", spec.label),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dadurch werden {} frei. Semantische Suche und Hilfsmodelle sind erst wieder verfügbar, wenn eine Runtime installiert ist.",
                            models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "This frees {}. Semantic search and helper models stay unavailable until a runtime is installed again.",
                            models::human_bytes(bytes)
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Löschen", "Delete")).clicked() {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            self.delete_runtime(spec);
            self.confirm_runtime_delete = None;
        } else if cancel || !open {
            self.confirm_runtime_delete = None;
        }
    }

    /// Explain why a model operation needs llama.cpp and offer the one-click
    /// install instead of a toast that points at a script.
    pub(super) fn runtime_prompt_dialog(&mut self, ctx: &egui::Context) {
        if !self.runtime_prompt {
            return;
        }
        if !lore_core::runtime::supported() {
            self.runtime_prompt = false;
            return;
        }
        let lang = self.ui_language;
        if lore_core::runtime::resolve(&self.machine).is_some() {
            self.runtime_prompt = false;
            return;
        }

        let recommended = lore_core::runtime::recommended(&self.machine);
        let bytes = recommended.total_bytes();
        let downloading = self.runtime_downloads.contains_key(&recommended.id);
        let mut open = true;
        let mut install = false;
        let mut models = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "runtime-missing",
            t(lang, "llama.cpp installieren", "Install llama.cpp"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Semantische Suche, Reranking und die Hilfsmodelle laufen über llama.cpp. Lore kann die passende Runtime einmalig herunterladen und prüfen; danach ist keine manuelle Installation mehr nötig.",
                        "Semantic search, reranking and helper models run through llama.cpp. Lore can download and verify the matching runtime once; no manual installation is needed afterwards.",
                    ))
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        recommended.label,
                        models::human_bytes(bytes)
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if !downloading
                        && widgets::primary_button(
                            ui,
                            format!(
                                "{} · {}",
                                t(lang, "Installieren", "Install"),
                                models::human_bytes(bytes)
                            ),
                        )
                        .clicked()
                    {
                        install = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Modelle öffnen", "Open Models"))
                        .clicked()
                    {
                        models = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if install {
            self.start_runtime_download(recommended);
            self.runtime_prompt = false;
            self.settings_section = SettingsSection::Models;
            self.navigate(Screen::Settings);
        } else if models {
            self.runtime_prompt = false;
            self.settings_section = SettingsSection::Models;
            self.navigate(Screen::Settings);
        } else if cancel || !open {
            self.runtime_prompt = false;
        }
    }

    pub(super) fn confirm_orphan_cleanup_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_orphan_cleanup {
            return;
        }
        let orphans = lore_core::models::orphan_files(&self.models_dir);
        if orphans.is_empty() {
            self.confirm_orphan_cleanup = false;
            return;
        }
        let bytes: u64 = orphans.iter().map(|(_, bytes)| *bytes).sum();

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "confirm-orphan-cleanup",
            t(
                lang,
                "Ungenutzte Modelldateien entfernen",
                "Remove unused model files",
            ),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "{} nicht mehr vom Katalog genutzte Datei(en) löschen?",
                            orphans.len()
                        ),
                        i18n::UiLanguage::En => format!(
                            "Delete {} file(s) that no Lore catalog entry uses?",
                            orphans.len()
                        ),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dadurch werden {} frei. Es handelt sich um Reste älterer Downloads oder manuell abgelegter Dateien.",
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "This frees {}. These are leftovers from older downloads or models added by hand; Lore will not use them.",
                            lore_core::models::human_bytes(bytes)
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);
                for (path, size) in orphans.iter().take(8) {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("file");
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            name,
                            lore_core::models::human_bytes(*size)
                        ))
                        .monospace()
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                }
                if orphans.len() > 8 {
                    ui.label(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => format!("… und {} weitere", orphans.len() - 8),
                            i18n::UiLanguage::En => format!("…and {} more", orphans.len() - 8),
                        })
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                }
                ui.add_space(6.0);
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Dateien löschen", "Delete files"))
                        .clicked()
                    {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            let mut freed = 0u64;
            let mut failures = 0usize;
            for (path, size) in &orphans {
                match std::fs::remove_file(path) {
                    Ok(()) => freed += size,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => failures += 1,
                }
            }
            self.confirm_orphan_cleanup = false;
            if failures == 0 {
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!(
                            "Ungenutzte Modelldateien entfernt · {} freigegeben",
                            lore_core::models::human_bytes(freed)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Removed unused model files · {} freed",
                            lore_core::models::human_bytes(freed)
                        ),
                    },
                    false,
                );
            } else {
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!(
                            "{} von {} Dateien entfernt · {} freigegeben",
                            orphans.len() - failures,
                            orphans.len(),
                            lore_core::models::human_bytes(freed)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Removed {} of {} files · {} freed",
                            orphans.len() - failures,
                            orphans.len(),
                            lore_core::models::human_bytes(freed)
                        ),
                    },
                    true,
                );
            }
        } else if cancel || !open {
            self.confirm_orphan_cleanup = false;
        }
    }

    pub(super) fn finish_model_delete(
        &mut self,
        spec: &lore_core::ModelSpec,
        bytes: u64,
        result: Result<(), String>,
    ) {
        match result {
            Ok(()) => {
                self.downloads.remove(&spec.id);
                self.select_after_download.remove(&spec.id);

                let was_selected = models::selected(&self.vault_config, spec.role) == spec.id;
                let alternative = if was_selected {
                    models::catalog()
                        .iter()
                        .filter(|candidate| {
                            candidate.role == spec.role
                                && candidate.id != spec.id
                                && !self.deleting_models.contains(&candidate.id)
                                && candidate.installed(&self.models_dir)
                        })
                        .min_by_key(|candidate| candidate.memory_mb.typical_total)
                } else {
                    None
                };

                let lang = self.ui_language;
                let message = match alternative {
                    Some(pick) => {
                        self.apply_selection(pick);
                        let _ = self.vault_config.save(&self.vault.config_path());
                        self.reset_model_servers();
                        match lang {
                            i18n::UiLanguage::De => format!(
                                "{} gelöscht · {} freigegeben · {} ausgewählt",
                                spec.label,
                                lore_core::models::human_bytes(bytes),
                                pick.label
                            ),
                            i18n::UiLanguage::En => format!(
                                "Deleted {} · {} freed · {} selected",
                                spec.label,
                                lore_core::models::human_bytes(bytes),
                                pick.label
                            ),
                        }
                    }
                    None if was_selected => match lang {
                        i18n::UiLanguage::De => format!(
                            "{} gelöscht · {} freigegeben · anderes Modell wählen",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Deleted {} · {} freed · select another model",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                    },
                    None => match lang {
                        i18n::UiLanguage::De => format!(
                            "{} gelöscht · {} freigegeben",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Deleted {} · {} freed",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                    },
                };
                self.set_toast(message, false);
            }
            Err(error) => self.set_toast(
                match self.ui_language {
                    i18n::UiLanguage::De => {
                        format!("{} konnte nicht gelöscht werden: {error}", spec.label)
                    }
                    i18n::UiLanguage::En => format!("Could not delete {}: {error}", spec.label),
                },
                true,
            ),
        }
    }

    pub(super) fn draw_toast(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);

        if let Some(toast) = &mut self.toast
            && toast.expires_at == f64::MAX
        {
            toast.expires_at = now + 4.5;
        }

        let Some(toast) = &self.toast else {
            return;
        };
        if now > toast.expires_at {
            self.toast = None;
            return;
        }

        let (fill, border, text) = if toast.error {
            (
                Color32::from_rgb(0x2a, 0x16, 0x16),
                Color32::from_rgb(0x7a, 0x2a, 0x2a),
                Color32::from_rgb(0xff, 0xd7, 0xd7),
            )
        } else {
            (theme::PANEL, theme::BORDER, theme::TEXT)
        };

        let message = toast.text.clone();

        egui::Area::new(egui::Id::new("lore-toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -42.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, border))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(message).size(theme::FONT_CAPTION).color(text));
                    });
            });

        ctx.request_repaint_after(Duration::from_millis(200));
    }
}
