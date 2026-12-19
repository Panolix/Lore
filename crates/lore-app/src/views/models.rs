use egui::{Align, Layout, RichText, ScrollArea};
use lore_core::models::{self, ModelRole, ModelSpec};

use crate::app::{LoreApp, Screen, SettingsSection};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn models_view(&mut self, ctx: &egui::Context) {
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
                widgets::content(ui, |ui| self.models_body(ui, false));
            });
    }

    pub(crate) fn models_body(&mut self, ui: &mut egui::Ui, embedded: bool) {
        let lang = self.ui_language;
        let machine_os = if self.machine.os.eq_ignore_ascii_case("macos") {
            "macOS".to_string()
        } else {
            self.machine.os.clone()
        };
        let mut open_folder = false;
        let mut setup_recommended = false;

        let memory = self.machine.memory_mb();
        let recommended = models::recommended_set(memory);
        let recommended_ids: Vec<&str> = recommended.iter().map(|spec| spec.id.as_str()).collect();
        let disk_bytes = models::directory_bytes(&self.models_dir);
        let orphans = models::orphan_files(&self.models_dir);
        let orphan_bytes: u64 = orphans.iter().map(|(_, bytes)| *bytes).sum();
        let missing: Vec<&ModelSpec> = recommended
            .iter()
            .copied()
            .filter(|spec| !spec.installed(&self.models_dir))
            .collect();
        let missing_bytes: u64 = missing
            .iter()
            .map(|spec| spec.total_size_mb().saturating_mul(1_000_000))
            .sum();
        let setup_label = if missing.is_empty() {
            t(lang, "Empfohlene nutzen", "Use recommended").to_string()
        } else {
            match lang {
                i18n::UiLanguage::De => {
                    format!("Einrichten · {} laden", models::human_bytes(missing_bytes))
                }
                i18n::UiLanguage::En => {
                    format!(
                        "Set up · {} to download",
                        models::human_bytes(missing_bytes)
                    )
                }
            }
        };

        if !embedded {
            ui.horizontal(|ui| {
                if widgets::ghost_button(ui, t(lang, "← Einstellungen", "← Settings")).clicked()
                {
                    self.settings_section = SettingsSection::Models;
                    self.navigate(Screen::Settings);
                }
            });
            ui.add_space(theme::SPACE_SM);
        }

        if embedded {
            ui.horizontal(|ui| {
                let description = if ui.available_width() >= 1020.0 {
                    t(
                        lang,
                        "Lokale GGUF-Modelle. Bei Bedarf geladen; Suchmodelle bleiben für schnelle Anfragen warm im Speicher.",
                        "Local GGUF models. Loaded on demand; interactive search keeps its models warm between queries.",
                    )
                } else {
                    t(
                        lang,
                        "Lokale GGUF-Modelle, bei Bedarf geladen.",
                        "Local GGUF models, loaded on demand.",
                    )
                };
                ui.label(
                    RichText::new(description)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::accent_soft_button(ui, &setup_label).clicked() {
                        setup_recommended = true;
                    }
                    if widgets::ghost_button(ui, t(lang, "Ordner öffnen", "Open folder")).clicked()
                    {
                        open_folder = true;
                    }
                });
            });
        } else {
            widgets::page_header(
                ui,
                t(lang, "Modelle", "Models"),
                Some(t(
                    lang,
                    "Lokale GGUF-Modelle. Bei Bedarf geladen; Suchmodelle bleiben für schnelle Anfragen warm im Speicher.",
                    "Local GGUF models. Loaded on demand; interactive search keeps its models warm between queries.",
                )),
                |ui| {
                    if widgets::accent_soft_button(ui, &setup_label).clicked() {
                        setup_recommended = true;
                    }
                    if widgets::ghost_button(ui, t(lang, "Ordner öffnen", "Open folder")).clicked()
                    {
                        open_folder = true;
                    }
                },
            );
        }

        ui.add_space(theme::SPACE_LG);

        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        theme::semibold_text(
                            t(lang, "Dieser Rechner", "This machine"),
                            theme::FONT_H2,
                        )
                        .color(theme::TEXT),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("{} · {}", machine_os, self.machine.llama_cpp_build))
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(&self.machine.gpu)
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{memory} MiB"))
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(t(lang, "Grafikspeicher", "accelerator memory"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                });
            });

            ui.add_space(8.0);
            ui.label(
                RichText::new(t(
                    lang,
                    "Empfohlen für dieses Hardwareprofil",
                    "Recommended for this machine profile",
                ))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for spec in &recommended {
                    widgets::badge(ui, &spec.label, theme::ACCENT, theme::ACCENT_SOFT);
                }
            });

            ui.add_space(8.0);
            ui.label(
                RichText::new(match lang {
                    i18n::UiLanguage::De => format!(
                        "{} belegt · {}",
                        models::human_bytes(disk_bytes),
                        self.models_dir.display()
                    ),
                    i18n::UiLanguage::En => format!(
                        "{} on disk · {}",
                        models::human_bytes(disk_bytes),
                        self.models_dir.display()
                    ),
                })
                .size(theme::FONT_MICRO)
                .color(theme::TEXT_SOFT),
            );
            if !orphans.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => format!(
                                "{} in {} ungenutzten Datei(en) außerhalb der Lore-Auswahl",
                                models::human_bytes(orphan_bytes),
                                orphans.len()
                            ),
                            i18n::UiLanguage::En => format!(
                                "{} in {} unused file(s) not used by Lore",
                                models::human_bytes(orphan_bytes),
                                orphans.len()
                            ),
                        })
                        .size(theme::FONT_MICRO)
                        .color(theme::AMBER),
                    );
                    if widgets::ghost_button(
                        ui,
                        t(lang, "Prüfen & bereinigen…", "Review and clean…"),
                    )
                    .clicked()
                    {
                        self.confirm_orphan_cleanup = true;
                    }
                });
            }
        });

        if embedded {
            self.models_lower(ui, lang, &recommended_ids);
        } else {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.models_lower(ui, lang, &recommended_ids);
                });
        }

        if open_folder {
            crate::app::reveal(&self.models_dir);
        }

        if setup_recommended {
            self.setup_recommended();
        }
    }

    fn models_lower(
        &mut self,
        ui: &mut egui::Ui,
        lang: i18n::UiLanguage,
        recommended_ids: &[&str],
    ) {
        if lore_core::runtime::supported() {
            self.runtime_section(ui);
        }

        ui.checkbox(
            &mut self.show_optional_models,
            t(
                lang,
                "Optionale und nicht validierte Modelle anzeigen",
                "Show optional and unvalidated models",
            ),
        )
        .on_hover_text(t(
            lang,
            "Große oder ungetestete Alternativen bleiben ausgeblendet. Empfohlene und installierte Modelle sind immer sichtbar.",
            "Large or unproven alternatives stay hidden until you ask for them. Recommended and installed models are always shown.",
        ));
        ui.add_space(4.0);

        for role in ModelRole::ALL {
            if role == ModelRole::Ocr && !self.show_optional_models {
                continue;
            }
            let selected_id = models::selected(&self.vault_config, role);
            let visible: Vec<&'static ModelSpec> = models::catalog()
                .iter()
                .filter(|spec| spec.role == role)
                .filter(|spec| {
                    self.show_optional_models
                        || spec.status == "recommended"
                        || spec.installed(&self.models_dir)
                        || selected_id == spec.id
                })
                .collect();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::model_role_label(lang, role))
                        .size(theme::FONT_H2)
                        .strong(),
                );
                if let Some(spec) = models::by_id(selected_id) {
                    ui.label(
                        RichText::new(format!("· {}", spec.label))
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                    );
                }
            });
            ui.label(
                RichText::new(i18n::model_role_desc(lang, role))
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(6.0);

            for spec in visible {
                let is_recommended = recommended_ids.contains(&spec.id.as_str());
                self.model_card(ui, spec, is_recommended);
            }

            ui.add_space(14.0);
        }
    }

    fn runtime_section(&mut self, ui: &mut egui::Ui) {
        let lang = self.ui_language;
        ui.add_space(12.0);

        let active_runtime = lore_core::runtime::resolve(&self.machine);
        let recommended_runtime = lore_core::runtime::recommended(&self.machine);
        ui.horizontal(|ui| {
            ui.label(
                theme::semibold_text(
                    t(lang, "llama.cpp-Runtime", "llama.cpp runtime"),
                    theme::FONT_H2,
                )
                .color(theme::TEXT),
            );
            match active_runtime {
                Some(spec) => {
                    widgets::badge(
                        ui,
                        &spec.label,
                        theme::GREEN,
                        theme::tint(theme::GREEN, 0x20),
                    );
                }
                None => {
                    widgets::badge(
                        ui,
                        t(lang, "nicht installiert", "not installed"),
                        theme::AMBER,
                        theme::tint(theme::AMBER, 0x20),
                    );
                }
            }
        });
        ui.label(
            RichText::new(t(
                lang,
                "Der Server hinter semantischer Suche, Reranking und den Hilfsmodellen. Einmal herunterladen; Updates kommen ohne neues Lore-Release.",
                "The server behind semantic search, reranking and helper models. Download once; updates ship without a new Lore release.",
            ))
            .size(theme::FONT_SMALL)
            .color(theme::TEXT_MUTED),
        );
        ui.add_space(6.0);

        for spec in lore_core::runtime::catalog() {
            let is_active = active_runtime.is_some_and(|active| active.id == spec.id);
            self.runtime_card(ui, spec, is_active, spec.id == recommended_runtime.id);
        }

        ui.add_space(14.0);
    }

    fn runtime_card(
        &mut self,
        ui: &mut egui::Ui,
        spec: &'static lore_core::runtime::RuntimeSpec,
        active: bool,
        recommended: bool,
    ) {
        let lang = self.ui_language;
        let installed = lore_core::runtime::is_installed(spec);
        let bundled = lore_core::runtime::is_bundled(spec);
        let partial = lore_core::runtime::partial_bytes(spec);
        let download = self.runtime_downloads.get(&spec.id).cloned();

        let mut use_clicked = false;
        let mut download_clicked = false;
        let mut delete_clicked = false;

        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::semibold_text(&spec.label, theme::FONT_H2).color(theme::TEXT));
                if recommended {
                    widgets::badge(
                        ui,
                        t(lang, "empfohlen", "recommended"),
                        theme::ACCENT,
                        theme::ACCENT_SOFT,
                    );
                }
                if installed {
                    widgets::badge(
                        ui,
                        t(lang, "installiert", "installed"),
                        theme::GREEN,
                        theme::tint(theme::GREEN, 0x20),
                    );
                }
                if active {
                    widgets::badge(
                        ui,
                        t(lang, "aktiv", "in use"),
                        theme::TEXT,
                        theme::PANEL_ELEVATED,
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let size = if installed {
                        match lang {
                            i18n::UiLanguage::De => {
                                format!(
                                    "{} belegt",
                                    models::human_bytes(lore_core::runtime::disk_bytes(spec))
                                )
                            }
                            i18n::UiLanguage::En => {
                                format!(
                                    "{} on disk",
                                    models::human_bytes(lore_core::runtime::disk_bytes(spec))
                                )
                            }
                        }
                    } else {
                        models::human_bytes(spec.total_bytes())
                    };
                    ui.label(
                        RichText::new(size)
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                });
            });

            if !spec.notes.is_empty() {
                ui.label(
                    RichText::new(&spec.notes)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
            }

            ui.add_space(6.0);

            if installed {
                ui.horizontal(|ui| {
                    if active {
                        ui.label(
                            RichText::new(t(
                                lang,
                                "Für diese Maschine ausgewählt",
                                "Selected for this machine",
                            ))
                            .size(theme::FONT_SMALL)
                            .color(theme::GREEN),
                        );
                    } else if widgets::secondary_button(ui, t(lang, "Verwenden", "Use")).clicked() {
                        use_clicked = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !bundled
                            && widgets::danger_button(ui, t(lang, "Löschen", "Delete")).clicked()
                        {
                            delete_clicked = true;
                        }
                    });
                });
            } else if let Some(download) = &download {
                widgets::progress_bar(ui, download.fraction(), theme::ACCENT);
                ui.add_space(theme::SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{:.1} / {:.1} MB",
                            download.received_mb(),
                            download.total_mb()
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                    );
                    if widgets::ghost_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        download.cancel();
                    }
                });
            } else if partial > 0 {
                ui.horizontal(|ui| {
                    if widgets::secondary_button(
                        ui,
                        format!(
                            "{} · {:.0} / {:.0} MB",
                            t(lang, "Fortsetzen", "Resume"),
                            partial as f64 / 1e6,
                            spec.total_bytes() as f64 / 1e6
                        ),
                    )
                    .clicked()
                    {
                        download_clicked = true;
                    }
                    ui.label(
                        RichText::new(t(lang, "Teildownload vorhanden", "partial download kept"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                });
            } else if widgets::secondary_button(
                ui,
                format!(
                    "{} · {}",
                    t(lang, "Herunterladen", "Download"),
                    models::human_bytes(spec.total_bytes())
                ),
            )
            .clicked()
            {
                download_clicked = true;
            }
        });

        if use_clicked {
            self.use_runtime(spec);
        }
        if download_clicked {
            self.start_runtime_download(spec);
        }
        if delete_clicked {
            self.confirm_runtime_delete = Some(spec.id.clone());
        }
    }

    fn model_card(&mut self, ui: &mut egui::Ui, spec: &'static ModelSpec, recommended: bool) {
        let lang = self.ui_language;
        let installed = spec.installed(&self.models_dir);
        let partial = spec.partial_bytes(&self.models_dir);
        let selected = models::selected(&self.vault_config, spec.role) == spec.id;
        let download = self.downloads.get(&spec.id).cloned();

        let mut use_clicked = false;
        let mut download_clicked = false;
        let mut delete_clicked = false;

        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::semibold_text(&spec.label, theme::FONT_H2).color(theme::TEXT));
                if recommended {
                    widgets::badge(
                        ui,
                        t(lang, "empfohlen", "recommended"),
                        theme::ACCENT,
                        theme::ACCENT_SOFT,
                    );
                }
                if installed {
                    widgets::badge(
                        ui,
                        t(lang, "installiert", "installed"),
                        theme::GREEN,
                        theme::tint(theme::GREEN, 0x20),
                    );
                }
                if selected {
                    widgets::badge(
                        ui,
                        t(lang, "aktiv", "in use"),
                        theme::TEXT,
                        theme::PANEL_ELEVATED,
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if installed
                        && widgets::danger_button(ui, t(lang, "Löschen", "Delete")).clicked()
                    {
                        delete_clicked = true;
                    }
                    let size = if installed {
                        match lang {
                            i18n::UiLanguage::De => format!(
                                "{} belegt",
                                models::human_bytes(spec.disk_bytes(&self.models_dir))
                            ),
                            i18n::UiLanguage::En => format!(
                                "{} on disk",
                                models::human_bytes(spec.disk_bytes(&self.models_dir))
                            ),
                        }
                    } else {
                        format!("{} MB", spec.total_size_mb())
                    };
                    ui.label(
                        RichText::new(size)
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                });
            });

            egui::CollapsingHeader::new(
                RichText::new(format!("{} · {}", spec.id, spec.license))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
            )
            .id_salt(format!("model-details-{}", spec.id))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(&spec.notes)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
                let need = if spec.min_memory_mb() == 0 {
                    t(lang, "läuft auf CPU", "runs on CPU").to_string()
                } else {
                    match lang {
                        i18n::UiLanguage::De => format!(
                            "benötigt typischerweise ≥ {:.0} GB VRAM",
                            spec.min_memory_mb() as f64 / 1024.0
                        ),
                        i18n::UiLanguage::En => format!(
                            "typically uses ≥ {:.0} GB VRAM",
                            spec.min_memory_mb() as f64 / 1024.0
                        ),
                    }
                };
                ui.label(
                    RichText::new(need)
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
                if let Some(mmproj) = &spec.mmproj {
                    ui.label(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => {
                                format!("enthält Vision-Projektor · {} MB", mmproj.size_mb)
                            }
                            i18n::UiLanguage::En => {
                                format!("includes vision projector · {} MB", mmproj.size_mb)
                            }
                        })
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                }
            });

            ui.add_space(6.0);

            if installed {
                if selected {
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Für diesen Tresor ausgewählt",
                            "Selected for this vault",
                        ))
                        .size(theme::FONT_SMALL)
                        .color(theme::GREEN),
                    );
                } else if widgets::secondary_button(ui, t(lang, "Verwenden", "Use")).clicked() {
                    use_clicked = true;
                }
            } else if let Some(download) = &download {
                widgets::progress_bar(ui, download.fraction(), theme::ACCENT);
                ui.add_space(theme::SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{:.1} / {:.1} MB",
                            download.received_mb(),
                            download.total_mb()
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                    );
                    if widgets::ghost_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        download.cancel();
                    }
                });
            } else if partial > 0 {
                ui.horizontal(|ui| {
                    if widgets::secondary_button(
                        ui,
                        format!(
                            "{} · {:.0} / {} MB",
                            t(lang, "Fortsetzen", "Resume"),
                            partial as f64 / 1e6,
                            spec.total_size_mb()
                        ),
                    )
                    .clicked()
                    {
                        download_clicked = true;
                    }
                    ui.label(
                        RichText::new(t(lang, "Teildownload vorhanden", "partial file kept"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                });
            } else if widgets::secondary_button(
                ui,
                format!(
                    "{} · {} MB",
                    t(lang, "Herunterladen", "Download"),
                    spec.total_size_mb()
                ),
            )
            .clicked()
            {
                download_clicked = true;
            }
        });

        if use_clicked {
            self.use_model(spec);
        }
        if download_clicked {
            self.start_model_download(spec);
        }
        if delete_clicked {
            self.confirm_model_delete = Some(spec.id.to_string());
        }
    }
}
