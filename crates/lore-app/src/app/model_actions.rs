use super::*;

impl LoreApp {
    /// Download every recommended model that is missing, then select the whole
    /// set. Installed models are selected immediately; missing ones are
    /// selected when their download finishes, so nothing points at a file that
    /// is not on disk yet.
    pub(crate) fn setup_recommended(&mut self) {
        let lang = self.ui_language;
        if !self.deleting_models.is_empty() {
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
        let recommended = models::recommended_set(self.machine.memory_mb());
        let mut missing = 0usize;
        let mut bytes = 0u64;

        for spec in recommended {
            if spec.installed(&self.models_dir) {
                self.apply_selection(spec);
            } else {
                missing += 1;
                bytes += spec.total_size_mb().saturating_mul(1_000_000);
                self.select_after_download.insert(spec.id.to_string());
                self.start_model_download(spec);
            }
        }

        let _ = self.vault_config.save(&self.vault.config_path());
        self.reset_model_servers();

        if missing == 0 {
            self.set_toast(
                t(
                    lang,
                    "Empfohlene Modelle sind installiert und ausgewählt",
                    "Recommended models are installed and selected",
                ),
                false,
            );
        } else {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "Lade {missing} Modell(e) herunter · {} — wird nach Fertigstellung ausgewählt",
                        models::human_bytes(bytes)
                    ),
                    i18n::UiLanguage::En => format!(
                        "Downloading {missing} model(s) · {} — selected when ready",
                        models::human_bytes(bytes)
                    ),
                },
                false,
            );
        }
    }

    pub(super) fn apply_selection(&mut self, spec: &lore_core::ModelSpec) {
        models::select(&mut self.vault_config, spec.role, &spec.id);
    }

    pub(crate) fn reset_model_servers(&mut self) {
        self.search_worker.reset();
        self.search.clear_results();
        self.search_embedding_count = self
            .store
            .model_embedding_count(&self.vault_config.embedding_model)
            .unwrap_or(0);
    }

    /// Run figure captioning for one book in the background.
    pub(crate) fn start_caption(&mut self, book: Book, force: bool) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let title = format!("Captioning · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Für dieses Material werden bereits Bildtexte erzeugt",
                    "Captioning is already running for this material",
                ),
                false,
            );
            return;
        }

        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Bildtext-Modell ist nicht im Katalog",
                    "Selected captioning model is not in the catalog",
                ),
                true,
            );
            return;
        };
        let figures =
            read_figures(&self.vault.book_dir(&book.slug).join("figures.json")).unwrap_or_default();
        if figures.is_empty() {
            self.set_toast(
                t(
                    lang,
                    "Keine Abbildungen zum Beschreiben in diesem Material",
                    "No figures to caption in this material",
                ),
                false,
            );
            return;
        }
        if !force && figures.iter().all(|figure| figure.caption.is_some()) {
            self.set_toast(
                t(
                    lang,
                    "Jede Abbildung hat bereits eine Beschreibung",
                    "Every figure already has a caption",
                ),
                false,
            );
            return;
        }
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => {
                        format!(
                            "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                            spec.label
                        )
                    }
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        if spec.mmproj_path(&self.models_dir).is_none() {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!("{} hat keinen Vision-Projektor", spec.id),
                    i18n::UiLanguage::En => format!("{} has no vision projector", spec.id),
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };
        let options = server_options(spec, lore_infer::Mode::Chat, &self.models_dir);

        let run = self.next_run;
        self.next_run += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_jobs.insert(run, cancel.clone());
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "starting captioning model".to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let model_path = spec.path(&models_dir);
        let cancel_for_thread = cancel.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &model_path, &options)
                        .map_err(|error| error.to_string())?;
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }

                let outcome = lore_extract::caption_book_with_cancel(
                    &server,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    force,
                    Some(&cancel_for_thread),
                    &mut |progress, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress,
                            message: message.to_string(),
                        });
                    },
                )
                .map_err(|error| error.to_string())?;

                Ok(format!("{} caption(s) written", outcome.written))
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::ModelJobCanceled { run });
                    } else {
                        let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                    }
                }
            }
        });
    }

    /// Embed every book that has no vectors yet with the selected model. This is
    /// the repair path for vaults ingested before llama.cpp or the embedding
    /// model was installed; normal ingest embeds automatically.
    pub(crate) fn build_search_index(&mut self) {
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
        let Some(spec) = models::by_id(&self.vault_config.embedding_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Embedding-Modell ist nicht im Katalog",
                    "Selected embedding model is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };
        // One grouped query for the whole library before spawning the worker,
        // instead of one scoped count per book on the UI thread.
        let current_counts = match self
            .store
            .model_embedding_counts(&self.vault_config.embedding_model)
        {
            Ok(counts) => counts,
            Err(error) => {
                self.set_toast(
                    format!("Could not read the search index state: {error}"),
                    true,
                );
                return;
            }
        };
        let missing: Vec<Book> = self
            .books
            .iter()
            .filter(|book| {
                if book.chunk_count == 0 {
                    return false;
                }
                current_counts.get(&book.id).copied().unwrap_or(0) < book.chunk_count
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            self.set_toast(
                t(
                    lang,
                    "Der Suchindex ist bereits vollständig aufgebaut",
                    "Search index is already built",
                ),
                false,
            );
            return;
        }

        let run = self.next_run;
        self.next_run += 1;
        let total = missing.len();
        self.jobs.push(JobView {
            run,
            title: "Search index".to_string(),
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: t(lang, "starte Embedding-Modell", "starting embedding model").to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let model_path = spec.path(&models_dir);
        let options = server_options(spec, lore_infer::Mode::Embedding, &models_dir);
        let model_id = spec.id.clone();
        let document_prefix = spec.server.document_prefix.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &model_path, &options)
                        .map_err(|error| error.to_string())?;
                let embedding = lore_extract::LlamaServerEmbedding {
                    server: &server,
                    document_prefix: &document_prefix,
                };
                let mut vectors = 0usize;
                for (index, book) in missing.iter().enumerate() {
                    let base = index as f32;
                    let span = total as f32;
                    let outcome = lore_extract::embed_book(
                        &embedding,
                        &store,
                        &vault,
                        book,
                        &model_id,
                        &mut |progress, message| {
                            let _ = tx.send(UiEvent::ModelJob {
                                run,
                                progress: (base + progress.clamp(0.0, 1.0)) / span,
                                message: format!("{} · {message}", book.title),
                            });
                        },
                    )
                    .map_err(|error| format!("{}: {error}", book.title))?;
                    vectors += outcome.chunks;
                }
                Ok(format!(
                    "indexed {} material(s) · {} vector(s)",
                    missing.len(),
                    vectors
                ))
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                }
            }
        });
    }

    /// Write cross-book topic overviews for the existing catalog.
    pub(crate) fn start_catalog_synthesis(&mut self, force: bool) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        if self.catalog_work.pending.is_some() {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Katalogaufgabe beendet ist",
                    "Wait for current catalog work to finish",
                ),
                false,
            );
            return;
        }
        let title = "Catalog synthesis".to_string();
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Katalog-Zusammenfassung läuft bereits",
                    "Catalog synthesis is already running",
                ),
                false,
            );
            return;
        }

        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Modell ist nicht im Katalog",
                    "Selected summarizer is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };

        let run = self.next_run;
        self.next_run += 1;
        let options = server_options(spec, lore_infer::Mode::Chat, &self.models_dir);
        let request = SynthesisRequest {
            run,
            binary,
            model: spec.path(&self.models_dir),
            options,
            force,
        };
        if let Err(error) = self.queue_catalog(CatalogOperation::Synthesize(Box::new(request))) {
            self.set_toast(error, true);
            return;
        }
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "starting summarizer".to_string(),
        });
    }

    /// Run chapter and section summaries for one book in the background.
    /// Ask the local helper for metadata. The reply becomes a proposal; it is
    /// never applied to the book without approval.
    pub(crate) fn start_metadata_assist(&mut self, book: Book) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let title = format!("Metadata suggestion · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Ein Metadatenvorschlag läuft bereits",
                    "A metadata suggestion is already running",
                ),
                false,
            );
            return;
        }
        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Hilfsmodell ist nicht im Katalog",
                    "Selected helper model is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }

        let run = self.next_run;
        self.next_run += 1;
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "loading helper model".to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let models_dir = self.models_dir.clone();
        let spec_id = spec.id.clone();
        let prompt_book = book.clone();
        let router_budget = lore_core::active_router_memory_budget_mb(
            &self.machine,
            self.vault_config.router_memory_budget_mb,
        );
        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                let sample = std::fs::read_to_string(vault.book_markdown(&book.slug))
                    .unwrap_or_default()
                    .chars()
                    .take(8_000)
                    .collect::<String>();
                let prompt = lore_core::metadata_prompt(&prompt_book, &sample);
                let preset =
                    models::write_presets(&models_dir).map_err(|error| error.to_string())?;
                let binary = lore_infer::default_llama_server().ok_or_else(|| {
                    "llama-server not found; install a runtime in Models".to_string()
                })?;
                let router =
                    lore_infer::Router::start(&binary, &models_dir, &preset, 2, router_budget)
                        .map_err(|error| error.to_string())?;
                let _ = tx.send(UiEvent::ModelJob {
                    run,
                    progress: 0.3,
                    message: "asking the helper".to_string(),
                });
                let reply = router
                    .chat(&spec_id, &prompt, 500, 0.1)
                    .map_err(|error| error.to_string())?;
                let after =
                    lore_core::parse_json_reply(&reply).map_err(|error| error.to_string())?;
                let before = serde_json::json!({
                    "title": prompt_book.title,
                    "subject": prompt_book.subject,
                    "grade": prompt_book.grade,
                    "language": prompt_book.language,
                    "material_type": prompt_book.material_type,
                    "tags": prompt_book.tags,
                });
                let proposal = lore_core::new_metadata_proposal(
                    &book.slug,
                    Some(before),
                    after,
                    Some(spec_id),
                );
                lore_core::append_proposal(&vault, &proposal).map_err(|error| error.to_string())?;
                Ok(format!(
                    "Proposal {} written — review it in Suggestions",
                    proposal.id
                ))
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                }
            }
        });
    }

    pub(crate) fn start_summaries(&mut self, book: Book, force: bool) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let title = format!("Summaries · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Für dieses Material werden bereits Zusammenfassungen erstellt",
                    "Summaries are already running for this material",
                ),
                false,
            );
            return;
        }

        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Modell ist nicht im Katalog",
                    "Selected summarizer is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !force
            && self
                .vault
                .book_dir(&book.slug)
                .join("summaries.json")
                .is_file()
        {
            self.set_toast(
                t(
                    lang,
                    "Zusammenfassungen existieren bereits — nutze „Neu erzeugen“",
                    "Summaries already exist — use Regenerate",
                ),
                false,
            );
            return;
        }
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };

        let run = self.next_run;
        self.next_run += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_jobs.insert(run, cancel.clone());
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "starting summarizer".to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let model_path = spec.path(&models_dir);
        let options = server_options(spec, lore_infer::Mode::Chat, &models_dir);
        let cancel_for_thread = cancel.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &model_path, &options)
                        .map_err(|error| error.to_string())?;
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }

                let outcome = lore_extract::summarize_book_with_cancel(
                    &server,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    force,
                    Some(&cancel_for_thread),
                    &mut |progress, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress,
                            message: message.to_string(),
                        });
                    },
                )
                .map_err(|error| error.to_string())?;

                if outcome.skipped {
                    Ok("Summaries already present".to_string())
                } else {
                    Ok(format!(
                        "{} chapter(s) · {} section(s)",
                        outcome.chapters, outcome.sections
                    ))
                }
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::ModelJobCanceled { run });
                    } else {
                        let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                    }
                }
            }
        });
    }

    /// Repair one page with the helper vision model, rebuild chunks and refresh
    /// the changed vectors. This is the safe alternative to re-extracting a
    /// single page, which would invalidate block-level corrections.
    pub(crate) fn start_page_rescue(&mut self, book: Book, page: u32) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let image = self
            .vault
            .book_dir(&book.slug)
            .join("pages")
            .join(format!("page-{page:04}.png"));
        if !image.is_file() {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!("Kein Seitenbild für Seite {page}"),
                    i18n::UiLanguage::En => format!("No page image for page {page}"),
                },
                true,
            );
            return;
        }
        let title = format!("Repair page {page} · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Diese Seite wird bereits repariert",
                    "That page is already being repaired",
                ),
                false,
            );
            return;
        }
        let spec = models::by_id(&self.vault_config.ocr_model)
            .filter(|spec| {
                spec.installed(&self.models_dir) && spec.mmproj_path(&self.models_dir).is_some()
            })
            .or_else(|| models::by_id(&self.vault_config.helper_model));
        let Some(spec) = spec else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Hilfs- oder OCR-Modell ist nicht im Katalog",
                    "Selected helper or OCR model is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        if spec.mmproj_path(&self.models_dir).is_none() {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!("{} hat keinen Vision-Projektor", spec.id),
                    i18n::UiLanguage::En => format!("{} has no vision projector", spec.id),
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };

        let run = self.next_run;
        self.next_run += 1;
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: format!("loading {}", spec.label),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let helper_id = spec.id.clone();
        let helper_path = spec.path(&models_dir);
        let embedding_id = self.vault_config.embedding_model.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let Some(helper) = models::by_id(&helper_id) else {
                    return Err("helper model left the catalog".to_string());
                };
                let options = server_options(helper, lore_infer::Mode::Chat, &models_dir);
                lore_extract::Sidecar::discover().shutdown_docling_daemon();
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &helper_path, &options)
                        .map_err(|error| error.to_string())?;
                let _ = tx.send(UiEvent::ModelJob {
                    run,
                    progress: 0.1,
                    message: format!("transcribing page {page}"),
                });
                let outcome = lore_extract::rescue_book_pages(
                    &server,
                    &vault,
                    &store,
                    &book,
                    &helper_id,
                    50.0,
                    true,
                    Some(&[page]),
                    &mut |done, total, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress: 0.1 + 0.4 * ((done + 1) as f32 / total.max(1) as f32),
                            message: message.to_string(),
                        });
                    },
                )
                .map_err(|error| error.to_string())?;
                if outcome.written == 0 {
                    return Ok(format!("page {page}: no usable text was found"));
                }
                let rebuilt = lore_extract::rechunk_with_report(&vault, &store, book.id)
                    .map_err(|error| error.to_string())?;
                let mut note = format!("page {page} repaired · {} units", rebuilt.chunks);
                note.push_str(&i18n::correction_warning(lang, &rebuilt.report));
                // Release the vision model before starting the embedding server
                // so both large models never co-reside on constrained GPUs/RAM.
                drop(server);
                if let Some(embed) =
                    models::by_id(&embedding_id).filter(|spec| spec.installed(&models_dir))
                {
                    let _ = tx.send(UiEvent::ModelJob {
                        run,
                        progress: 0.6,
                        message: format!("refreshing vectors with {}", embed.label),
                    });
                    let options = server_options(embed, lore_infer::Mode::Embedding, &models_dir);
                    if let Ok(embed_server) = lore_infer::LlamaServer::start_with_options(
                        &binary,
                        &embed.path(&models_dir),
                        &options,
                    ) {
                        let embedding = lore_extract::LlamaServerEmbedding {
                            server: &embed_server,
                            document_prefix: &embed.server.document_prefix,
                        };
                        match lore_extract::embed_book(
                            &embedding,
                            &store,
                            &vault,
                            &book,
                            &embed.id,
                            &mut |progress, message| {
                                let _ = tx.send(UiEvent::ModelJob {
                                    run,
                                    progress: 0.6 + 0.35 * progress,
                                    message: message.to_string(),
                                });
                            },
                        ) {
                            Ok(vectors) => note.push_str(&format!(" · {} vectors", vectors.chunks)),
                            Err(error) => note.push_str(&format!(" · vectors skipped: {error}")),
                        }
                    } else {
                        note.push_str(" · vectors skipped");
                    }
                }
                Ok(note)
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                }
            }
        });
        self.set_toast(
            t(
                lang,
                "Repariere eine Seite mit dem Hilfsmodell",
                "Repairing one page with the helper model",
            ),
            false,
        );
    }

    pub(crate) fn start_model_download(&mut self, spec: &'static lore_core::ModelSpec) {
        if self.deleting_models.contains(&spec.id) {
            self.set_toast(
                t(
                    self.ui_language,
                    "Bitte warte, bis dieses Modell fertig gelöscht ist",
                    "Wait for this model to finish deleting",
                ),
                true,
            );
            return;
        }
        if self.downloads.contains_key(&spec.id) {
            return;
        }

        let download = Arc::new(ModelDownload::default());
        let partial = spec.partial_bytes(&self.models_dir);
        download.received.store(partial, Ordering::Relaxed);
        download.total.store(
            spec.total_size_mb().saturating_mul(1_000_000),
            Ordering::Relaxed,
        );
        self.downloads.insert(spec.id.to_string(), download.clone());
        let models_dir = self.models_dir.clone();

        std::thread::spawn(move || {
            let result = lore_core::models::download_model_with_cancel(
                spec,
                &models_dir,
                &mut |received, total| {
                    download.received.store(received, Ordering::Relaxed);
                    download.total.store(total, Ordering::Relaxed);
                },
                &download.cancel,
            );

            let state = if download.is_cancelled() {
                DownloadState::Cancelled
            } else {
                match result {
                    Ok(_) => DownloadState::Done,
                    Err(error) => DownloadState::Failed(error.to_string()),
                }
            };
            if let Ok(mut current) = download.state.lock() {
                *current = state;
            }
        });
    }

    pub(super) fn reap_downloads(&mut self) {
        let ids: Vec<String> = self.downloads.keys().cloned().collect();

        let lang = self.ui_language;
        for id in ids {
            let state = self.downloads.get(&id).map(|download| download.state());
            match state {
                Some(DownloadState::Done) => {
                    self.downloads.remove(&id);
                    if self.select_after_download.remove(&id) {
                        if let Some(spec) = models::by_id(&id) {
                            self.apply_selection(spec);
                            let _ = self.vault_config.save(&self.vault.config_path());
                            self.reset_model_servers();
                            let note = if spec.role == ModelRole::Embedding {
                                t(
                                    lang,
                                    " · `lore embed` ausführen, um Vektoren neu aufzubauen",
                                    " · run `lore embed` to rebuild vectors",
                                )
                            } else {
                                ""
                            };
                            self.set_toast(
                                match lang {
                                    i18n::UiLanguage::De => {
                                        format!("{} heruntergeladen · ausgewählt{note}", spec.label)
                                    }
                                    i18n::UiLanguage::En => {
                                        format!("{} downloaded · selected{note}", spec.label)
                                    }
                                },
                                false,
                            );
                        } else {
                            self.set_toast(
                                match lang {
                                    i18n::UiLanguage::De => format!("{id} heruntergeladen"),
                                    i18n::UiLanguage::En => format!("{id} downloaded"),
                                },
                                false,
                            );
                        }
                    } else {
                        self.set_toast(
                            match lang {
                                i18n::UiLanguage::De => format!("{id} heruntergeladen"),
                                i18n::UiLanguage::En => format!("{id} downloaded"),
                            },
                            false,
                        );
                    }
                }
                Some(DownloadState::Cancelled) => {
                    self.downloads.remove(&id);
                    self.select_after_download.remove(&id);
                    self.set_toast(
                        t(
                            lang,
                            "Download abgebrochen · Teildatei zum Fortsetzen behalten",
                            "Download cancelled · partial file kept for resume",
                        ),
                        false,
                    );
                }
                Some(DownloadState::Failed(error)) => {
                    self.downloads.remove(&id);
                    self.select_after_download.remove(&id);
                    self.set_toast(error, true);
                }
                _ => {}
            }
        }
    }

    /// Download and verify one llama.cpp runtime, then make it active when no
    /// other runtime is selected. The search worker is stopped first by the
    /// caller only for deletion; a fresh install never touches a running one.
    pub(crate) fn start_runtime_download(
        &mut self,
        spec: &'static lore_core::runtime::RuntimeSpec,
    ) {
        if self.runtime_downloads.contains_key(&spec.id) {
            return;
        }
        let download = Arc::new(ModelDownload::default());
        download
            .received
            .store(lore_core::runtime::partial_bytes(spec), Ordering::Relaxed);
        download.total.store(spec.total_bytes(), Ordering::Relaxed);
        self.runtime_downloads
            .insert(spec.id.clone(), download.clone());

        std::thread::spawn(move || {
            let result = lore_core::runtime::install_with_cancel(
                spec,
                &mut |received, total| {
                    download.received.store(received, Ordering::Relaxed);
                    download.total.store(total, Ordering::Relaxed);
                },
                &download.cancel,
            );

            let state = if download.is_cancelled() {
                DownloadState::Cancelled
            } else {
                match result {
                    Ok(_) => DownloadState::Done,
                    Err(error) => DownloadState::Failed(error.to_string()),
                }
            };
            if let Ok(mut current) = download.state.lock() {
                *current = state;
            }
        });
    }

    pub(super) fn reap_runtime_downloads(&mut self) {
        let ids: Vec<String> = self.runtime_downloads.keys().cloned().collect();

        let lang = self.ui_language;
        for id in ids {
            let state = self
                .runtime_downloads
                .get(&id)
                .map(|download| download.state());
            match state {
                Some(DownloadState::Done) => {
                    self.runtime_downloads.remove(&id);
                    let Some(spec) = lore_core::runtime::by_id(&id) else {
                        continue;
                    };
                    let activated = lore_core::runtime::activate(spec).is_ok();
                    self.reset_model_servers();
                    self.set_toast(
                        match (lang, activated) {
                            (i18n::UiLanguage::De, true) => format!(
                                "{} installiert · jetzt aktiv für semantische Suche",
                                spec.label
                            ),
                            (i18n::UiLanguage::De, false) => format!(
                                "{} installiert · wähle „Verwenden“, um zu wechseln",
                                spec.label
                            ),
                            (i18n::UiLanguage::En, true) => {
                                format!("{} installed · now used for semantic search", spec.label)
                            }
                            (i18n::UiLanguage::En, false) => {
                                format!("{} installed · choose Use to switch to it", spec.label)
                            }
                        },
                        false,
                    );
                }
                Some(DownloadState::Cancelled) => {
                    self.runtime_downloads.remove(&id);
                    self.set_toast(
                        t(
                            lang,
                            "Runtime-Download abgebrochen · Teildatei zum Fortsetzen behalten",
                            "Runtime download cancelled · partial file kept for resume",
                        ),
                        false,
                    );
                }
                Some(DownloadState::Failed(error)) => {
                    self.runtime_downloads.remove(&id);
                    self.set_toast(error, true);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn use_runtime(&mut self, spec: &lore_core::runtime::RuntimeSpec) {
        let lang = self.ui_language;
        match lore_core::runtime::activate(spec) {
            Ok(()) => {
                self.reset_model_servers();
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!("{} für llama.cpp ausgewählt", spec.label),
                        i18n::UiLanguage::En => format!("{} selected for llama.cpp", spec.label),
                    },
                    false,
                );
            }
            Err(error) => self.set_toast(error.to_string(), true),
        }
    }

    pub(crate) fn delete_runtime(&mut self, spec: &lore_core::runtime::RuntimeSpec) {
        let lang = self.ui_language;
        if self.jobs.iter().any(|job| job.state == JobState::Running) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte auf laufende Aufträge, bevor du eine Runtime löschst",
                    "Wait for running jobs before deleting a runtime",
                ),
                true,
            );
            return;
        }
        if self.runtime_downloads.contains_key(&spec.id) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte auf aktive Runtime-Downloads vor dem Löschen",
                    "Wait for active runtime downloads before deleting",
                ),
                true,
            );
            return;
        }
        // Deletion runs on the search worker after the active router request
        // has stopped, so Windows is not asked to remove a mapped binary.
        self.search.clear_results();
        if let Err(error) = self.search_worker.delete_runtime(spec.id.clone()) {
            self.set_toast(error, true);
        } else {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => {
                        format!(
                            "Lösche {} · warte auf Beendigung aktiver Suchen",
                            spec.label
                        )
                    }
                    i18n::UiLanguage::En => format!(
                        "Deleting {} · waiting for any active search to finish",
                        spec.label
                    ),
                },
                false,
            );
        }
    }

    /// Resolve llama-server for a user-initiated operation. When none is
    /// installed, open the Models prompt instead of a dead-end toast.
    pub(crate) fn require_llama_server(&mut self) -> Option<PathBuf> {
        let path = lore_infer::default_llama_server();
        if path.is_none() {
            self.runtime_prompt = true;
        }
        path
    }

    pub(crate) fn use_model(&mut self, spec: &lore_core::ModelSpec) {
        let lang = self.ui_language;
        if self.deleting_models.contains(&spec.id) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis dieses Modell fertig gelöscht ist",
                    "Wait for this model to finish deleting",
                ),
                true,
            );
            return;
        }
        self.apply_selection(spec);
        self.reset_model_servers();
        match self.vault_config.save(&self.vault.config_path()) {
            Ok(()) => {
                let note = if spec.role == ModelRole::Embedding {
                    t(
                        lang,
                        " · `lore embed` ausführen, um Vektoren neu aufzubauen",
                        " · run `lore embed` to rebuild vectors",
                    )
                } else {
                    ""
                };
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!("{} ausgewählt{note}", spec.label),
                        i18n::UiLanguage::En => format!("{} selected{note}", spec.label),
                    },
                    false,
                );
            }
            Err(error) => self.set_toast(error.to_string(), true),
        }
    }
}
