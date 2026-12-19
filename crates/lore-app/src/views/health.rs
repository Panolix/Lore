use egui::{RichText, ScrollArea};

use crate::app::{LoreApp, Screen};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn health_view(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let mut recheck = false;
        let mut open_target: Option<(i64, Option<u32>)> = None;
        let mut fix_action: Option<(i64, String)> = None;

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
                    self.render_lens_header(
                        ui,
                        &[
                            (Screen::Review, t(lang, "Prüfung", "Review")),
                            (Screen::Health, t(lang, "Qualität", "Health")),
                        ],
                        Some(t(
                            lang,
                            "Extraktionsqualität pro Material: OCR-Konfidenz, Seiten- und Aufgabenfolgen, Einheitengröße und abgeschnittene Enden.",
                            "Extraction quality per material: OCR confidence, page and exercise sequences, unit size and truncated endings.",
                        )),
                        |ui| {
                            if widgets::secondary_button(
                                ui,
                                t(lang, "Erneut prüfen", "Recheck"),
                            )
                            .clicked()
                            {
                                recheck = true;
                            }
                        },
                    );

                    if let Some(error) = &self.health_error {
                    ui.colored_label(
                        theme::RED,
                        match lang {
                            i18n::UiLanguage::De => format!("Qualitätsprüfung fehlgeschlagen: {error}"),
                            i18n::UiLanguage::En => format!("Health check failed: {error}"),
                        },
                    );
                    return;
                }
                if self.health_pending.is_some() {
                    ui.spinner();
                    ui.label(t(lang, "Prüfe Materialien…", "Checking materials…"));
                    return;
                }

                if reports.is_empty() {
                    widgets::empty_state_icon(
                        ui,
                        widgets::Icon::Health,
                        t(lang, "Noch nichts zu prüfen", "Nothing to check yet"),
                        t(
                            lang,
                            "Füge ein Material hinzu; Lore legt dann health.json neben dem Material ab.",
                            "Add a material and Lore writes health.json next to the book.",
                        ),
                    );
                    return;
                }

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for report in &reports {
                            let matched_book_id = self
                                .books
                                .iter()
                                .find(|book| book.slug == report.book_slug)
                                .map(|book| book.id);
                            widgets::card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let informational = !report.issues.is_empty()
                                    && report.issues.iter().all(|issue| {
                                        matches!(
                                            issue.code.as_str(),
                                            "extraction_in_progress" | "extraction_incomplete"
                                        )
                                    });
                                let (color, label) = if report.issues.is_empty() {
                                    (theme::GREEN, t(lang, "sauber", "clean").to_string())
                                } else if informational {
                                    (
                                        theme::TEXT_MUTED,
                                        t(lang, "ausstehend", "pending").to_string(),
                                    )
                                } else {
                                    let high = report
                                        .issues
                                        .iter()
                                        .any(|issue| issue.severity == "high");
                                    (
                                        if high { theme::RED } else { theme::AMBER },
                                        match lang {
                                            i18n::UiLanguage::De => {
                                                if report.issues.len() == 1 {
                                                    "1 Hinweis".to_string()
                                                } else {
                                                    format!("{} Hinweise", report.issues.len())
                                                }
                                            }
                                            i18n::UiLanguage::En => {
                                                format!("{} issue(s)", report.issues.len())
                                            }
                                        },
                                    )
                                };
                                // Wrapped header: long titles and narrow windows
                                // move the badge/action to the next line instead
                                // of painting the Open button over the title.
                                if ui.available_width() >= 540.0 {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            theme::semibold_text(
                                                widgets::truncate(&report.title, 72),
                                                theme::FONT_H2,
                                            )
                                            .color(theme::TEXT),
                                        );
                                        widgets::badge(
                                            ui,
                                            &label,
                                            color,
                                            theme::tint(color, 0x20),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if let Some(book_id) = matched_book_id
                                                    && widgets::secondary_button(
                                                        ui,
                                                        t(lang, "Öffnen", "Open"),
                                                    )
                                                    .clicked()
                                                {
                                                    open_target = Some((book_id, None));
                                                }
                                            },
                                        );
                                    });
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            theme::semibold_text(
                                                widgets::truncate(&report.title, 72),
                                                theme::FONT_H2,
                                            )
                                            .color(theme::TEXT),
                                        );
                                        widgets::badge(
                                            ui,
                                            &label,
                                            color,
                                            theme::tint(color, 0x20),
                                        );
                                        if let Some(book_id) = matched_book_id
                                            && widgets::secondary_button(
                                                ui,
                                                t(lang, "Öffnen", "Open"),
                                            )
                                            .clicked()
                                        {
                                            open_target = Some((book_id, None));
                                        }
                                    });
                                }
                                ui.add_space(theme::SPACE_XS);
                                ui.label(
                                    RichText::new(match lang {
                                        i18n::UiLanguage::De => format!(
                                            "{} Seiten · {} Einheiten · {} Abbildungen · {} Zusammenfassungen · {} Buchseiten · {} Aufgabennummern",
                                            report.metrics.pages,
                                            report.metrics.chunks,
                                            report.metrics.figures,
                                            report.metrics.summaries,
                                            report.metrics.printed_pages_found,
                                            report.metrics.exercise_labels
                                        ),
                                        i18n::UiLanguage::En => format!(
                                            "{} pages · {} units · {} figures · {} summaries · {} printed pages · {} exercise labels",
                                            report.metrics.pages,
                                            report.metrics.chunks,
                                            report.metrics.figures,
                                            report.metrics.summaries,
                                            report.metrics.printed_pages_found,
                                            report.metrics.exercise_labels
                                        ),
                                    })
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::TEXT_MUTED),
                                );

                                if !report.issues.is_empty() {
                                    ui.add_space(theme::SPACE_SM);
                                    let (rule, _) = ui.allocate_exact_size(
                                        egui::Vec2::new(ui.available_width(), 1.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(rule, 0, theme::BORDER);
                                    ui.add_space(theme::SPACE_SM);
                                }

                                for issue in &report.issues {
                                    let (msg, fix) = i18n::health_issue_copy(lang, issue);
                                    let color = match issue.severity.as_str() {
                                        "high" => theme::RED,
                                        "medium" => theme::AMBER,
                                        _ => theme::TEXT_MUTED,
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        widgets::badge(
                                            ui,
                                            i18n::health_severity_label(lang, &issue.severity),
                                            color,
                                            theme::tint(color, 0x18),
                                        );
                                        ui.label(
                                            RichText::new(&msg)
                                                .size(theme::FONT_SMALL)
                                                .color(theme::TEXT),
                                        );
                                    });
                                    if !issue.pages.is_empty() || fix.is_some() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(theme::SPACE_LG);
                                            ui.vertical(|ui| {
                                                if !issue.pages.is_empty() {
                                                    let linkable = matches!(
                                                        issue.code.as_str(),
                                                        "needs_ocr"
                                                            | "source_text_sparse"
                                                            | "ocr_low_confidence"
                                                            | "possible_spreads"
                                                    );
                                                    if linkable && let Some(book_id) = matched_book_id {
                                                        ui.horizontal_wrapped(|ui| {
                                                            ui.label(
                                                                RichText::new(t(
                                                                    lang,
                                                                    "Seiten:",
                                                                    "pages:",
                                                                ))
                                                                .size(theme::FONT_MICRO)
                                                                .color(theme::TEXT_SOFT),
                                                            );
                                                            for entry in &issue.pages {
                                                                let page_num = entry
                                                                    .split(|c: char| !c.is_ascii_digit())
                                                                    .find(|part| !part.is_empty())
                                                                    .and_then(|part| part.parse::<u32>().ok());
                                                                if let Some(page) = page_num {
                                                                    if widgets::chip(ui, false, entry)
                                                                        .on_hover_text(t(
                                                                            lang,
                                                                            "Seite unter Bibliothek → Seiten prüfen",
                                                                            "Inspect page in Library → Pages",
                                                                        ))
                                                                        .clicked()
                                                                    {
                                                                        open_target = Some((book_id, Some(page)));
                                                                    }
                                                                } else {
                                                                    ui.label(
                                                                        RichText::new(entry)
                                                                            .size(theme::FONT_MICRO)
                                                                            .color(theme::TEXT_SOFT),
                                                                    );
                                                                }
                                                            }
                                                        });
                                                    } else {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{} {}",
                                                                t(lang, "Seiten:", "pages:"),
                                                                issue.pages.join(", ")
                                                            ))
                                                            .size(theme::FONT_MICRO)
                                                            .color(theme::TEXT_SOFT),
                                                        );
                                                    }
                                                }
                                                if let Some(fix) = &fix {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} {fix}",
                                                            t(lang, "Lösung:", "fix:")
                                                        ))
                                                        .size(theme::FONT_CAPTION)
                                                        .color(theme::TEXT_MUTED),
                                                    );
                                                }
                                                if let Some(button_label) =
                                                    auto_fix_label(&issue.code, lang)
                                                {
                                                    ui.add_space(4.0);
                                                    let clicked = widgets::secondary_button(
                                                        ui,
                                                        button_label,
                                                    )
                                                    .on_hover_text(t(
                                                        lang,
                                                        "Baut die Einheiten aus den vorhandenen Extraktionsblöcken neu auf und startet danach automatisch eine neue Qualitätsprüfung.",
                                                        "Rebuilds the units from the existing extraction blocks, then automatically runs a fresh quality check.",
                                                    ))
                                                    .clicked();
                                                    if clicked && let Some(book_id) = matched_book_id
                                                    {
                                                        fix_action =
                                                            Some((book_id, issue.code.clone()));
                                                    }
                                                }
                                            });
                                        });
                                    }
                                    ui.add_space(theme::SPACE_SM);
                                }
                            });
                            ui.add_space(10.0);
                        }
                    });
                });
            });

        if let Some((book_id, code)) = fix_action {
            self.apply_health_fix(book_id, &code);
        } else {
            if self.health_pending.is_none() {
                self.health_reports = Some(reports);
            }
            if recheck {
                self.recheck_health();
            }
        }
        if let Some((book_id, page)) = open_target {
            self.open_book_at_page(book_id, page);
        }
    }
}

/// Issues whose suggested repair is a deterministic unit rebuild. The button
/// only appears for these so the Health view never offers a no-op "fix".
fn auto_fix_label(code: &str, lang: i18n::UiLanguage) -> Option<&'static str> {
    match code {
        "tiny_units"
        | "oversized_units"
        | "units_end_mid_sentence"
        | "duplicate_unit_ids"
        | "exercise_gaps"
        | "duplicate_exercise_labels" => Some(t(
            lang,
            "Einheiten neu aufbauen & prüfen",
            "Rebuild units & recheck",
        )),
        _ => None,
    }
}
