use egui::{Align, Layout, RichText, ScrollArea};

use crate::app::{JobState, LoreApp, Screen};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn jobs_view(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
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
                        match lang {
                            i18n::UiLanguage::De => format!("{running} aktiv · nacheinander"),
                            i18n::UiLanguage::En => format!("{running} running · one job at a time"),
                        }
                    } else {
                        t(
                            lang,
                            "Extraktion, Indexierung, Bildtexte und Zusammenfassungen laufen nacheinander.",
                            "Extraction, indexing, captioning and summaries run one job at a time.",
                        )
                        .to_string()
                    };

                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, t(lang, "← Bibliothek", "← Library"))
                            .clicked()
                        {
                            self.navigate(Screen::Library);
                        }
                    });
                    ui.add_space(theme::SPACE_SM);

                    widgets::page_header(
                        ui,
                        t(lang, "Aufträge", "Jobs"),
                        Some(&subtitle),
                        |ui| {
                            if !self.jobs.is_empty()
                                && widgets::ghost_button(
                                    ui,
                                    t(lang, "Beendete leeren", "Clear finished"),
                                )
                                .clicked()
                            {
                                self.jobs.retain(|job| job.state == JobState::Running);
                            }
                        },
                    );

                    ui.add_space(theme::SPACE_LG);

                    if self.jobs.is_empty() {
                        let body = match lang {
                            i18n::UiLanguage::De => format!(
                                "Material über {}O hinzufügen oder unterstütztes Dokument bzw. Bild ins Fenster ziehen.",
                                crate::app::mod_key()
                            ),
                            i18n::UiLanguage::En => format!(
                                "Add a material with {}O or drag a supported document/image into the window.",
                                crate::app::mod_key()
                            ),
                        };
                        widgets::empty_state_icon(
                            ui,
                            widgets::Icon::Jobs,
                            t(lang, "Noch keine Aufträge", "No jobs yet"),
                            &body,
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
                                            theme::semibold_text(&job.title, theme::FONT_H2)
                                                .color(theme::TEXT),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let (label, fg, bg) = match job.state {
                                                    JobState::Running => (
                                                        t(lang, "LÄUFT", "RUNNING"),
                                                        theme::ACCENT,
                                                        theme::ACCENT_SOFT,
                                                    ),
                                                    JobState::Done => (
                                                        t(lang, "FERTIG", "DONE"),
                                                        theme::GREEN,
                                                        theme::tint(theme::GREEN, 0x20),
                                                    ),
                                                    JobState::Failed => (
                                                        t(lang, "FEHLER", "FAILED"),
                                                        theme::RED,
                                                        theme::tint(theme::RED, 0x24),
                                                    ),
                                                    JobState::Canceled => (
                                                        t(lang, "ABGEBROCHEN", "CANCELED"),
                                                        theme::TEXT_MUTED,
                                                        theme::tint(theme::TEXT_MUTED, 0x1f),
                                                    ),
                                                };
                                                widgets::status_pill(ui, label, fg, bg);
                                                if job.state == JobState::Running
                                                    && self.cancel_jobs.contains_key(&job.run)
                                                    && widgets::ghost_button(
                                                        ui,
                                                        t(lang, "Abbrechen", "Cancel"),
                                                    )
                                                    .clicked()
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

                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(clean_ansi(&job.message))
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::TEXT_MUTED),
                                            )
                                            .wrap(),
                                        );
                                        if job.total > 0 {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(match lang {
                                                            i18n::UiLanguage::De => format!(
                                                                "{:.0}% · {}/{} Seiten",
                                                                job.progress * 100.0,
                                                                job.page,
                                                                job.total
                                                            ),
                                                            i18n::UiLanguage::En => format!(
                                                                "{:.0}% · {}/{} pages",
                                                                job.progress * 100.0,
                                                                job.page,
                                                                job.total
                                                            ),
                                                        })
                                                        .size(theme::FONT_CAPTION)
                                                        .color(theme::TEXT_SOFT),
                                                    );
                                                },
                                            );
                                        }
                                    });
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
            self.set_toast(t(lang, "Wird abgebrochen…", "Canceling…"), false);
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
