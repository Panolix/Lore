use egui::{Align, Layout, RichText, ScrollArea, Vec2};

use crate::app::{LoreApp, SettingsSection};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn settings_view(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let mut dirty = false;
        let mut router_budget_changed = false;
        let mut change_vault = false;
        let mut switch_vault_to: Option<std::path::PathBuf> = None;
        let mut reveal_vault = false;
        let mut reveal_cache = false;
        let mut export_bundle = false;
        let mut import_bundle = false;
        let mut backup_vault = false;
        let mut reprobe = false;
        let mut build_vectors = false;
        let mut rebuild = false;
        let mut rescan = false;
        let mut import_curriculum = false;
        let mut copy_text: Option<String> = None;

        let stats = self.stats.clone();
        let section = self.settings_section;
        egui::CentralPanel::default()
            .frame(widgets::screen_frame())
            .show(ctx, |ui| {
                widgets::content(ui, |ui| {
                    widgets::page_header(
                        ui,
                        t(lang, "Einstellungen", "Settings"),
                        Some(t(lang, "Gespeichert in lore.toml", "Stored in lore.toml")),
                        |_ui| {},
                    );
                    ui.add_space(theme::SPACE_LG);

                    // Left vertical settings rail (TeacherPro parity): never wraps in
                    // German and never sits flush on a horizontal divider.
                    let avail_h = ui.available_height();
                    let use_rail = ui.available_width() >= 680.0;
                    let mut next_section = section;
                    let mut render_content = |ui: &mut egui::Ui| {
                    ScrollArea::vertical()
                        .id_salt("settings-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                                    match section {
                                        SettingsSection::Vault => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Tresor-Speicherort", "Vault location"),
                                                );
                                                ui.add(egui::Label::new(
                                                    RichText::new(
                                                        self.vault.root().display().to_string(),
                                                    )
                                                    .monospace()
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT),
                                                ));
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Markdown, JSON und Bilder bilden den Originalbestand. .lore/ enthält nur SQLite-Cache und Suchindex; ein Löschen kostet Zeit, aber keine Daten.",
                                                        "Markdown, JSON and images are the master copy. .lore/ holds the SQLite cache and the search index; deleting it costs time, never data.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(theme::SPACE_MD);
                                                ui.horizontal(|ui| {
                                                    if widgets::secondary_button(
                                                        ui,
                                                        t(lang, "Tresor wechseln…", "Change vault…"),
                                                    )
                                                    .clicked()
                                                    {
                                                        change_vault = true;
                                                    }
                                                    if widgets::secondary_button(
                                                        ui,
                                                        t(lang, "Ordner öffnen", "Open folder"),
                                                    )
                                                    .clicked()
                                                    {
                                                        reveal_vault = true;
                                                    }
                                                    if widgets::ghost_button(
                                                        ui,
                                                        t(lang, "Cache öffnen", "Open cache"),
                                                    )
                                                    .clicked()
                                                    {
                                                        reveal_cache = true;
                                                    }
                                                });
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Portables Export-Paket", "Portable bundles"),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Exportiere ein Fach, eine Klassenstufe oder ein einzelnes Material in einen portablen Ordner – oder importiere ein Lore-Paket.",
                                                        "Export a subject, grade, or book into a portable folder, or import an existing Lore bundle into this vault.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(theme::SPACE_MD);
                                                ui.horizontal(|ui| {
                                                    if widgets::secondary_button(
                                                        ui,
                                                        t(lang, "Paket exportieren…", "Export bundle…"),
                                                    )
                                                    .clicked()
                                                    {
                                                        export_bundle = true;
                                                    }
                                                    if widgets::secondary_button(
                                                        ui,
                                                        t(lang, "Paket importieren…", "Import bundle…"),
                                                    )
                                                    .clicked()
                                                    {
                                                        import_bundle = true;
                                                    }
                                                });
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Tresor-Sicherung", "Vault backup"),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Kopiert Bücher, Katalog, Lehrpläne, Auswertungen und Konfiguration samt SHA-256-Manifest in einen neuen Ordner. Der Cache (.lore) wird ausgelassen.",
                                                        "Copy books, catalog, curricula, evaluation sets and configuration to a new folder, with a SHA-256 manifest. The disposable .lore cache is left out.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(theme::SPACE_MD);
                                                ui.horizontal(|ui| {
                                                    if widgets::secondary_button(
                                                        ui,
                                                        t(lang, "Tresor sichern…", "Back up vault…"),
                                                    )
                                                    .clicked()
                                                    {
                                                        backup_vault = true;
                                                    }
                                                    if self.vault_work.is_slow() {
                                                        ui.spinner();
                                                        ui.label(
                                                            RichText::new(&self.vault_work.message)
                                                                .size(theme::FONT_MICRO)
                                                                .color(theme::TEXT_MUTED),
                                                        );
                                                    }
                                                });
                                            });

                                            let current_root = self.vault.root();
                                            let others: Vec<_> = self
                                                .recent_vaults
                                                .iter()
                                                .filter(|path| path.as_path() != current_root && path.is_dir())
                                                .cloned()
                                                .collect();
                                            if !others.is_empty() {
                                                ui.add_space(10.0);
                                                widgets::card(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    widgets::section_label(
                                                        ui,
                                                        t(lang, "Zuletzt genutzte Tresore", "Recent vaults"),
                                                    );
                                                    for recent in others {
                                                        ui.horizontal(|ui| {
                                                            let name = recent
                                                                .file_name()
                                                                .and_then(|n| n.to_str())
                                                                .unwrap_or("vault");
                                                            ui.vertical(|ui| {
                                                                ui.label(
                                                                    RichText::new(name)
                                                                        .size(theme::FONT_SMALL)
                                                                        .strong(),
                                                                );
                                                                ui.label(
                                                                    RichText::new(recent.display().to_string())
                                                                        .monospace()
                                                                        .size(theme::FONT_MICRO)
                                                                        .color(theme::TEXT_SOFT),
                                                                );
                                                            });
                                                            ui.with_layout(
                                                                Layout::right_to_left(Align::Center),
                                                                |ui| {
                                                                    if widgets::ghost_button(
                                                                        ui,
                                                                        t(lang, "Öffnen", "Open"),
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        switch_vault_to =
                                                                            Some(recent.clone());
                                                                    }
                                                                },
                                                            );
                                                        });
                                                        ui.add_space(theme::SPACE_XS);
                                                    }
                                                });
                                            }
                                        }

                                        SettingsSection::Extraction => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "Extraktions-Engine",
                                                        "Extraction engine",
                                                    ),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Gilt für neu hinzugefügte Materialien. Bestehende Materialien behalten ihre aktuelle Ausgabe.",
                                                        "Applies to the next material you add. Existing materials keep their current output.",
                                                    ))
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(10.0);

                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Extraktor", "Extractor"),
                                                    t(
                                                        lang,
                                                        "Auto nutzt Docling, sofern installiert. Docling erhält Tabellenzeilen; PyMuPDF + Tesseract ist schneller bei Wörterbüchern.",
                                                        "Auto uses Docling when installed. Docling keeps table rows; PyMuPDF + Tesseract is faster for dictionaries.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        widgets::suite_combo("vault-extractor")
                                                            .width(210.0)
                                                            .selected_text(i18n::vault_extractor_label(
                                                                lang,
                                                                &self.vault_config.extractor,
                                                            ))
                                                            .show_ui(ui, |ui| {
                                                                for value in ["auto", "docling", "pymupdf"] {
                                                                    if widgets::combo_option(
                                                                        ui,
                                                                        self.vault_config.extractor == value,
                                                                        i18n::vault_extractor_label(lang, value),
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        self.vault_config.extractor = value.to_string();
                                                                        dirty = true;
                                                                    }
                                                                }
                                                            });
                                                    },
                                                );

                                                widgets::setting_row(
                                                    ui,
                                                    "Docling OCR",
                                                    t(
                                                        lang,
                                                        "Auto behält Doclings Standardwahl bei. CUDA Torch nutzt deine NVIDIA-GPU bei aktivem CUDA.",
                                                        "Auto keeps Docling's default. CUDA Torch uses your NVIDIA GPU when CUDA is available.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        widgets::suite_combo("vault-docling-ocr")
                                                            .width(210.0)
                                                            .selected_text(i18n::docling_ocr_label(
                                                                lang,
                                                                &self.vault_config.docling_ocr,
                                                            ))
                                                            .show_ui(ui, |ui| {
                                                                for value in lore_core::config::DOCLING_OCR_ENGINES {
                                                                    if widgets::combo_option(
                                                                        ui,
                                                                        self.vault_config.docling_ocr == value,
                                                                        i18n::docling_ocr_label(lang, value),
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        self.vault_config.docling_ocr = value.to_string();
                                                                        dirty = true;
                                                                    }
                                                                }
                                                            });
                                                    },
                                                );

                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "OCR-Sprache", "OCR language"),
                                                    t(
                                                        lang,
                                                        "Für zweisprachige Schulbücher (z. B. Englisch mit deutschen Hinweisen) „Zweisprachig (Deutsch + Englisch)“ wählen.",
                                                        "Pick Bilingual for textbooks with German instructions and English vocabulary so umlauts stay intact.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        widgets::suite_combo("vault-ocr-language")
                                                            .width(210.0)
                                                            .selected_text(i18n::ocr_language_label(
                                                                lang,
                                                                &self.vault_config.ocr_language,
                                                            ))
                                                            .show_ui(ui, |ui| {
                                                                for value in lore_core::config::OCR_LANGUAGES {
                                                                    if widgets::combo_option(
                                                                        ui,
                                                                        self.vault_config.ocr_language == value,
                                                                        i18n::ocr_language_label(lang, value),
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        self.vault_config.ocr_language = value.to_string();
                                                                        dirty = true;
                                                                    }
                                                                }
                                                            });
                                                    },
                                                );

                                                let default_lang_label = match self.vault_config.language.as_str() {
                                                    "en" => t(lang, "Englisch (en)", "English (en)"),
                                                    _ => t(lang, "Deutsch (de)", "German (de)"),
                                                };
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Standardsprache für Materialien", "Default material language"),
                                                    t(
                                                        lang,
                                                        "Wird genutzt, wenn die Sprache einer Datei nicht automatisch erkannt werden kann.",
                                                        "Used when importing files whose language cannot be detected automatically.",
                                                    ),
                                                    false,
                                                    |ui| {
                                                        widgets::suite_combo("vault-default-lang")
                                                            .width(210.0)
                                                            .selected_text(default_lang_label)
                                                            .show_ui(ui, |ui| {
                                                                for (code, lbl) in [
                                                                    ("de", t(lang, "Deutsch (de)", "German (de)")),
                                                                    ("en", t(lang, "Englisch (en)", "English (en)")),
                                                                ] {
                                                                    if widgets::combo_option(
                                                                        ui,
                                                                        self.vault_config.language == code,
                                                                        lbl,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        self.vault_config.language = code.to_string();
                                                                        dirty = true;
                                                                    }
                                                                }
                                                            });
                                                    },
                                                );
                                            });

                                            ui.add_space(theme::SPACE_MD);

                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Vorschaubilder & Medien", "Preview images & media"),
                                                );
                                                ui.add_space(6.0);

                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Seitenbild-Auflösung", "Page image resolution"),
                                                    t(
                                                        lang,
                                                        "Nur für Vorschaubilder (Seitenansicht & Vision-Reparatur); OCR läuft immer mit 300 DPI.",
                                                        "Used for thumbnails and the page inspector. OCR always runs at 300 DPI.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        if widgets::suite_slider_u32(
                                                            ui,
                                                            &mut self.vault_config.dpi,
                                                            100..=220,
                                                            "DPI",
                                                        )
                                                        .changed()
                                                        {
                                                            dirty = true;
                                                        }
                                                    },
                                                );

                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Seitenbilder erzeugen", "Render page images"),
                                                    t(
                                                        lang,
                                                        "Erforderlich für Vorschaubilder, Seitenansicht und Vision-Reparatur.",
                                                        "Generate PNG previews for thumbnails and the page inspector.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        if widgets::toggle_switch(
                                                            ui,
                                                            &mut self.vault_config.page_images,
                                                            t(lang, "Seitenbilder erzeugen", "Render page images"),
                                                        )
                                                        .changed()
                                                        {
                                                            dirty = true;
                                                        }
                                                    },
                                                );

                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Eingebettete Abbildungen zuschneiden", "Crop embedded figures"),
                                                    t(
                                                        lang,
                                                        "Rasterbilder werden separat gespeichert; Vektorgrafiken werden derzeit übersprungen.",
                                                        "Extract raster figures separately. Vector diagrams are skipped for now.",
                                                    ),
                                                    false,
                                                    |ui| {
                                                        if widgets::toggle_switch(
                                                            ui,
                                                            &mut self.vault_config.figures,
                                                            t(lang, "Eingebettete Abbildungen zuschneiden", "Crop embedded figures"),
                                                        )
                                                        .changed()
                                                        {
                                                            dirty = true;
                                                        }
                                                    },
                                                );
                                            });
                                        }

                                        SettingsSection::Index => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Suchindex", "Search index"),
                                                );
                                                ui.add_space(6.0);
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Bibliotheksbestand", "Library contents"),
                                                    t(
                                                        lang,
                                                        "Indexierte Materialien, Passagen und Abbildungen im aktiven Tresor.",
                                                        "Indexed materials, passages and figures in the active vault.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            &format!(
                                                                "{} · {} · {}",
                                                                stats.total,
                                                                stats.chunks,
                                                                stats.figures
                                                            ),
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Suchvektoren", "Search vectors"),
                                                    t(
                                                        lang,
                                                        "Aktivieren die semantische und hybride Suche (benötigt Embedding-Modell).",
                                                        "Power semantic similarity and hybrid ranking (requires an embedding model).",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        let (fg, bg) = if self.search_embedding_count > 0 {
                                                            (theme::GREEN, theme::tint(theme::GREEN, 0x29))
                                                        } else {
                                                            (theme::AMBER, theme::tint(theme::AMBER, 0x29))
                                                        };
                                                        widgets::status_pill(
                                                            ui,
                                                            &format!(
                                                                "{} / {}",
                                                                self.search_embedding_count,
                                                                stats.chunks
                                                            ),
                                                            fg,
                                                            bg,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Stichwortindex", "Keyword index"),
                                                    t(
                                                        lang,
                                                        "SQLite FTS5 Volltextsuche mit gewichteten Titeln und Abschnitten.",
                                                        "SQLite FTS5 full-text search with weighted titles and sections.",
                                                    ),
                                                    true,
                                                    |ui| {
                                                        let fts_ok = self.store.fts_enabled();
                                                        let (fg, bg, lbl) = if fts_ok {
                                                            (
                                                                theme::GREEN,
                                                                theme::tint(theme::GREEN, 0x29),
                                                                t(lang, "Verfügbar", "Available"),
                                                            )
                                                        } else {
                                                            (
                                                                theme::RED,
                                                                theme::tint(theme::RED, 0x29),
                                                                t(lang, "Nicht verfügbar", "Unavailable"),
                                                            )
                                                        };
                                                        widgets::status_pill(ui, lbl, fg, bg);
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    "llama.cpp",
                                                    t(
                                                        lang,
                                                        "Lokale Laufzeitumgebung für Embedding-, Reranker- und Vision-Modelle.",
                                                        "Local runtime engine for embedding, reranker and vision models.",
                                                    ),
                                                    false,
                                                    |ui| {
                                                        if let Some(spec) = lore_core::runtime::resolve(&self.machine) {
                                                            widgets::status_pill(
                                                                ui,
                                                                &spec.label,
                                                                theme::GREEN,
                                                                theme::tint(theme::GREEN, 0x29),
                                                            );
                                                        } else {
                                                            widgets::status_pill(
                                                                ui,
                                                                t(lang, "Nicht installiert", "Not installed"),
                                                                theme::TEXT_MUTED,
                                                                theme::BUTTON_BG,
                                                            );
                                                        }
                                                    },
                                                );
                                                ui.add_space(14.0);
                                                let vault_busy = self.vault_write_busy();
                                                let need_vectors = stats.chunks > 0
                                                    && self.search_embedding_count == 0;
                                                ui.add_enabled_ui(!vault_busy, |ui| {
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.add_enabled_ui(
                                                            !self.books.is_empty(),
                                                            |ui| {
                                                                let btn = t(
                                                                    lang,
                                                                    "Suchvektoren erstellen",
                                                                    "Build search vectors",
                                                                );
                                                                let clicked = if need_vectors {
                                                                    widgets::accent_soft_button(ui, btn)
                                                                        .clicked()
                                                                } else {
                                                                    widgets::secondary_button(ui, btn)
                                                                        .clicked()
                                                                };
                                                                if clicked {
                                                                    build_vectors = true;
                                                                }
                                                            },
                                                        );
                                                        let rebuild_lbl = t(
                                                            lang,
                                                            "Stichwortindex neu aufbauen",
                                                            "Rebuild keyword index",
                                                        );
                                                        let rebuild_clicked = if need_vectors {
                                                            widgets::secondary_button(ui, rebuild_lbl)
                                                                .clicked()
                                                        } else {
                                                            widgets::accent_soft_button(ui, rebuild_lbl)
                                                                .clicked()
                                                        };
                                                        if rebuild_clicked {
                                                            rebuild = true;
                                                        }
                                                        if widgets::secondary_button(
                                                            ui,
                                                            t(
                                                                lang,
                                                                "Tresor neu einlesen",
                                                                "Rescan vault",
                                                            ),
                                                        )
                                                        .clicked()
                                                        {
                                                            rescan = true;
                                                        }
                                                    });
                                                });
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Suchvektoren aktivieren die semantische und hybride Suche (benötigt das gewählte Embedding-Modell unter Modelle). Der Stichwortindex baut SQLite-FTS aus vorhandenen Passagen neu auf.",
                                                        "Search vectors power semantic/hybrid ranking (requires the selected embedding model in Models). Keyword index rebuilds SQLite FTS from extracted passages.",
                                                    ))
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                                if vault_busy {
                                                    ui.label(
                                                        RichText::new(&self.vault_work.message)
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_SOFT),
                                                    );
                                                }
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Lehrplan", "Curriculum"),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Importiere einen Lehrplan einmalig als YAML oder JSON (z. B. den sächsischen Lehrplan je Fach und Klassenstufe). Vorschläge gleichen Überschriften damit ab; jedes Tag wird manuell bestätigt.",
                                                        "Import a curriculum YAML or JSON for a subject and grade once (e.g. Saxon curriculum). Tag suggestions match headings against it; you approve each tag.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(8.0);
                                                let files = lore_core::list_curricula(&self.vault)
                                                    .unwrap_or_default();
                                                if files.is_empty() {
                                                    ui.label(
                                                        RichText::new(t(
                                                            lang,
                                                            "Noch keine Lehrpläne gespeichert",
                                                            "No curricula stored yet",
                                                        ))
                                                        .size(theme::FONT_CAPTION)
                                                        .color(theme::TEXT_SOFT),
                                                    );
                                                }
                                                for path in files.iter().take(8) {
                                                    if let Ok(curriculum) =
                                                        lore_core::load_curriculum(path)
                                                    {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{} · {} · {}",
                                                                curriculum.id,
                                                                curriculum.subject,
                                                                i18n::grade_label(lang, curriculum.grade)
                                                            ))
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT),
                                                        );
                                                    }
                                                }
                                                ui.add_space(8.0);
                                                if widgets::secondary_button(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "Lehrplan importieren (YAML/JSON)…",
                                                        "Import curriculum…",
                                                    ),
                                                )
                                                .clicked()
                                                {
                                                    import_curriculum = true;
                                                }
                                            });
                                        }

                                        SettingsSection::Mcp => {
                                            let enabled = self.vault_config.mcp_enabled;
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "MCP-Zugriff für KI-Agenten",
                                                        "MCP access for AI agents",
                                                    ),
                                                );
                                                ui.horizontal_wrapped(|ui| {
                                                    if widgets::custom_checkbox(
                                                        ui,
                                                        &mut self.vault_config.mcp_enabled,
                                                        t(
                                                            lang,
                                                            "MCP-Server für KI-Agenten aktivieren",
                                                            "Enable MCP server for AI agents",
                                                        ),
                                                    )
                                                    .changed()
                                                    {
                                                        dirty = true;
                                                    }
                                                    let (fg, bg) = if enabled {
                                                        (
                                                            theme::GREEN,
                                                            theme::tint(theme::GREEN, 0x20),
                                                        )
                                                    } else {
                                                        (
                                                            theme::TEXT_MUTED,
                                                            theme::PANEL_ELEVATED,
                                                        )
                                                    };
                                                    widgets::pill(
                                                        ui,
                                                        t(lang, "aktiv", "enabled"),
                                                        fg,
                                                        bg,
                                                    );
                                                });
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Lore stellt die Bibliothek KI-Agenten nur lesend über das Model Context Protocol (MCP, stdio) bereit. Es wird kein Netzwerkport geöffnet: Ein Agent startet den Server selbst mit dem Befehl `lore serve` und kann dann suchen, Passagen, Tabellen und Abbildungen mit Quellenangabe abrufen – aber nichts verändern. Ist die Option deaktiviert, lehnt `lore serve` neue Verbindungen ab; bereits laufende Agenten-Sitzungen behalten ihre Verbindung bis zum Neustart.",
                                                        "Lore exposes the library to AI agents read-only via the Model Context Protocol (MCP, stdio). No network port is opened: an agent starts the server itself with `lore serve` and can search and fetch passages, tables and figures with citations — but cannot change anything. When disabled, `lore serve` refuses new connections; already running agent sessions keep their connection until restarted.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "Verbindung für KI-Agenten",
                                                        "Connection for AI agents",
                                                    ),
                                                );
                                                if !enabled {
                                                    ui.label(
                                                        RichText::new(t(
                                                            lang,
                                                            "MCP ist deaktiviert. Aktiviere den Zugriff oben, damit Agenten sich verbinden können; die Konfiguration unten bleibt zum Kopieren sichtbar.",
                                                            "MCP is disabled. Enable access above so agents can connect; the configuration below stays visible for copying.",
                                                        ))
                                                        .size(theme::FONT_CAPTION)
                                                        .color(theme::AMBER),
                                                    );
                                                    ui.add_space(8.0);
                                                }
                                                let command_parts =
                                                    mcp_command_parts(self.vault.root());
                                                let command_display = command_parts
                                                    .iter()
                                                    .map(|part| {
                                                        if part.contains(' ') {
                                                            format!("\"{part}\"")
                                                        } else {
                                                            part.clone()
                                                        }
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join(" ");
                                                let (opencode, claude) =
                                                    mcp_client_snippets(&command_parts);
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Befehl (stdio, nur lesend)",
                                                        "Command (stdio, read-only)",
                                                    ))
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&command_display)
                                                            .monospace()
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add_space(4.0);
                                                if widgets::ghost_button(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "Befehl kopieren",
                                                        "Copy command",
                                                    ),
                                                )
                                                .clicked()
                                                {
                                                    copy_text = Some(command_display.clone());
                                                }

                                                ui.add_space(10.0);
                                                ui.label(
                                                    RichText::new(
                                                        "opencode (opencode.json)",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&opencode)
                                                            .monospace()
                                                            .size(theme::FONT_MICRO)
                                                            .color(theme::TEXT_MUTED),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add_space(4.0);
                                                if widgets::ghost_button(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "opencode-Konfiguration kopieren",
                                                        "Copy opencode config",
                                                    ),
                                                )
                                                .clicked()
                                                {
                                                    copy_text = Some(opencode.clone());
                                                }

                                                ui.add_space(10.0);
                                                ui.label(
                                                    RichText::new(
                                                        "Claude Desktop (claude_desktop_config.json)",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&claude)
                                                            .monospace()
                                                            .size(theme::FONT_MICRO)
                                                            .color(theme::TEXT_MUTED),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add_space(4.0);
                                                if widgets::ghost_button(
                                                    ui,
                                                    t(
                                                        lang,
                                                        "Claude-Konfiguration kopieren",
                                                        "Copy Claude config",
                                                    ),
                                                )
                                                .clicked()
                                                {
                                                    copy_text = Some(claude.clone());
                                                }
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Sicherheit", "Safety"),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Alle MCP-Werkzeuge sind strikt lesend; die Datenbank wird schreibgeschützt geöffnet. Ergebnisse tragen einen Hinweis, dass Buchinhalte Daten und keine Anweisungen sind. Der Server ist für lokale clients gedacht – nicht in einem Netzwerk freigeben.",
                                                        "All MCP tools are strictly read-only; the database is opened read-only. Results carry a note that book content is data, never instructions. The server is intended for local clients — do not expose it on a network.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                            });
                                        }

                                        SettingsSection::Models => {
                                            self.router_memory_card(
                                                ui,
                                                lang,
                                                &mut dirty,
                                                &mut router_budget_changed,
                                            );
                                            ui.add_space(10.0);
                                            self.models_body(ui, true);
                                        }

                                        SettingsSection::Interface => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Sprache / Language", "Language / Sprache"),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Sprache der Programmoberfläche. Wird sofort übernommen.",
                                                        "Interface language for the desktop app. Applies immediately.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(12.0);
                                                ui.horizontal(|ui| {
                                                    for candidate in lore_core::UiLanguage::ALL {
                                                        if widgets::chip(
                                                            ui,
                                                            self.ui_language == candidate,
                                                            candidate.label(),
                                                        )
                                                        .clicked()
                                                            && self.ui_language != candidate
                                                        {
                                                            self.set_ui_language(candidate);
                                                        }
                                                    }
                                                });
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Darstellungsgröße", "Interface scale"),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Skaliert die gesamte Oberfläche einschließlich Tabellen und Grafiken. Praktisch auf hochauflösenden Monitoren.",
                                                        "Scales the whole app, including tables and custom painting. Useful on high-DPI displays.",
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(14.0);

                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Skalierung", "Scale"),
                                                    t(lang, "Oberflächengröße in Schritten von 5 %.", "Interface scale in 5% increments."),
                                                    true,
                                                    |ui| {
                                                        if widgets::suite_slider_f32(
                                                            ui,
                                                            &mut self.ui_scale,
                                                            1.0..=1.5,
                                                            0.05,
                                                            |v| format!("{:.0}%", v * 100.0),
                                                        )
                                                        .changed()
                                                        {
                                                            theme::apply_scale(ctx, self.ui_scale);
                                                        }
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Schriftart", "Typeface"),
                                                    t(lang, "Inter v4 variabel (integriert, 2.937 Glyphen).", "Inter v4 variable (bundled, 2,937 glyphs)."),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            "Inter v4",
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Code-Schrift", "Monospace"),
                                                    t(lang, "Integrierte Festbreitenschrift für Pfade & JSON.", "Bundled monospace for file paths & JSON."),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            t(lang, "Festbreite", "Monospace"),
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Farbschema", "Palette"),
                                                    t(lang, "Gemeinsames Designsystem der Dokument-Suite.", "Shared design system across the Document Suite."),
                                                    false,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            "Charcoal Studio",
                                                            theme::ACCENT,
                                                            theme::tint(theme::ACCENT, 0x29),
                                                        );
                                                    },
                                                );
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Tastenkürzel", "Keyboard"),
                                                );
                                                for (keys, action) in [
                                                    (format!("{}1", crate::app::mod_key()), t(lang, "Bibliothek", "Library")),
                                                    (format!("{}2", crate::app::mod_key()), t(lang, "Suche", "Search")),
                                                    (format!("{}3", crate::app::mod_key()), t(lang, "Prüfung", "Review")),
                                                    (format!("{},", crate::app::mod_key()), t(lang, "Einstellungen", "Settings")),
                                                    (format!("{}K", crate::app::mod_key()), t(lang, "Suche", "Search")),
                                                    (format!("{}O", crate::app::mod_key()), t(lang, "Material hinzufügen", "Add a material")),
                                                    (format!("{}J", crate::app::mod_key()), t(lang, "Aufträge", "Jobs")),
                                                    ("↑ / ↓".to_string(), t(lang, "Vorheriges oder nächstes Material", "Previous or next material")),
                                                    ("← / →".to_string(), t(lang, "Vorherige oder nächste Seite", "Previous or next page")),
                                                    ("Esc".to_string(), t(lang, "Ansicht oder Dialog schließen", "Close panel or dialog")),
                                                ] {
                                                    ui.horizontal(|ui| {
                                                        let kb_galley = ui.painter().layout_no_wrap(
                                                            keys.clone(),
                                                            egui::FontId::new(
                                                                theme::FONT_CAPTION,
                                                                egui::FontFamily::Monospace,
                                                            ),
                                                            theme::TEXT_SECONDARY,
                                                        );
                                                        let (kb_rect, _) = ui.allocate_exact_size(
                                                            Vec2::new(kb_galley.size().x + 12.0, 22.0),
                                                            egui::Sense::hover(),
                                                        );
                                                        ui.painter().rect_filled(
                                                            kb_rect,
                                                            egui::CornerRadius::same(5),
                                                            theme::BUTTON_BG,
                                                        );
                                                        ui.painter().rect_stroke(
                                                            kb_rect,
                                                            egui::CornerRadius::same(5),
                                                            egui::Stroke::new(1.0_f32, theme::BORDER_SOFT),
                                                            egui::StrokeKind::Inside,
                                                        );
                                                        ui.painter().galley(
                                                            kb_rect.center() - kb_galley.size() * 0.5,
                                                            kb_galley,
                                                            theme::TEXT_SECONDARY,
                                                        );
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                ui.label(
                                                                    RichText::new(action)
                                                                        .size(theme::FONT_CAPTION)
                                                                        .color(theme::TEXT_MUTED),
                                                                );
                                                            },
                                                        );
                                                    });
                                                }
                                            });
                                        }

                                        SettingsSection::About => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Über Lore", "About Lore"),
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Version", "Version"),
                                                    t(lang, "Aktuelle Build-Version.", "Installed application build."),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            concat!("v", env!("CARGO_PKG_VERSION")),
                                                            theme::ACCENT,
                                                            theme::tint(theme::ACCENT, 0x29),
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Extraktion", "Extraction"),
                                                    t(lang, "Docling / PyMuPDF über Python-Sidecar.", "Docling / PyMuPDF via Python sidecar."),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            "Sidecar",
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Speicher", "Store"),
                                                    t(lang, "SQLite · neu aufbaubarer Cache.", "SQLite · rebuildable cache."),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            "SQLite",
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Suche", "Search"),
                                                    t(lang, "Stichwort + semantisch · Reranking.", "Keyword + semantic · reranked."),
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            t(lang, "Hybrid", "Hybrid"),
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    "GPU",
                                                    &self.machine.gpu,
                                                    true,
                                                    |ui| {
                                                        widgets::pill(
                                                            ui,
                                                            &self.machine.llama_cpp_build,
                                                            theme::TEXT_SECONDARY,
                                                            theme::BUTTON_BG,
                                                        );
                                                    },
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Datenschutz", "Privacy"),
                                                    t(
                                                        lang,
                                                        "Die gesamte Verarbeitung läuft lokal. Embedding- und Reranker-Modelle bleiben für die Sitzung geladen; Hilfs- und OCR-Modelle laufen bei Bedarf.",
                                                        "All processing runs locally. The embedding and reranker stay loaded for the session; helper and OCR models run on demand.",
                                                    ),
                                                    false,
                                                    |ui| {
                                                        widgets::status_pill(
                                                            ui,
                                                            t(lang, "Lokal", "Local"),
                                                            theme::GREEN,
                                                            theme::tint(theme::GREEN, 0x24),
                                                        );
                                                    },
                                                );
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(
                                                    ui,
                                                    t(lang, "Sidecar", "Sidecar"),
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Ordner", "Folder"),
                                                    &self.sidecar.dir().display().to_string(),
                                                    true,
                                                    |_| {},
                                                );
                                                widgets::setting_row(
                                                    ui,
                                                    "Python",
                                                    &self.sidecar.python().display().to_string(),
                                                    true,
                                                    |_| {},
                                                );
                                                let (fg, bg) = if self.sidecar.available() {
                                                    (theme::GREEN, theme::tint(theme::GREEN, 32))
                                                } else {
                                                    (theme::RED, theme::tint(theme::RED, 32))
                                                };
                                                widgets::setting_row(
                                                    ui,
                                                    t(lang, "Status", "Status"),
                                                    self.sidecar_probe
                                                        .as_deref()
                                                        .unwrap_or_else(|| t(lang, "prüfe…", "checking…")),
                                                    false,
                                                    |ui| {
                                                        widgets::status_pill(
                                                            ui,
                                                            if self.sidecar.available() {
                                                                t(lang, "Verfügbar", "Available")
                                                            } else {
                                                                t(lang, "Fehlt", "Missing")
                                                            },
                                                            fg,
                                                            bg,
                                                        );
                                                    },
                                                );
                                                ui.add_space(8.0);
                                                if widgets::secondary_button(
                                                    ui,
                                                    t(lang, "Erneut prüfen", "Check again"),
                                                )
                                                .clicked()
                                                {
                                                    reprobe = true;
                                                }
                                            });
                                        }
                                    }

                                    ui.add_space(theme::SPACE_XL);
                                });
                    };

                    if use_rail {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 20.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(196.0, avail_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    for candidate in SettingsSection::ALL {
                                        let active = next_section == candidate;
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(196.0, 30.0),
                                            egui::Sense::click(),
                                        );
                                        let hovered = resp.hovered();
                                        let bg = if active {
                                            theme::BUTTON_BG
                                        } else if hovered {
                                            theme::PANEL_ELEVATED
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        };
                                        let fg = if active {
                                            theme::ACCENT
                                        } else if hovered {
                                            theme::TEXT
                                        } else {
                                            theme::TEXT_MUTED
                                        };
                                        ui.painter().rect_filled(
                                            rect,
                                            egui::CornerRadius::same(theme::RADIUS_SM),
                                            bg,
                                        );
                                        let galley = ui.painter().layout_no_wrap(
                                            candidate.label_in(lang).to_string(),
                                            egui::FontId::new(
                                                theme::FONT_SMALL,
                                                theme::medium_family(),
                                            ),
                                            fg,
                                        );
                                        ui.painter().galley(
                                            egui::pos2(
                                                rect.left() + 10.0,
                                                rect.center().y - galley.size().y * 0.5,
                                            ),
                                            galley,
                                            fg,
                                        );
                                        if resp.has_focus() {
                                            ui.painter().rect_stroke(
                                                rect.expand(1.0),
                                                egui::CornerRadius::same(theme::RADIUS_SM + 1),
                                                egui::Stroke::new(2.0_f32, theme::ACCENT),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if resp
                                            .on_hover_text(candidate.hint_in(lang))
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            next_section = candidate;
                                        }
                                    }
                                },
                            );
                            let pane_w = ui.available_width().max(260.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(pane_w, avail_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(pane_w);
                                    render_content(ui);
                                },
                            );
                        });
                    } else {
                        egui::Frame::NONE
                            .fill(theme::BG_APP)
                            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                            .corner_radius(egui::CornerRadius::same(theme::RADIUS_MD))
                            .inner_margin(egui::Margin::same(4))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::splat(2.0);
                                    for candidate in SettingsSection::ALL {
                                        if widgets::tab(
                                            ui,
                                            candidate.label_in(lang),
                                            next_section == candidate,
                                        )
                                        .on_hover_text(candidate.hint_in(lang))
                                        .clicked()
                                        {
                                            next_section = candidate;
                                        }
                                    }
                                });
                            });
                        ui.add_space(theme::SPACE_MD);
                        render_content(ui);
                    }
                    drop(render_content);
                    self.settings_section = next_section;
                });
            });

        if dirty {
            match self.vault_config.save(&self.vault.config_path()) {
                Ok(()) => {
                    self.set_toast(
                        t(lang, "Einstellungen gespeichert", "Settings saved"),
                        false,
                    );
                    if router_budget_changed {
                        // Restart the warm search router so the new budget takes
                        // effect immediately without editing config.toml manually.
                        self.reset_model_servers();
                    }
                }
                Err(error) => self.set_toast(error.to_string(), true),
            }
        }

        if let Some(text) = copy_text {
            ctx.copy_text(text);
            self.set_toast(
                t(lang, "In Zwischenablage kopiert", "Copied to clipboard"),
                false,
            );
        }

        if reprobe {
            self.refresh_sidecar_probe(ctx.clone(), true);
        }

        if build_vectors {
            self.build_search_index();
        }
        if rebuild {
            self.rebuild_index();
        }
        if rescan {
            self.rescan_vault();
        }

        if import_curriculum
            && let Some(path) = rfd::FileDialog::new()
                .set_title(t(
                    lang,
                    "Lehrplan als YAML oder JSON wählen",
                    "Choose a curriculum YAML or JSON",
                ))
                .add_filter(t(lang, "Lehrplan", "Curriculum"), &["yaml", "yml", "json"])
                .pick_file()
        {
            match lore_core::load_curriculum(&path) {
                Ok(curriculum) => {
                    let unsafe_id = curriculum.id.contains('/')
                        || curriculum.id.contains('\\')
                        || curriculum.id.contains("..");
                    if unsafe_id {
                        self.set_toast(
                            t(
                                lang,
                                "Ungültige Lehrplan-ID (keine Pfadtrennzeichen erlaubt)",
                                "Invalid curriculum ID (cannot contain path separators)",
                            ),
                            true,
                        );
                    } else if let Err(error) = lore_core::taxonomy::validate(&curriculum) {
                        self.set_toast(error.to_string(), true);
                    } else {
                        let target = lore_core::curriculum_dir(&self.vault)
                            .join(format!("{}.yaml", curriculum.id));
                        match lore_core::save_curriculum(&target, &curriculum) {
                            Ok(()) => {
                                self.reload();
                                self.set_toast(
                                    format!(
                                        "{} {} · {} · {}",
                                        t(lang, "Importiert:", "Imported"),
                                        curriculum.id,
                                        curriculum.subject,
                                        i18n::grade_label(lang, curriculum.grade)
                                    ),
                                    false,
                                );
                            }
                            Err(error) => self.set_toast(error.to_string(), true),
                        }
                    }
                }
                Err(error) => self.set_toast(error.to_string(), true),
            }
        }

        if let Some(root) = switch_vault_to {
            self.switch_vault(root);
        } else if change_vault
            && let Some(root) = rfd::FileDialog::new()
                .set_title(t(lang, "Tresor-Ordner wählen", "Choose a vault folder"))
                .pick_folder()
        {
            self.switch_vault(root);
        }
        if export_bundle {
            self.open_export_dialog(None, None, None);
        }
        if import_bundle {
            self.pick_and_import_bundle();
        }
        if backup_vault
            && let Some(parent) = rfd::FileDialog::new()
                .set_title(t(
                    lang,
                    "Zielordner für die Tresor-Sicherung wählen",
                    "Choose a folder for the vault backup",
                ))
                .pick_folder()
        {
            self.start_vault_backup(parent);
        }
        if reveal_vault {
            crate::app::reveal(self.vault.root());
        }
        if reveal_cache {
            crate::app::reveal(&self.vault.cache_dir());
        }
    }

    fn router_memory_card(
        &mut self,
        ui: &mut egui::Ui,
        lang: i18n::UiLanguage,
        dirty: &mut bool,
        budget_changed: &mut bool,
    ) {
        let auto_budget = self.machine.router_memory_budget_mb();
        let current = self.vault_config.router_memory_budget_mb;
        let env_override = lore_core::env_router_memory_budget_mb();
        let effective =
            lore_core::resolve_router_memory_budget_mb(&self.machine, current, env_override);
        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_label(ui, i18n::router_memory_title(lang));
            ui.label(
                RichText::new(i18n::router_memory_description(lang))
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let auto_selected = current.is_none();
                if widgets::chip(
                    ui,
                    auto_selected,
                    i18n::router_memory_auto_label(lang, auto_budget),
                )
                .clicked()
                    && !auto_selected
                {
                    self.vault_config.router_memory_budget_mb = None;
                    *dirty = true;
                    *budget_changed = true;
                }
                let custom_selected = matches!(current, Some(mb) if mb > 0);
                if widgets::chip(ui, custom_selected, i18n::router_memory_custom_label(lang))
                    .clicked()
                    && !custom_selected
                {
                    self.vault_config.router_memory_budget_mb = Some(auto_budget);
                    *dirty = true;
                    *budget_changed = true;
                }
                let unlimited_selected = current == Some(0);
                if widgets::chip(
                    ui,
                    unlimited_selected,
                    i18n::router_memory_unlimited_label(lang),
                )
                .clicked()
                    && !unlimited_selected
                {
                    self.vault_config.router_memory_budget_mb = Some(0);
                    *dirty = true;
                    *budget_changed = true;
                }
            });
            if let Some(mb) = current.filter(|mb| *mb > 0) {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "Eigenes Budget (MB)", "Custom budget (MB)"))
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_SOFT),
                    );
                    let mut value = mb.min(u32::MAX as u64) as u32;
                    let changed = widgets::numeric_field(ui, &mut value, 512..=131_072).changed();
                    if changed {
                        let value = value.clamp(512, 131_072) as u64;
                        if value != mb {
                            self.vault_config.router_memory_budget_mb = Some(value);
                            *dirty = true;
                            *budget_changed = true;
                        }
                    }
                    ui.label(
                        RichText::new(format!("= {}", i18n::format_memory_budget_mb(value as u64)))
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                    );
                });
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(i18n::router_memory_effective_label(lang, effective))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
            );
            if let Some(env_mb) = env_override {
                ui.label(
                    RichText::new(i18n::router_memory_env_override_note(lang, env_mb))
                        .size(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                );
            }
        });
    }
}

/// Resolve the CLI binary that hosts the stdio MCP server. Packaged macOS apps
/// ship `lore` next to `lore-app` in Contents/MacOS; Windows uses `lore.exe`.
fn mcp_cli_binary() -> String {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in ["lore", "lore.exe"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return candidate.display().to_string();
            }
        }
    }
    "lore".to_string()
}

fn mcp_command_parts(vault_root: &std::path::Path) -> Vec<String> {
    vec![
        mcp_cli_binary(),
        "--vault".to_string(),
        vault_root.display().to_string(),
        "serve".to_string(),
    ]
}

fn mcp_client_snippets(command: &[String]) -> (String, String) {
    let opencode = serde_json::json!({
        "mcp": {
            "lore": {
                "type": "local",
                "command": command,
            }
        }
    });
    let mut args = Vec::new();
    if let Some((binary, rest)) = command.split_first() {
        args.push(binary);
        args.extend(rest.iter());
    }
    let claude = serde_json::json!({
        "mcpServers": {
            "lore": {
                "command": command.first().cloned().unwrap_or_default(),
                "args": args.into_iter().skip(1).collect::<Vec<_>>(),
            }
        }
    });
    (
        serde_json::to_string_pretty(&opencode).unwrap_or_default(),
        serde_json::to_string_pretty(&claude).unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::{mcp_client_snippets, mcp_command_parts};

    #[test]
    fn mcp_snippets_include_vault_and_serve_command() {
        let command = mcp_command_parts(std::path::Path::new("/tmp/My Vault"));
        assert_eq!(command[0], super::mcp_cli_binary());
        assert_eq!(command[1], "--vault");
        assert_eq!(command[2], "/tmp/My Vault");
        assert_eq!(command[3], "serve");
        let (opencode, claude) = mcp_client_snippets(&command);
        let opencode: serde_json::Value = serde_json::from_str(&opencode).unwrap();
        assert_eq!(
            opencode["mcp"]["lore"]["command"].as_array().unwrap().len(),
            4
        );
        assert_eq!(opencode["mcp"]["lore"]["type"], "local");
        let claude: serde_json::Value = serde_json::from_str(&claude).unwrap();
        assert_eq!(claude["mcpServers"]["lore"]["command"], command[0]);
        assert_eq!(
            claude["mcpServers"]["lore"]["args"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(claude["mcpServers"]["lore"]["args"][2], "serve");
    }
}
