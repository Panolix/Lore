use egui::{Align, Layout, RichText, ScrollArea};
use lore_core::models::{self, ModelRole, ModelSpec};

use crate::app::LoreApp;
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn models_view(&mut self, ctx: &egui::Context) {
        let mut open_folder = false;
        let mut setup_recommended = false;

        let memory = self.machine.memory_mb();
        let recommended = models::recommended_set(memory);
        let recommended_ids: Vec<&str> = recommended.iter().map(|spec| spec.id.as_str()).collect();
        let disk_bytes: u64 = models::catalog()
            .iter()
            .map(|spec| spec.disk_bytes(&self.models_dir))
            .sum();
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
            "Use recommended".to_string()
        } else {
            format!(
                "Set up · {} to download",
                models::human_bytes(missing_bytes)
            )
        };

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
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Models").size(theme::FONT_DISPLAY).strong());
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(
                                "Local GGUF models. Nothing runs in the background; Lore starts a model only when a stage needs it.",
                            )
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::secondary_button(ui, "Open folder").clicked() {
                            open_folder = true;
                        }
                        if widgets::primary_button(ui, setup_label).clicked() {
                            setup_recommended = true;
                        }
                    });
                });

                ui.add_space(14.0);

                widgets::card(ui, |ui| {
                    ui.set_width(ui.available_width().min(1100.0));
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("This machine")
                                    .size(theme::FONT_H2)
                                    .strong(),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    self.machine.os, self.machine.llama_cpp_build
                                ))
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
                                RichText::new("accelerator memory")
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::TEXT_SOFT),
                            );
                        });
                    });

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Recommended for this machine profile")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for spec in &recommended {
                            widgets::badge(
                                ui,
                                &spec.label,
                                theme::ACCENT,
                                theme::ACCENT_SOFT,
                            );
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "{} on disk · {}",
                            models::human_bytes(disk_bytes),
                            self.models_dir.display()
                        ))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                });

                ui.add_space(12.0);

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for role in ModelRole::ALL {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(role.label())
                                        .size(theme::FONT_H2)
                                        .strong(),
                                );
                                let selected_id = models::selected(&self.vault_config, role);
                                if let Some(spec) = models::by_id(selected_id) {
                                    ui.label(
                                        RichText::new(format!("· {}", spec.label))
                                            .size(theme::FONT_SMALL)
                                            .color(theme::TEXT_MUTED),
                                    );
                                }
                            });
                            ui.label(
                                RichText::new(role.description())
                                    .size(theme::FONT_SMALL)
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.add_space(6.0);

                            for spec in models::catalog()
                                .iter()
                                .filter(|spec| spec.role == role)
                            {
                                let is_recommended =
                                    recommended_ids.contains(&spec.id.as_str());
                                self.model_card(ui, spec, is_recommended);
                            }

                            ui.add_space(14.0);
                        }
                    });
                });
            });

        if open_folder {
            crate::app::reveal(&self.models_dir);
        }

        if setup_recommended {
            self.setup_recommended();
        }
    }

    fn model_card(&mut self, ui: &mut egui::Ui, spec: &'static ModelSpec, recommended: bool) {
        let installed = spec.installed(&self.models_dir);
        let partial = spec.partial_bytes(&self.models_dir);
        let selected = models::selected(&self.vault_config, spec.role) == spec.id;
        let download = self.downloads.get(&spec.id).cloned();

        let mut use_clicked = false;
        let mut download_clicked = false;
        let mut delete_clicked = false;

        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width().min(1100.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new(&spec.label).size(theme::FONT_H2).strong());
                if recommended {
                    widgets::badge(ui, "recommended", theme::ACCENT, theme::ACCENT_SOFT);
                }
                if installed {
                    widgets::badge(
                        ui,
                        "installed",
                        theme::GREEN,
                        theme::tint(theme::GREEN, 0x20),
                    );
                }
                if selected {
                    widgets::badge(ui, "in use", theme::TEXT, theme::PANEL_ELEVATED);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if installed && widgets::danger_button(ui, "Delete").clicked() {
                        delete_clicked = true;
                    }
                    let size = if installed {
                        format!(
                            "{} on disk",
                            models::human_bytes(spec.disk_bytes(&self.models_dir))
                        )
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
                    "runs on CPU".to_string()
                } else {
                    format!(
                        "typically uses ≥ {:.0} GB VRAM",
                        spec.min_memory_mb() as f64 / 1024.0
                    )
                };
                ui.label(
                    RichText::new(need)
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
                if let Some(mmproj) = &spec.mmproj {
                    ui.label(
                        RichText::new(format!("includes vision projector · {} MB", mmproj.size_mb))
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                }
            });

            ui.add_space(6.0);

            if installed {
                if selected {
                    ui.label(
                        RichText::new("Selected for this vault")
                            .size(theme::FONT_SMALL)
                            .color(theme::GREEN),
                    );
                } else if ui.button("Use").clicked() {
                    use_clicked = true;
                }
            } else if let Some(download) = &download {
                widgets::progress_bar(ui, download.fraction(), theme::ACCENT);
                ui.add_space(3.0);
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
                    if ui.button("Cancel").clicked() {
                        download.cancel();
                    }
                });
            } else if partial > 0 {
                ui.horizontal(|ui| {
                    if ui
                        .button(format!(
                            "Resume · {:.0} / {} MB",
                            partial as f64 / 1e6,
                            spec.total_size_mb()
                        ))
                        .clicked()
                    {
                        download_clicked = true;
                    }
                    ui.label(
                        RichText::new("partial file kept")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                });
            } else if ui
                .button(format!("Download · {} MB", spec.total_size_mb()))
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
