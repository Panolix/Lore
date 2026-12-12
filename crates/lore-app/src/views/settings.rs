use egui::{Align, Color32, Layout, RichText, ScrollArea, Vec2};

use crate::app::{LoreApp, SettingsSection};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn settings_view(&mut self, ctx: &egui::Context) {
        let mut dirty = false;
        let mut change_vault = false;
        let mut switch_vault_to: Option<std::path::PathBuf> = None;
        let mut reveal_vault = false;
        let mut reveal_cache = false;
        let mut export_bundle = false;
        let mut import_bundle = false;
        let mut reprobe = false;
        let mut rebuild = false;
        let mut rescan = false;
        let mut open_models = false;
        let mut setup_models = false;
        let mut import_curriculum = false;

        let stats = self.stats.clone();
        let section = self.settings_section;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(
                        theme::SPACE_XL as i8,
                        theme::SPACE_XL as i8,
                    )),
            )
            .show(ctx, |ui| {
                widgets::content(ui, |ui| {
                    widgets::page_header(
                        ui,
                        "Settings",
                        Some("Stored in lore.toml"),
                        |_ui| {},
                    );
                    ui.add_space(theme::SPACE_MD);

                    ui.horizontal_wrapped(|ui| {
                        for candidate in SettingsSection::ALL {
                            if widgets::tab(
                                ui,
                                candidate.label(),
                                self.settings_section == candidate,
                            )
                            .on_hover_text(candidate.hint())
                            .clicked()
                            {
                                self.settings_section = candidate;
                            }
                        }
                    });
                    let (rule, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(rule, 0, theme::BORDER);
                    ui.add_space(theme::SPACE_MD);

                    ScrollArea::vertical()
                        .id_salt("settings-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                                    match section {
                                        SettingsSection::Vault => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Vault location");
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
                                                    RichText::new(
                                                        "Markdown, JSON and images are the master copy. \
                                                         .lore/ holds the SQLite cache and the search index; \
                                                         deleting it costs time, never data.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(theme::SPACE_MD);
                                                ui.horizontal(|ui| {
                                                    if widgets::primary_button(ui, "Change vault…").clicked() {
                                                        change_vault = true;
                                                    }
                                                    if widgets::secondary_button(ui, "Open folder").clicked() {
                                                        reveal_vault = true;
                                                    }
                                                    if widgets::ghost_button(ui, "Open cache").clicked() {
                                                        reveal_cache = true;
                                                    }
                                                });
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Portable bundles");
                                                ui.label(
                                                    RichText::new(
                                                        "Export a subject, grade, or book into a portable folder, or import an existing Lore bundle into this vault.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(theme::SPACE_MD);
                                                ui.horizontal(|ui| {
                                                    if widgets::secondary_button(ui, "Export bundle…").clicked() {
                                                        export_bundle = true;
                                                    }
                                                    if widgets::secondary_button(ui, "Import bundle…").clicked() {
                                                        import_bundle = true;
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
                                                    widgets::section_label(ui, "Recent vaults");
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
                                                                    if widgets::ghost_button(ui, "Open")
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
                                                widgets::section_label(ui, "PDF extraction");
                                                ui.label(
                                                    RichText::new(
                                                        "Applies to the next material you add. Existing materials keep their current output.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(16.0);

                                                let extractor_label = |value: &str| match value {
                                                    "docling" => "Docling (layout)",
                                                    "pymupdf" => "PyMuPDF + Tesseract",
                                                    _ => "Auto",
                                                };
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Extractor")
                                                            .size(theme::FONT_BODY),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            egui::ComboBox::from_id_salt(
                                                                "vault-extractor",
                                                            )
                                                            .selected_text(extractor_label(
                                                                &self.vault_config.extractor,
                                                            ))
                                                            .show_ui(ui, |ui| {
                                                                for value in
                                                                    ["auto", "docling", "pymupdf"]
                                                                {
                                                                    if ui
                                                                        .selectable_value(
                                                                            &mut self
                                                                                .vault_config
                                                                                .extractor,
                                                                            value.to_string(),
                                                                            extractor_label(value),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        dirty = true;
                                                                    }
                                                                }
                                                            });
                                                        },
                                                    );
                                                });
                                                ui.label(
                                                    RichText::new(
                                                        "Auto uses Docling when it is installed. Docling keeps table rows; \
                                                         PyMuPDF + Tesseract is faster and better for dictionaries.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );

                                                ui.add_space(14.0);
                                                let ocr_label = |value: &str| match value {
                                                    "rapidocr" => "RapidOCR (ONNX)",
                                                    "rapidocr-torch" => "RapidOCR (CUDA Torch)",
                                                    "tesseract" => "Tesseract",
                                                    _ => "Auto (Docling default)",
                                                };
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Docling OCR")
                                                            .size(theme::FONT_BODY),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            egui::ComboBox::from_id_salt(
                                                                "vault-docling-ocr",
                                                            )
                                                            .selected_text(ocr_label(
                                                                &self.vault_config.docling_ocr,
                                                            ))
                                                            .show_ui(ui, |ui| {
                                                                for value in
                                                                    lore_core::config::DOCLING_OCR_ENGINES
                                                                {
                                                                    if ui
                                                                        .selectable_value(
                                                                            &mut self
                                                                                .vault_config
                                                                                .docling_ocr,
                                                                            value.to_string(),
                                                                            ocr_label(value),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        dirty = true;
                                                                    }
                                                                }
                                                            });
                                                        },
                                                    );
                                                });
                                                ui.label(
                                                    RichText::new(
                                                        "Auto keeps Docling's current choice. CUDA Torch uses the RTX 4090 \
                                                         when the extraction device resolves to CUDA; validate OCR quality \
                                                         on your own English/German material before making it the default.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );

                                                ui.add_space(14.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Page image DPI")
                                                            .size(theme::FONT_BODY),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}",
                                                                    self.vault_config.dpi
                                                                ))
                                                                .size(theme::FONT_SMALL)
                                                                .color(theme::TEXT_MUTED),
                                                            );
                                                        },
                                                    );
                                                });
                                                if ui
                                                    .add(
                                                        egui::Slider::new(
                                                            &mut self.vault_config.dpi,
                                                            100..=220,
                                                        )
                                                        .show_value(false),
                                                    )
                                                    .changed()
                                                {
                                                    dirty = true;
                                                }
                                                ui.label(
                                                    RichText::new(
                                                        "Higher is sharper for the page inspector, larger on disk.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );

                                                ui.add_space(14.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.vault_config.page_images,
                                                        RichText::new("Render page images")
                                                            .size(theme::FONT_BODY),
                                                    )
                                                    .changed()
                                                {
                                                    dirty = true;
                                                }
                                                ui.label(
                                                    RichText::new(
                                                        "Needed for thumbnails and the page inspector.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );

                                                ui.add_space(10.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.vault_config.figures,
                                                        RichText::new("Crop embedded figures")
                                                            .size(theme::FONT_BODY),
                                                    )
                                                    .changed()
                                                {
                                                    dirty = true;
                                                }
                                                ui.label(
                                                    RichText::new(
                                                        "Raster images only. Vector diagrams are skipped for now.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );

                                                ui.add_space(14.0);
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Default language: {}",
                                                        self.vault_config.language
                                                    ))
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                            });
                                        }

                                        SettingsSection::Models => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Local models");
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} · {} · {} MiB budget",
                                                        self.machine.gpu,
                                                        self.machine.llama_cpp_build,
                                                        self.machine.memory_mb()
                                                    ))
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT),
                                                );
                                                ui.label(
                                                    RichText::new(
                                                        "The catalog is chosen for the fixed machine profile in machine.toml. The embedding and reranker models stay loaded for the session; the helper and OCR models run on demand.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(10.0);

                                                let models_dir = self.models_dir.clone();
                                                let memory = self.machine.memory_mb();
                                                for role in lore_core::models::ModelRole::ALL {
                                                    let selected =
                                                        lore_core::models::selected(
                                                            &self.vault_config,
                                                            role,
                                                        );
                                                    let spec = lore_core::models::by_id(selected);
                                                    let installed = spec
                                                        .map(|spec| {
                                                            spec.installed(&models_dir)
                                                        })
                                                        .unwrap_or(false);
                                                    let recommendation =
                                                        lore_core::models::recommended(
                                                            role, memory,
                                                        );
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(role.label())
                                                                .size(theme::FONT_SMALL)
                                                                .color(theme::TEXT_SOFT),
                                                        );
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                let (mark, color) = if installed {
                                                                    ("installed", theme::GREEN)
                                                                } else {
                                                                    (
                                                                        "not downloaded",
                                                                        theme::TEXT_MUTED,
                                                                    )
                                                                };
                                                                ui.label(
                                                                    RichText::new(mark)
                                                                        .size(theme::FONT_MICRO)
                                                                        .color(color),
                                                                );
                                                                let disk: u64 =
                                                                    lore_core::models::catalog()
                                                                        .iter()
                                                                        .filter(|spec| spec.role == role)
                                                                        .map(|spec| {
                                                                            spec.disk_bytes(&models_dir)
                                                                        })
                                                                        .sum();
                                                                if disk > 0 {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            lore_core::models::human_bytes(
                                                                                disk,
                                                                            ),
                                                                        )
                                                                        .size(theme::FONT_MICRO)
                                                                        .color(theme::TEXT_SOFT),
                                                                    );
                                                                }
                                                                ui.label(
                                                                    RichText::new(
                                                                        spec.map(|spec| {
                                                                            spec.label.as_str()
                                                                        })
                                                                        .unwrap_or(selected),
                                                                    )
                                                                    .size(theme::FONT_SMALL)
                                                                    .color(theme::TEXT),
                                                                );
                                                                if recommendation.id != selected {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "recommended: {}",
                                                                            recommendation.label
                                                                        ))
                                                                        .size(theme::FONT_MICRO)
                                                                        .color(theme::TEXT_SOFT),
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    });
                                                }

                                                let recommended =
                                                    lore_core::models::recommended_set(memory);
                                                let missing: Vec<_> = recommended
                                                    .iter()
                                                    .filter(|spec| {
                                                        !spec.installed(&models_dir)
                                                    })
                                                    .collect();
                                                let missing_bytes: u64 = missing
                                                    .iter()
                                                    .map(|spec| {
                                                        spec.total_size_mb()
                                                            .saturating_mul(1_000_000)
                                                    })
                                                    .sum();

                                                ui.add_space(12.0);
                                                ui.horizontal(|ui| {
                                                    let label = if missing.is_empty() {
                                                        "Use recommended for this machine"
                                                            .to_string()
                                                    } else {
                                                        format!(
                                                            "Set up for this machine · {} to download",
                                                            lore_core::models::human_bytes(
                                                                missing_bytes
                                                            )
                                                        )
                                                    };
                                                    if widgets::primary_button(ui, label).clicked() {
                                                        setup_models = true;
                                                    }
                                                    if widgets::secondary_button(
                                                        ui,
                                                        "Open model manager",
                                                    )
                                                    .clicked()
                                                    {
                                                        open_models = true;
                                                    }
                                                });
                                            });
                                        }

                                        SettingsSection::Index => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Search index");
                                                kv(ui, "Materials", &stats.total.to_string());
                                                kv(ui, "Passages", &stats.chunks.to_string());
                                                kv(ui, "Figures", &stats.figures.to_string());
                                                kv(
                                                    ui,
                                                    "Search vectors",
                                                    &stats.embeddings.to_string(),
                                                );
                                                kv(
                                                    ui,
                                                    "Keyword index",
                                                    if self.store.fts_enabled() {
                                                        "available"
                                                    } else {
                                                        "unavailable"
                                                    },
                                                );
                                                kv(ui, "Ranking", "Keyword and title weighted");
                                                ui.add_space(14.0);
                                                let vault_busy = self.vault_write_busy();
                                                ui.add_enabled_ui(!vault_busy, |ui| {
                                                    ui.horizontal(|ui| {
                                                        if widgets::primary_button(
                                                            ui,
                                                            "Rebuild keyword index",
                                                        )
                                                        .clicked()
                                                        {
                                                            rebuild = true;
                                                        }
                                                        if widgets::secondary_button(
                                                            ui,
                                                            "Rescan vault",
                                                        )
                                                        .clicked()
                                                        {
                                                            rescan = true;
                                                        }
                                                        ui.label(
                                                            RichText::new(
                                                                "Derived from the extracted passages",
                                                            )
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_SOFT),
                                                        );
                                                    });
                                                });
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
                                                widgets::section_label(ui, "Curriculum");
                                                ui.label(
                                                    RichText::new(
                                                        "Import the Saxon curriculum for a subject and grade once. Tag suggestions match headings against it; you approve each tag.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(8.0);
                                                let files = lore_core::list_curricula(&self.vault)
                                                    .unwrap_or_default();
                                                if files.is_empty() {
                                                    ui.label(
                                                        RichText::new("No curricula stored yet")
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
                                                                "{} · {} · grade {}",
                                                                curriculum.id,
                                                                curriculum.subject,
                                                                curriculum.grade
                                                            ))
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT),
                                                        );
                                                    }
                                                }
                                                ui.add_space(8.0);
                                                if widgets::secondary_button(
                                                    ui,
                                                    "Import curriculum…",
                                                )
                                                .clicked()
                                                {
                                                    import_curriculum = true;
                                                }
                                            });
                                        }

                                        SettingsSection::Interface => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Interface scale");
                                                ui.label(
                                                    RichText::new(
                                                        "Scales the whole app, including tables and custom painting. Useful on high-DPI displays.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(14.0);

                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Scale")
                                                            .size(theme::FONT_BODY),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{:.0}%",
                                                                    self.ui_scale * 100.0
                                                                ))
                                                                .size(theme::FONT_SMALL)
                                                                .color(theme::TEXT_MUTED),
                                                            );
                                                        },
                                                    );
                                                });

                                                let changed = ui
                                                    .add(
                                                        egui::Slider::new(
                                                            &mut self.ui_scale,
                                                            1.0..=1.5,
                                                        )
                                                        .step_by(0.05)
                                                        .show_value(false),
                                                    )
                                                    .changed();
                                                if changed {
                                                    theme::apply_scale(ctx, self.ui_scale);
                                                }

                                                ui.add_space(14.0);
                                                kv(ui, "Typeface", "Inter (bundled)");
                                                kv(ui, "Code", "Bundled monospace");
                                                kv(ui, "Palette", "Lore dark");
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Keyboard");
                                                for (keys, action) in [
                                                    (format!("{}K", crate::app::mod_key()), "Search"),
                                                    (format!("{}O", crate::app::mod_key()), "Add a material"),
                                                    (format!("{}1", crate::app::mod_key()), "Library"),
                                                    (format!("{}2", crate::app::mod_key()), "Jobs"),
                                                    (format!("{}3", crate::app::mod_key()), "Settings"),
                                                    (format!("{}4", crate::app::mod_key()), "Models"),
                                                    (format!("{}5", crate::app::mod_key()), "Catalog"),
                                                    (format!("{}6", crate::app::mod_key()), "Review"),
                                                    ("↑ / ↓".to_string(), "Previous or next material"),
                                                    ("Esc".to_string(), "Close panel or dialog"),
                                                ] {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(keys)
                                                                .monospace()
                                                                .size(theme::FONT_CAPTION)
                                                                .color(theme::TEXT),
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
                                                widgets::section_label(ui, "About Lore");
                                                kv(ui, "Version", env!("CARGO_PKG_VERSION"));
                                                kv(ui, "Extraction", "Docling / PyMuPDF via Python sidecar");
                                                kv(ui, "Store", "SQLite · rebuildable cache");
                                                kv(ui, "Search", "Keyword + semantic · reranked");
                                                kv(ui, "GPU", &self.machine.gpu);
                                                kv(ui, "Backend", &self.machine.llama_cpp_build);
                                                ui.add_space(12.0);
                                                ui.label(
                                                    RichText::new(
                                                        "All processing runs locally. The embedding and reranker stay loaded for the session; helper and OCR models run on demand.",
                                                    )
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                            });

                                            ui.add_space(10.0);
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Sidecar");
                                                kv(
                                                    ui,
                                                    "Folder",
                                                    &self.sidecar.dir().display().to_string(),
                                                );
                                                kv(
                                                    ui,
                                                    "Python",
                                                    &self.sidecar.python().display().to_string(),
                                                );
                                                let (fg, bg) = if self.sidecar.available() {
                                                    (
                                                        theme::GREEN,
                                                        Color32::from_rgba_unmultiplied(
                                                            0x22, 0xc5, 0x5e, 0x20,
                                                        ),
                                                    )
                                                } else {
                                                    (
                                                        theme::RED,
                                                        Color32::from_rgba_unmultiplied(
                                                            0xef, 0x44, 0x44, 0x26,
                                                        ),
                                                    )
                                                };
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Status")
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_SOFT),
                                                    );
                                                    widgets::pill(
                                                        ui,
                                                        if self.sidecar.available() {
                                                            "available"
                                                        } else {
                                                            "missing"
                                                        },
                                                        fg,
                                                        bg,
                                                    );
                                                });
                                                if let Some(probe) = &self.sidecar_probe {
                                                    ui.label(
                                                        RichText::new(probe)
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                }
                                                ui.add_space(8.0);
                                                if widgets::secondary_button(ui, "Check again").clicked() {
                                                    reprobe = true;
                                                }
                                            });
                                        }
                                    }

                                    ui.add_space(theme::SPACE_XL);
                                });
                });
            });

        if open_models {
            self.screen = crate::app::Screen::Models;
        }

        if setup_models {
            self.setup_recommended();
        }

        if dirty {
            match self.vault_config.save(&self.vault.config_path()) {
                Ok(()) => self.set_toast("Settings saved", false),
                Err(error) => self.set_toast(error.to_string(), true),
            }
        }

        if reprobe {
            self.sidecar = lore_extract::Sidecar::discover();
            self.sidecar_probe = crate::app::probe_summary(&self.sidecar);
        }

        if rebuild {
            self.rebuild_index();
        }
        if rescan {
            self.rescan_vault();
        }

        if import_curriculum
            && let Some(path) = rfd::FileDialog::new()
                .set_title("Choose a curriculum YAML or JSON")
                .add_filter("Curriculum", &["yaml", "yml", "json"])
                .pick_file()
        {
            match lore_core::load_curriculum(&path) {
                Ok(curriculum) => {
                    let target = lore_core::curriculum_dir(&self.vault)
                        .join(format!("{}.yaml", curriculum.id));
                    match lore_core::save_curriculum(&target, &curriculum) {
                        Ok(()) => {
                            self.reload();
                            self.set_toast(
                                format!(
                                    "Imported {} · {} · grade {}",
                                    curriculum.id, curriculum.subject, curriculum.grade
                                ),
                                false,
                            );
                        }
                        Err(error) => self.set_toast(error.to_string(), true),
                    }
                }
                Err(error) => self.set_toast(error.to_string(), true),
            }
        }

        if let Some(root) = switch_vault_to {
            self.switch_vault(root);
        } else if change_vault
            && let Some(root) = rfd::FileDialog::new()
                .set_title("Choose a vault folder")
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
        if reveal_vault {
            crate::app::reveal(self.vault.root());
        }
        if reveal_cache {
            crate::app::reveal(&self.vault.cache_dir());
        }
    }
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_SOFT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(value)
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT),
            );
        });
    });
}
