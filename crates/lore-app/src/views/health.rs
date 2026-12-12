use egui::{RichText, ScrollArea};

use crate::app::LoreApp;
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn health_view(&mut self, ctx: &egui::Context) {
        let mut recheck = false;

        if self.health_reports.is_none() {
            self.request_health();
        }
        let reports = self.health_reports.take().unwrap_or_default();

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
                    "Health",
                    Some("Extraction quality per material: OCR confidence, page and exercise sequences, unit size and truncated endings."),
                    |ui| {
                        if widgets::secondary_button(ui, "Recheck").clicked() {
                            recheck = true;
                        }
                    },
                );

                ui.add_space(theme::SPACE_LG);

                if let Some(error) = &self.health_error { ui.colored_label(theme::RED, format!("Health check failed: {error}")); return; }
                if self.health_pending.is_some() { ui.spinner(); ui.label("Checking materials…"); return; }

                if reports.is_empty() {
                    widgets::empty_state(
                        ui,
                        "Nothing to check yet",
                        "Add a material and Lore writes health.json next to the book.",
                    );
                    return;
                }

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for report in &reports {
                            widgets::card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&report.title)
                                            .size(theme::FONT_H2)
                                            .strong(),
                                    );
                                    let informational = !report.issues.is_empty()
                                        && report.issues.iter().all(|issue| {
                                            matches!(
                                                issue.code.as_str(),
                                                "extraction_in_progress" | "extraction_incomplete"
                                            )
                                        });
                                    let (color, label) = if report.issues.is_empty() {
                                        (theme::GREEN, "clean".to_string())
                                    } else if informational {
                                        (theme::TEXT_MUTED, "pending".to_string())
                                    } else {
                                        let high = report
                                            .issues
                                            .iter()
                                            .any(|issue| issue.severity == "high");
                                        (
                                            if high { theme::RED } else { theme::AMBER },
                                            format!("{} issue(s)", report.issues.len()),
                                        )
                                    };
                                    widgets::badge(
                                        ui,
                                        &label,
                                        color,
                                        theme::tint(color, 0x20),
                                    );
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "{} pages · {} units · {} figures · {} summaries · {} printed pages · {} exercise labels",
                                        report.metrics.pages,
                                        report.metrics.chunks,
                                        report.metrics.figures,
                                        report.metrics.summaries,
                                        report.metrics.printed_pages_found,
                                        report.metrics.exercise_labels
                                    ))
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::TEXT_MUTED),
                                );
                                ui.add_space(6.0);

                                for issue in &report.issues {
                                    let color = match issue.severity.as_str() {
                                        "high" => theme::RED,
                                        "medium" => theme::AMBER,
                                        _ => theme::TEXT_MUTED,
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        widgets::badge(
                                            ui,
                                            &issue.severity,
                                            color,
                                            theme::tint(color, 0x18),
                                        );
                                        ui.label(
                                            RichText::new(&issue.message)
                                                .size(theme::FONT_SMALL)
                                                .color(theme::TEXT),
                                        );
                                    });
                                    if !issue.pages.is_empty() {
                                        ui.label(
                                            RichText::new(format!(
                                                "pages: {}",
                                                issue.pages.join(", ")
                                            ))
                                            .size(theme::FONT_MICRO)
                                            .color(theme::TEXT_SOFT),
                                        );
                                    }
                                    if let Some(fix) = &issue.fix {
                                        ui.label(
                                            RichText::new(format!("fix: {fix}"))
                                                .size(theme::FONT_MICRO)
                                                .color(theme::TEXT_SOFT),
                                        );
                                    }
                                    ui.add_space(3.0);
                                }
                            });
                            ui.add_space(10.0);
                        }
                    });
                });
            });

        if self.health_pending.is_none() {
            self.health_reports = Some(reports);
        }
        if recheck {
            self.health_reports = None;
        }
    }
}
