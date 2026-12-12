use egui::{Align, Layout, RichText, ScrollArea};

use crate::app::{JobState, LoreApp};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn jobs_view(&mut self, ctx: &egui::Context) {
        let mut cancel_run = None;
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
                    let running = self
                        .jobs
                        .iter()
                        .filter(|job| job.state == JobState::Running)
                        .count();
                    let subtitle = if running > 0 {
                        format!("{running} running · one job at a time")
                    } else {
                        "Extraction, indexing, captioning and summaries run one job at a time."
                            .to_string()
                    };

                    widgets::page_header(ui, "Jobs", Some(&subtitle), |ui| {
                        if !self.jobs.is_empty()
                            && widgets::ghost_button(ui, "Clear finished").clicked()
                        {
                            self.jobs.retain(|job| job.state == JobState::Running);
                        }
                    });

                    ui.add_space(theme::SPACE_LG);

                    if self.jobs.is_empty() {
                        let body = format!(
                            "Add a material with {}O or drag a supported document/image into the window.",
                            crate::app::mod_key()
                        );
                        widgets::empty_state(ui, "No jobs yet", &body);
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
                                                .size(theme::FONT_H2)
                                                .color(theme::TEXT),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let (label, fg, bg) = match job.state {
                                                    JobState::Running => (
                                                        "RUNNING",
                                                        theme::ACCENT,
                                                        theme::ACCENT_SOFT,
                                                    ),
                                                    JobState::Done => (
                                                        "DONE",
                                                        theme::GREEN,
                                                        theme::tint(theme::GREEN, 0x20),
                                                    ),
                                                    JobState::Failed => (
                                                        "FAILED",
                                                        theme::RED,
                                                        theme::tint(theme::RED, 0x24),
                                                    ),
                                                    JobState::Canceled => (
                                                        "CANCELED",
                                                        theme::TEXT_MUTED,
                                                        theme::tint(theme::TEXT_MUTED, 0x1f),
                                                    ),
                                                };
                                                widgets::pill(ui, label, fg, bg);
                                                if job.state == JobState::Running
                                                    && self.cancel_jobs.contains_key(&job.run)
                                                    && widgets::ghost_button(ui, "Cancel").clicked()
                                                {
                                                    cancel_run = Some(job.run);
                                                }
                                            },
                                        );
                                    });

                                    ui.add_space(theme::SPACE_SM);
                                    let color = match job.state {
                                        JobState::Running => theme::ACCENT,
                                        JobState::Done => theme::GREEN,
                                        JobState::Failed => theme::RED,
                                        JobState::Canceled => theme::TEXT_MUTED,
                                    };
                                    widgets::progress_bar(ui, job.progress, color);
                                    ui.add_space(theme::SPACE_SM);

                                    if job.total > 0 {
                                        ui.horizontal(|ui| {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{}/{} pages",
                                                            job.page, job.total
                                                        ))
                                                        .size(theme::FONT_CAPTION)
                                                        .color(theme::TEXT_SOFT),
                                                    );
                                                },
                                            );
                                        });
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_ansi(&job.message))
                                                .size(theme::FONT_CAPTION)
                                                .color(theme::TEXT_MUTED),
                                        )
                                        .wrap(),
                                    );
                                });
                                ui.add_space(theme::SPACE_MD);
                            }
                        });
                });
            });

        if let Some(run) = cancel_run
            && let Some(flag) = self.cancel_jobs.get(&run)
            && !flag.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            self.set_toast("Canceling…", false);
        }
    }
}

fn clean_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}
