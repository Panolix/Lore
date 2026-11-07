use egui::{Align, Align2, Layout, RichText, ScrollArea, Vec2};

use crate::app::LoreApp;
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn catalog_view(&mut self, ctx: &egui::Context) {
        let mut build = false;
        let mut open_folder = false;
        let mut merge_source: Option<String> = None;
        let mut undo_merge: Option<String> = None;

        if self.catalog.is_none() {
            self.catalog =
                lore_core::read_catalog(&self.vault.root().join("catalog").join("catalog.json"))
                    .ok()
                    .flatten();
        }
        let has_synthesis = self
            .catalog
            .as_ref()
            .map(|catalog| catalog.topics.iter().any(|topic| topic.synthesis.is_some()))
            .unwrap_or(false);
        let mut synthesize = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Catalog").size(theme::FONT_DISPLAY).strong());
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(
                                "Every material, its chapters and the topics they share. Topic overviews use the summarizer; everything else is deterministic.",
                            )
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Open folder").clicked() {
                            open_folder = true;
                        }
                        let label = if self.catalog.is_some() {
                            "Rebuild catalog"
                        } else {
                            "Build catalog"
                        };
                        if ui.button(label).clicked() {
                            build = true;
                        }
                        if self.catalog.is_some()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if has_synthesis {
                                            "Regenerate overviews"
                                        } else {
                                            "Synthesize topics"
                                        })
                                        .size(theme::FONT_SMALL)
                                        .color(theme::ON_ACCENT),
                                    )
                                    .fill(theme::ACCENT),
                                )
                                .clicked()
                        {
                            synthesize = true;
                        }
                    });
                });

                ui.add_space(14.0);

                let Some(catalog) = &self.catalog else {
                    widgets::empty_state(
                        ui,
                        "No catalog yet",
                        "Build it from the current materials and their summaries. No model is needed.",
                    );
                    return;
                };

                ui.label(
                    RichText::new(format!(
                        "Generated {} · {} materials · {} chapters · {} topics",
                        catalog.generated_at,
                        catalog.books.len(),
                        catalog.chapter_count(),
                        catalog.topics.len()
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
                );

                ui.add_space(10.0);

                ScrollArea::vertical()
                    .id_salt("catalog")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut groups: Vec<(String, Option<u8>, Vec<&lore_core::CatalogBook>)> =
                            Vec::new();
                        for book in &catalog.books {
                            let key = (book.subject.clone(), book.grade);
                            if let Some(group) = groups
                                .iter_mut()
                                .find(|group| group.0 == key.0 && group.1 == key.1)
                            {
                                group.2.push(book);
                            } else {
                                groups.push((key.0, key.1, vec![book]));
                            }
                        }

                        for (subject, grade, books) in groups {
                            let subject = if subject.is_empty() {
                                "Uncategorised".to_string()
                            } else {
                                let mut chars = subject.chars();
                                match chars.next() {
                                    Some(first) => {
                                        format!("{}{}", first.to_uppercase(), chars.as_str())
                                    }
                                    None => subject.clone(),
                                }
                            };
                            let label = match grade {
                                Some(grade) => format!("{subject} · Grade {grade}"),
                                None => subject,
                            };
                            widgets::section_label(ui, &label);

                            for book in books {
                                catalog_book_card(ui, book);
                                ui.add_space(8.0);
                            }
                        }

                        ui.add_space(10.0);
                        widgets::section_label(ui, "Topics");
                        if catalog.topics.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No topics yet. Summarize materials with `lore summarize`, then rebuild.",
                                )
                                .size(theme::FONT_SMALL)
                                .color(theme::TEXT_MUTED),
                            );
                        }
                        for topic in &catalog.topics {
                            if catalog_topic_card(ui, topic) {
                                merge_source = Some(topic.name.clone());
                            }
                            ui.add_space(6.0);
                        }

                        let dir = self.vault.root().join("catalog");
                        let overrides = lore_core::read_overrides(&dir).unwrap_or_default();
                        if !overrides.merges.is_empty() {
                            ui.add_space(10.0);
                            widgets::section_label(ui, "Manual merges");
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
                                    if ui.button("Undo").clicked() {
                                        undo_merge = Some(group[0].clone());
                                    }
                                });
                            }
                        }

                        ui.add_space(20.0);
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
        egui::Window::new("Merge topic")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(RichText::new(format!("Merge “{source}” into")).size(theme::FONT_BODY));
                ui.add_space(4.0);
                egui::ComboBox::from_id_salt("merge-target")
                    .selected_text(&target)
                    .show_ui(ui, |ui| {
                        for name in &choices {
                            ui.selectable_value(&mut target, name.clone(), name);
                        }
                    });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "The chosen topic keeps its name and both sets of references are combined. \
                         The old overview is dropped and can be regenerated.",
                    )
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(
                            !target.is_empty(),
                            egui::Button::new(
                                RichText::new("Merge")
                                    .size(theme::FONT_SMALL)
                                    .color(theme::ON_ACCENT),
                            )
                            .fill(theme::ACCENT),
                        )
                        .clicked()
                    {
                        merge = true;
                    }
                });
            });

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

    /// Build the catalog from the store and the per-book summaries, then write
    /// `catalog.json`, `topics.json` and `CATALOG.md`.
    pub(crate) fn build_catalog_from_vault(&mut self) -> Result<String, String> {
        let books = self.store.list_books().map_err(|error| error.to_string())?;
        let mut catalog_books = Vec::new();
        let mut missing = 0usize;

        for book in books {
            let summaries =
                lore_core::read_summaries(&self.vault.book_dir(&book.slug).join("summaries.json"))
                    .unwrap_or_default();

            let chapters = if summaries.is_empty() {
                missing += 1;
                let chunks = self
                    .store
                    .chunks(book.id)
                    .map_err(|error| error.to_string())?;
                lore_core::chapters_from_chunks(&chunks)
            } else {
                summaries
                    .iter()
                    .filter(|summary| summary.level == "chapter")
                    .map(|summary| lore_core::CatalogChapter {
                        id: summary.id.clone(),
                        title: summary.title.clone(),
                        pages: summary.pages.clone(),
                        summary: Some(summary.text.clone()),
                        ai_generated: summary.ai_generated,
                    })
                    .collect()
            };

            catalog_books.push(lore_core::CatalogBook {
                slug: book.slug,
                title: book.title,
                subject: book.subject,
                grade: book.grade,
                language: book.language,
                chapters,
            });
        }

        let dir = self.vault.root().join("catalog");
        let overrides = lore_core::read_overrides(&dir).map_err(|error| error.to_string())?;
        let previous = lore_core::read_catalog(&dir.join("catalog.json"))
            .ok()
            .flatten();

        let mut catalog = lore_core::build_catalog(catalog_books);
        lore_core::apply_overrides(&mut catalog, &overrides);
        if let Some(previous) = previous {
            lore_core::carry_over_synthesis(&mut catalog, &previous);
        }
        lore_core::write_catalog(&dir, &catalog).map_err(|error| error.to_string())?;

        let mut message = format!(
            "Catalog built · {} materials · {} topics",
            catalog.books.len(),
            catalog.topics.len()
        );
        if missing > 0 {
            message.push_str(&format!(" · {missing} material(s) without summaries"));
        }

        self.catalog = Some(catalog);
        Ok(message)
    }

    /// Persist a manual topic merge and rebuild the catalog.
    pub(crate) fn merge_catalog_topics(
        &mut self,
        keep: &str,
        other: &str,
    ) -> Result<String, String> {
        let dir = self.vault.root().join("catalog");
        let mut overrides = lore_core::read_overrides(&dir).map_err(|error| error.to_string())?;
        overrides.add_merge(keep, other);
        lore_core::write_overrides(&dir, &overrides).map_err(|error| error.to_string())?;
        self.build_catalog_from_vault()
    }

    /// Drop a manual merge group and rebuild the catalog.
    pub(crate) fn unmerge_catalog_group(&mut self, keep: &str) -> Result<String, String> {
        let dir = self.vault.root().join("catalog");
        let mut overrides = lore_core::read_overrides(&dir).map_err(|error| error.to_string())?;
        overrides.remove_group(keep);
        lore_core::write_overrides(&dir, &overrides).map_err(|error| error.to_string())?;
        self.build_catalog_from_vault()
    }
}

fn catalog_book_card(ui: &mut egui::Ui, book: &lore_core::CatalogBook) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width().min(1000.0));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&book.title)
                    .size(theme::FONT_BODY + 0.5)
                    .strong(),
            );
            ui.label(
                RichText::new(&book.slug)
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} chapter(s)", book.chapters.len()))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
            });
        });

        ui.add_space(6.0);
        for chapter in &book.chapters {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&chapter.title)
                        .size(theme::FONT_SMALL)
                        .strong(),
                );
                if !chapter.pages.is_empty() {
                    ui.label(
                        RichText::new(format!("p. {}", chapter.pages))
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_MUTED),
                    );
                }
                if chapter.ai_generated {
                    ui.label(
                        RichText::new("AI")
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                }
            });
            if let Some(summary) = &chapter.summary {
                ui.label(
                    RichText::new(widgets::truncate(summary, 260))
                        .size(theme::FONT_CAPTION)
                        .line_height(Some(theme::FONT_CAPTION * 1.4))
                        .color(theme::TEXT_MUTED),
                );
            }
            ui.add_space(4.0);
        }
    });
}

fn catalog_topic_card(ui: &mut egui::Ui, topic: &lore_core::CatalogTopic) -> bool {
    let mut merge = false;
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width().min(1000.0));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&topic.name)
                    .size(theme::FONT_SMALL + 0.5)
                    .strong(),
            );
            ui.label(
                RichText::new(format!("{} reference(s)", topic.books.len()))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Merge…").clicked() {
                    merge = true;
                }
            });
        });
        ui.add_space(4.0);
        for reference in &topic.books {
            ui.label(
                RichText::new(format!(
                    "{} · {} · p. {}",
                    reference.book_title, reference.chapter, reference.pages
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
