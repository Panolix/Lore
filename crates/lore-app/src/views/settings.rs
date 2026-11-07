use egui::{Align, Color32, Layout, RichText, ScrollArea, Sense, Vec2};

use crate::app::{LoreApp, SettingsSection};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn settings_view(&mut self, ctx: &egui::Context) {
        let mut dirty = false;
        let mut change_vault = false;
        let mut reveal_vault = false;
        let mut reveal_cache = false;
        let mut reprobe = false;
        let mut rebuild = false;
        let mut suggest = false;

        let stats = self.store.stats().unwrap_or_default();
        let section = self.settings_section;
        let height = (ctx.available_rect().height() - 120.0).max(320.0);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(26, 20)),
            )
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(214.0, height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.label(
                                RichText::new("Settings")
                                    .size(theme::FONT_DISPLAY)
                                    .strong(),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("Stored in lore.toml")
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::TEXT_SOFT),
                            );
                            ui.add_space(16.0);

                            for candidate in SettingsSection::ALL {
                                if nav_item(ui, candidate, self.settings_section == candidate) {
                                    self.settings_section = candidate;
                                }
                                ui.add_space(2.0);
                            }
                        },
                    );

                    ui.add_space(18.0);
                    ui.separator();
                    ui.add_space(20.0);

                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width().min(760.0), height),
                        Layout::top_down(Align::Min),
                        |ui| {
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
                                                ui.add_space(14.0);
                                                ui.horizontal(|ui| {
                                                    if ui.button("Change vault…").clicked() {
                                                        change_vault = true;
                                                    }
                                                    if ui.button("Open folder").clicked() {
                                                        reveal_vault = true;
                                                    }
                                                    if ui.button("Open cache").clicked() {
                                                        reveal_cache = true;
                                                    }
                                                });
                                            });
                                        }

                                        SettingsSection::Extraction => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "PDF extraction");
                                                ui.label(
                                                    RichText::new(
                                                        "Applies to the next book you add. Existing books keep their current output.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(16.0);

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
                                                    RichText::new(
                                                        "Model ids used by later stages. Nothing is downloaded automatically.",
                                                    )
                                                    .size(theme::FONT_SMALL)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                                ui.add_space(14.0);

                                                egui::Grid::new("model-grid")
                                                    .num_columns(2)
                                                    .spacing([14.0, 10.0])
                                                    .show(ui, |ui| {
                                                        model_row(
                                                            ui,
                                                            "Figures",
                                                            &mut self.vault_config.caption_model,
                                                        );
                                                        model_row(
                                                            ui,
                                                            "Summaries",
                                                            &mut self.vault_config
                                                                .summarizer_model,
                                                        );
                                                        model_row(
                                                            ui,
                                                            "Embeddings",
                                                            &mut self.vault_config.embedding_model,
                                                        );
                                                        model_row(
                                                            ui,
                                                            "Reranker",
                                                            &mut self.vault_config.reranker_model,
                                                        );
                                                    });

                                                ui.add_space(12.0);
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .button(format!(
                                                            "Use detected · {}",
                                                            self.hardware.suggest_caption_model()
                                                        ))
                                                        .clicked()
                                                    {
                                                        suggest = true;
                                                    }
                                                    ui.label(
                                                        RichText::new(self.hardware.backend())
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_SOFT),
                                                    );
                                                });
                                            });
                                        }

                                        SettingsSection::Index => {
                                            widgets::card(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                widgets::section_label(ui, "Search index");
                                                kv(ui, "Books", &stats.total.to_string());
                                                kv(ui, "Chunks", &stats.chunks.to_string());
                                                kv(ui, "Figures", &stats.figures.to_string());
                                                kv(
                                                    ui,
                                                    "Keyword index (FTS5)",
                                                    if self.store.fts_enabled() {
                                                        "available"
                                                    } else {
                                                        "unavailable"
                                                    },
                                                );
                                                kv(
                                                    ui,
                                                    "Ranking",
                                                    "BM25 · title and section weighted",
                                                );
                                                ui.add_space(14.0);
                                                ui.horizontal(|ui| {
                                                    if ui.button("Rebuild keyword index").clicked()
                                                    {
                                                        rebuild = true;
                                                    }
                                                    ui.label(
                                                        RichText::new("Derived from chunks.jsonl")
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_SOFT),
                                                    );
                                                });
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
                                                                    self.vault_config.ui_scale
                                                                        * 100.0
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
                                                            &mut self.vault_config.ui_scale,
                                                            1.0..=1.5,
                                                        )
                                                        .step_by(0.05)
                                                        .show_value(false),
                                                    )
                                                    .changed();
                                                if changed {
                                                    theme::apply_scale(
                                                        ctx,
                                                        self.vault_config.ui_scale,
                                                    );
                                                    dirty = true;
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
                                                    (format!("{}O", crate::app::mod_key()), "Add a book"),
                                                    (format!("{}1", crate::app::mod_key()), "Library"),
                                                    (format!("{}2", crate::app::mod_key()), "Jobs"),
                                                    (format!("{}3", crate::app::mod_key()), "Settings"),
                                                    ("↑ / ↓".to_string(), "Previous or next book"),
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
                                                kv(ui, "Extraction", "PyMuPDF via Python sidecar");
                                                kv(ui, "Store", "SQLite · rebuildable cache");
                                                kv(ui, "Search", "FTS5 keyword · BM25 ranking");
                                                kv(
                                                    ui,
                                                    "GPU",
                                                    &self.hardware.device_name(),
                                                );
                                                kv(ui, "Backend", self.hardware.backend());
                                                ui.add_space(12.0);
                                                ui.label(
                                                    RichText::new(
                                                        "Vector search and figure captioning arrive with a local model backend.",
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
                                                if ui.button("Check again").clicked() {
                                                    reprobe = true;
                                                }
                                            });
                                        }
                                    }

                                    ui.add_space(24.0);
                                });
                        },
                    );
                });
            });

        if suggest {
            self.vault_config.caption_model =
                self.hardware.suggested_caption_model_id().to_string();
            dirty = true;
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

        if change_vault {
            if let Some(root) = rfd::FileDialog::new()
                .set_title("Choose a vault folder")
                .pick_folder()
            {
                self.switch_vault(root);
            }
        }
        if reveal_vault {
            crate::app::reveal(self.vault.root());
        }
        if reveal_cache {
            crate::app::reveal(&self.vault.cache_dir());
        }
    }
}

fn nav_item(ui: &mut egui::Ui, section: SettingsSection, selected: bool) -> bool {
    let response =
        egui::Frame::new()
            .fill(if selected {
                theme::ACCENT_SOFT
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(section.label()).size(theme::FONT_BODY).color(
                    if selected {
                        theme::TEXT
                    } else {
                        theme::TEXT_MUTED
                    },
                ));
                ui.label(
                    RichText::new(section.hint())
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                );
            })
            .response;

    response.interact(Sense::click()).clicked()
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

fn model_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(
        RichText::new(label)
            .size(theme::FONT_SMALL)
            .color(theme::TEXT_MUTED),
    );
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width((ui.available_width() - 4.0).max(180.0))
            .margin(Vec2::new(9.0, 6.0)),
    );
    ui.end_row();
}
