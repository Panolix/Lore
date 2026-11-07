use egui::{Align, Color32, Layout, RichText, ScrollArea};

use crate::app::{JobState, LoreApp};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn jobs_view(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Jobs").size(22.0).strong());
                    let running = self
                        .jobs
                        .iter()
                        .filter(|job| job.state == JobState::Running)
                        .count();
                    if running > 0 {
                        ui.label(
                            RichText::new(format!("{running} running"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::ACCENT),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.jobs.is_empty() && ui.button("Clear finished").clicked() {
                            self.jobs.retain(|job| job.state == JobState::Running);
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Extraction, chunking, indexing, captioning and summaries run here, one job at a time.",
                    )
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );

                ui.add_space(16.0);

                if self.jobs.is_empty() {
                    widgets::empty_state(
                        ui,
                        "No jobs yet",
                        "Add a book with ⌘O or drag a PDF into the window.",
                    );
                    return;
                }

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for job in &self.jobs {
                            widgets::card(ui, |ui| {
                                ui.set_width(ui.available_width());

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&job.title)
                                            .size(13.5)
                                            .color(theme::TEXT),
                                    );
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            let (label, fg, bg) = match job.state {
                                                JobState::Running => {
                                                    ("RUNNING", theme::ACCENT, theme::ACCENT_SOFT)
                                                }
                                                JobState::Done => (
                                                    "DONE",
                                                    theme::GREEN,
                                                    Color32::from_rgba_unmultiplied(
                                                        0x22, 0xc5, 0x5e, 0x1f,
                                                    ),
                                                ),
                                                JobState::Failed => (
                                                    "FAILED",
                                                    theme::RED,
                                                    Color32::from_rgba_unmultiplied(
                                                        0xef, 0x44, 0x44, 0x24,
                                                    ),
                                                ),
                                            };
                                            widgets::pill(ui, label, fg, bg);
                                        },
                                    );
                                });

                                ui.add_space(8.0);
                                let color = match job.state {
                                    JobState::Running => theme::ACCENT,
                                    JobState::Done => theme::GREEN,
                                    JobState::Failed => theme::RED,
                                };
                                widgets::progress_bar(ui, job.progress, color);
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&job.message)
                                            .size(theme::FONT_CAPTION)
                                            .color(theme::TEXT_MUTED),
                                    );
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if job.total > 0 {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{}/{} pages",
                                                        job.page, job.total
                                                    ))
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_SOFT),
                                                );
                                            }
                                        },
                                    );
                                });
                            });
                            ui.add_space(8.0);
                        }
                    });
            });
    }
}
