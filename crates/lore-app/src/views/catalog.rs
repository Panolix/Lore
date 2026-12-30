use egui::{Align, Layout, RichText, ScrollArea};

use crate::app::{LoreApp, Screen};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn catalog_view(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let mut build = false;
        let mut open_folder = false;
        let mut merge_source: Option<String> = None;
        let mut undo_merge: Option<String> = None;

        self.load_catalog();
        let busy = self.catalog_work.pending.is_some();
        let has_synthesis = self
            .catalog
            .as_ref()
            .map(|catalog| catalog.topics.iter().any(|topic| topic.synthesis.is_some()))
            .unwrap_or(false);
        let mut synthesize = false;

        egui::CentralPanel::default()
            .frame(widgets::screen_frame())
            .show(ctx, |ui| {
                let has_catalog = self.catalog.is_some();
                self.render_lens_header(
                    ui,
                    &[
                        (Screen::Library, t(lang, "Materialien", "Materials")),
                        (Screen::Catalog, t(lang, "Katalog", "Catalog")),
                    ],
                    Some(t(
                        lang,
                        "Optionaler Übersichtsindex: ordnet Kapitel buchübergreifend zu Themen. Extrahierte Texte, Abbildungen und Export-Pakete bleiben unverändert.",
                        "Optional browsing index: groups chapters into cross-book topics. It never changes the extracted text, figures or export bundle.",
                    )),
                    |ui| {
                        if has_catalog {
                            widgets::overflow_menu(
                                ui,
                                "catalog-actions",
                                t(
                                    lang,
                                    "Optionale Katalogaktionen",
                                    "Optional catalog actions",
                                ),
                                |ui| {
                                    if widgets::menu_item(
                                        ui,
                                        t(
                                            lang,
                                            "Optionale KI-Themenübersichten erstellen",
                                            "Write optional AI topic summaries",
                                        ),
                                        false,
                                        !busy,
                                    )
                                    .clicked()
                                    {
                                        synthesize = true;
                                        ui.close();
                                    }
                                },
                            );
                        }
                        let label = if has_catalog {
                            t(lang, "Aktualisieren", "Refresh")
                        } else {
                            t(lang, "Erstellen", "Build")
                        };
                        if ui
                            .add_enabled_ui(!busy, |ui| widgets::secondary_button(ui, label))
                            .inner
                            .clicked()
                        {
                            build = true;
                        }
                        if widgets::ghost_button(ui, t(lang, "Ordner öffnen", "Open folder"))
                            .clicked()
                        {
                            open_folder = true;
                        }
                    },
                );

                widgets::content_wide(ui, |ui| {
                    catalog_busy(ui, &self.catalog_work);

                let Some(catalog) = &self.catalog else {
                    widgets::empty_state_icon(
                        ui,
                        widgets::Icon::Catalog,
                        if busy {
                            t(lang, "Katalog wird erstellt", "Catalog work in progress")
                        } else {
                            t(lang, "Noch kein Katalog", "No catalog yet")
                        },
                        if busy {
                            t(
                                lang,
                                "Die anderen Bereiche bleiben währenddessen normal nutzbar.",
                                "You can keep using the other screens while it runs.",
                            )
                        } else {
                            t(
                                lang,
                                "Erstellt den Katalog aus vorhandenen Materialien und Zusammenfassungen. Kein KI-Modell erforderlich.",
                                "Build it from the current materials and their summaries. No model is needed.",
                            )
                        },
                    );
                    return;
                };

                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Erstellt {} · {} · {} · {} Themen",
                            catalog.generated_at,
                            i18n::count_materials(lang, catalog.books.len()),
                            i18n::count_chapters(lang, catalog.chapter_count()),
                            catalog.topics.len()
                        ),
                        i18n::UiLanguage::En => format!(
                            "Generated {} · {} materials · {} chapters · {} topics",
                            catalog.generated_at,
                            catalog.books.len(),
                            catalog.chapter_count(),
                            catalog.topics.len()
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
                );

                ui.add_space(10.0);

                ScrollArea::vertical()
                    .id_salt("catalog")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut groups: Vec<(String, Vec<u8>, Vec<&lore_core::CatalogBook>)> =
                            Vec::new();
                        for book in &catalog.books {
                            let key = (book.subject.clone(), book.effective_grades());
                            if let Some(group) = groups
                                .iter_mut()
                                .find(|group| group.0 == key.0 && group.1 == key.1)
                            {
                                group.2.push(book);
                            } else {
                                groups.push((key.0, key.1, vec![book]));
                            }
                        }

                        for (subject, grades, books) in groups {
                            let subject = if subject.is_empty() {
                                t(lang, "Nicht kategorisiert", "Uncategorised").to_string()
                            } else {
                                let mut chars = subject.chars();
                                match chars.next() {
                                    Some(first) => {
                                        format!("{}{}", first.to_uppercase(), chars.as_str())
                                    }
                                    None => subject.clone(),
                                }
                            };
                            let label = if grades.is_empty() {
                                subject
                            } else {
                                format!("{subject} · {}", i18n::grades_display(lang, &grades))
                            };
                            widgets::section_label(ui, &label);

                            for book in books {
                                catalog_book_card(ui, book, lang);
                                ui.add_space(8.0);
                            }
                        }

                        ui.add_space(10.0);
                        widgets::section_label(ui, t(lang, "Themen", "Topics"));
                        if catalog.topics.is_empty() {
                            ui.label(
                                RichText::new(t(
                                    lang,
                                    "Noch keine Themen. Erstelle Zusammenfassungen in den Materialien und aktualisiere den Katalog.",
                                    "No topics yet. Summarize materials with `lore summarize`, then rebuild.",
                                ))
                                .size(theme::FONT_SMALL)
                                .color(theme::TEXT_MUTED),
                            );
                        }
                        for topic in &catalog.topics {
                            if catalog_topic_card(ui, topic, !busy, lang) {
                                merge_source = Some(topic.name.clone());
                            }
                            ui.add_space(6.0);
                        }

                        let overrides = &self.catalog_work.overrides;
                        if !overrides.merges.is_empty() {
                            ui.add_space(10.0);
                            widgets::section_label(
                                ui,
                                t(lang, "Manuelle Zusammenführungen", "Manual merges"),
                            );
                            for group in &overrides.merges {
                                ui.horizontal(|ui| {
                                    let label = if group.len() > 1 {
                                        format!("{} ← {}", group[0], group[1..].join(", "))
                                    } else {
                                        group[0].clone()
                                    };
                                    ui.label(
                                        RichText::new(label)
                                            .size(theme::FONT_CAPTION)
                                            .color(theme::TEXT_MUTED),
                                    );
                                    if ui
                                        .add_enabled_ui(!busy, |ui| {
                                            widgets::secondary_button(
                                                ui,
                                                t(lang, "Rückgängig", "Undo"),
                                            )
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        undo_merge = Some(group[0].clone());
                                    }
                                });
                            }
                        }

                        ui.add_space(20.0);
                    });
                });
            });

        if build {
            match self.build_catalog_from_vault() {
                Ok(message) => self.set_toast(message, false),
                Err(error) => self.set_toast(error, true),
            }
        }
        if synthesize {
            self.start_catalog_synthesis(has_synthesis);
        }
        if let Some(source) = merge_source {
            self.merge_target = self
                .catalog
                .as_ref()
                .and_then(|catalog| {
                    catalog
                        .topics
                        .iter()
                        .find(|topic| topic.name != source)
                        .map(|topic| topic.name.clone())
                })
                .unwrap_or_default();
            self.merge_topic = Some(source);
        }
        if let Some(keep) = undo_merge {
            match self.unmerge_catalog_group(&keep) {
                Ok(message) => self.set_toast(message, false),
                Err(error) => self.set_toast(error, true),
            }
        }
        self.merge_topic_modal(ctx);
        if open_folder {
            crate::app::reveal(&self.vault.root().join("catalog"));
        }
    }

    /// Ask which topic the selected one should be merged into.
    fn merge_topic_modal(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(source) = self.merge_topic.clone() else {
            return;
        };
        let choices: Vec<String> = self
            .catalog
            .as_ref()
            .map(|catalog| {
                catalog
                    .topics
                    .iter()
                    .filter(|topic| topic.name != source)
                    .map(|topic| topic.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut target = if choices.iter().any(|name| name == &self.merge_target) {
            self.merge_target.clone()
        } else {
            choices.first().cloned().unwrap_or_default()
        };

        let mut open = true;
        let mut cancel = false;
        let mut merge = false;
        widgets::dialog(
            ctx,
            "merge-topic-modal",
            t(lang, "Themen zusammenführen", "Merge topic"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!("„{source}“ zusammenführen mit"),
                        i18n::UiLanguage::En => format!("Merge “{source}” into"),
                    })
                    .size(theme::FONT_BODY)
                    .color(theme::TEXT),
                );
                ui.add_space(theme::SPACE_XS);
                widgets::suite_combo("merge-target")
                    .selected_text(&target)
                    .show_ui(ui, |ui| {
                        for name in &choices {
                            if widgets::combo_option(ui, &target == name, name.clone()).clicked() {
                                target = name.clone();
                            }
                        }
                    });
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Das gewählte Zielthema behält seinen Namen und alle Verweise beider Themen. Eine vorhandene Übersicht wird entfernt und kann neu erzeugt werden.",
                        "The chosen topic keeps its name and both sets of references are combined. The old overview is dropped and can be regenerated.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if ui
                        .add_enabled_ui(
                            !target.is_empty() && self.catalog_work.pending.is_none(),
                            |ui| widgets::primary_button(ui, t(lang, "Zusammenführen", "Merge")),
                        )
                        .inner
                        .clicked()
                    {
                        merge = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if cancel {
            open = false;
        }
        if !open {
            self.merge_topic = None;
            return;
        }
        self.merge_target = target.clone();
        if merge {
            self.merge_topic = None;
            match self.merge_catalog_topics(&target, &source) {
                Ok(message) => self.set_toast(message, false),
                Err(error) => self.set_toast(error, true),
            }
        }
    }
}

fn catalog_busy(ui: &mut egui::Ui, state: &crate::catalog_worker::CatalogState) {
    if state.is_slow() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(&state.message);
        });
        ui.add_space(8.0);
    }
}

fn catalog_book_card(ui: &mut egui::Ui, book: &lore_core::CatalogBook, lang: i18n::UiLanguage) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::semibold_text(&book.title, theme::FONT_H2).color(theme::TEXT));
            ui.label(
                RichText::new(format!("· {}", book.slug))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(i18n::count_chapters(lang, book.chapters.len()))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
            });
        });

        ui.add_space(6.0);
        if book.chapters.is_empty() {
            ui.label(
                RichText::new(t(
                    lang,
                    "Noch keine Kapitel extrahiert.",
                    "No chapters extracted yet.",
                ))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
            );
        } else {
            egui::CollapsingHeader::new(
                RichText::new(format!(
                    "{} ({})",
                    t(lang, "Kapitel", "Chapters"),
                    book.chapters.len()
                ))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
            )
            .id_salt(format!("catalog-book-{}", book.slug))
            .default_open(book.chapters.len() <= 12)
            .show(ui, |ui| {
                for chapter in &book.chapters {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(widgets::truncate(&chapter.title, 88))
                                .size(theme::FONT_SMALL)
                                .color(theme::TEXT),
                        )
                        .on_hover_text(&chapter.title);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !chapter.pages.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        t(lang, "S.", "p."),
                                        chapter.pages
                                    ))
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_MUTED),
                                );
                            }
                            if chapter.ai_generated {
                                ui.label(
                                    RichText::new(t(lang, "KI", "AI"))
                                        .size(theme::FONT_MICRO)
                                        .color(theme::TEXT_SOFT),
                                );
                            }
                        });
                    });
                    if let Some(summary) = &chapter.summary {
                        ui.label(
                            RichText::new(widgets::truncate(summary, 220))
                                .size(theme::FONT_CAPTION)
                                .line_height(Some(theme::FONT_CAPTION * 1.4))
                                .color(theme::TEXT_MUTED),
                        );
                    }
                    ui.add_space(4.0);
                }
            });
        }
    });
}

fn catalog_topic_card(
    ui: &mut egui::Ui,
    topic: &lore_core::CatalogTopic,
    enabled: bool,
    lang: i18n::UiLanguage,
) -> bool {
    let mut merge = false;
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(&topic.name).size(theme::FONT_SMALL).strong());
            ui.label(
                RichText::new(i18n::count_references(lang, topic.books.len()))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    widgets::overflow_menu(
                        ui,
                        ("topic-actions", &topic.name),
                        t(lang, "Themenaktionen", "Topic actions"),
                        |ui| {
                            if widgets::menu_item(
                                ui,
                                t(
                                    lang,
                                    "Mit anderem Thema zusammenführen…",
                                    "Combine with another topic…",
                                ),
                                false,
                                enabled,
                            )
                            .clicked()
                            {
                                merge = true;
                                ui.close();
                            }
                        },
                    );
                });
            });
        });
        ui.add_space(4.0);
        for reference in &topic.books {
            ui.label(
                RichText::new(format!(
                    "{} · {} · {} {}",
                    reference.book_title,
                    reference.chapter,
                    t(lang, "S.", "p."),
                    reference.pages
                ))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
            );
        }
        if let Some(synthesis) = &topic.synthesis {
            ui.add_space(6.0);
            ui.label(
                RichText::new(synthesis)
                    .size(theme::FONT_CAPTION)
                    .line_height(Some(theme::FONT_CAPTION * 1.45))
                    .color(theme::TEXT),
            );
        }
    });
    merge
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_worker::{CatalogOperation, CatalogState};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    #[test]
    fn busy_message_is_visible_only_while_catalog_work_is_pending() {
        let idle = CatalogState::default();
        let mut harness = Harness::new_ui(move |ui| catalog_busy(ui, &idle));
        harness.run();
        assert!(harness.query_by_label("Building catalog").is_none());
        let mut busy = CatalogState::default();
        busy.begin(1, &CatalogOperation::Build);
        let mut harness = Harness::new_ui(move |ui| catalog_busy(ui, &busy));
        harness.run();
        assert!(harness.query_by_label("Building catalog").is_none());
        let mut slow = CatalogState::default();
        slow.begin(1, &CatalogOperation::Build);
        slow.pending_since =
            Some(std::time::Instant::now() - std::time::Duration::from_millis(300));
        let mut harness = Harness::new_ui(move |ui| catalog_busy(ui, &slow));
        // Spinners intentionally repaint continuously; do not run to idle.
        harness.run_steps(2);
        harness.get_by_label("Building catalog");
    }

    #[test]
    fn merge_control_is_disabled_during_work_and_clickable_afterwards() {
        let topic = lore_core::CatalogTopic {
            name: "Fractions".into(),
            ..Default::default()
        };
        let mut harness = Harness::new_ui_state(
            move |ui, (enabled, clicked)| {
                if catalog_topic_card(ui, &topic, *enabled, i18n::UiLanguage::En) {
                    *clicked = true;
                }
            },
            (false, false),
        );
        assert!(harness.get_by_label("•••").accesskit_node().is_disabled());
        assert!(!harness.state().1);
        harness.state_mut().0 = true;
        harness.run();
        assert!(!harness.get_by_label("•••").accesskit_node().is_disabled());
        harness.get_by_label("•••").click();
        harness.run();
        harness.get_by_label("Combine with another topic…").click();
        harness.run();
        assert!(harness.state().1);
    }
}
