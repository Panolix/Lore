use egui::{Align, Layout, RichText, ScrollArea, Sense, Vec2};

use crate::app::{LibraryTab, LoreApp, Screen, SortBy};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn library_view(&mut self, ctx: &egui::Context) {
        // Zotero's content/items/detail model in two panes: one collapsible
        // sidebar with Materials, Areas and Tags tabs, plus the detail pane.
        if self.show_sidebar {
            self.library_sidebar(ctx);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(16, 14)),
            )
            .show(ctx, |ui| {
                if let Some(id) = self.selected {
                    self.book_detail(ui, ctx, id);
                } else {
                    self.library_placeholder(ui);
                }
            });
    }

    fn library_sidebar(&mut self, ctx: &egui::Context) {
        let mut add = false;
        let mut clicked = None;
        let mut run_search = false;

        let areas: Vec<(String, Option<u8>, usize)> = {
            let mut areas: Vec<(String, Option<u8>, usize)> = Vec::new();
            for book in &self.books {
                if let Some(area) = areas
                    .iter_mut()
                    .find(|area| area.0 == book.subject && area.1 == book.grade)
                {
                    area.2 += 1;
                } else {
                    areas.push((book.subject.clone(), book.grade, 1));
                }
            }
            areas.sort_by(|a, b| {
                a.0.to_lowercase()
                    .cmp(&b.0.to_lowercase())
                    .then(a.1.cmp(&b.1))
            });
            areas
        };
        let tags: Vec<(String, usize)> = {
            let mut tags: Vec<(String, usize)> = Vec::new();
            for book in &self.books {
                for tag in &book.tags {
                    if let Some(entry) = tags.iter_mut().find(|entry| entry.0 == *tag) {
                        entry.1 += 1;
                    } else {
                        tags.push((tag.clone(), 1));
                    }
                }
            }
            tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            tags.truncate(24);
            tags
        };

        egui::SidePanel::left("library-sidebar")
            .default_width(270.0)
            .min_width(220.0)
            .max_width(380.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_APP)
                    .inner_margin(egui::Margin::symmetric(10, 12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Library").size(theme::FONT_H2).strong());
                    ui.label(
                        RichText::new(self.books.len().to_string())
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_button(ui, "‹")
                            .on_hover_text("Hide sidebar")
                            .clicked()
                        {
                            self.show_sidebar = false;
                        }
                        let can_add = self.sidecar.available();
                        let response = ui.add_enabled(can_add, {
                            let mut button = egui::Button::new(
                                RichText::new("+")
                                    .size(theme::FONT_SMALL)
                                    .color(theme::TEXT),
                            )
                            .min_size(Vec2::new(26.0, 24.0));
                            button = button.fill(theme::PANEL);
                            button
                        });
                        if response.clicked() {
                            add = true;
                        }
                        if can_add {
                            response
                                .on_hover_text(format!("Add a PDF  {}O", crate::app::mod_key()));
                        } else {
                            response.on_disabled_hover_text(
                                "Python sidecar not found. See Settings → About.",
                            );
                        }
                    });
                });

                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter materials…")
                        .desired_width(f32::INFINITY)
                        .margin(Vec2::new(8.0, 5.0)),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    if widgets::tab(
                        ui,
                        "Materials",
                        Some(self.books.len()),
                        self.library_tab == LibraryTab::Materials,
                    )
                    .clicked()
                    {
                        self.library_tab = LibraryTab::Materials;
                    }
                    if widgets::tab(
                        ui,
                        "Areas",
                        Some(areas.len()),
                        self.library_tab == LibraryTab::Areas,
                    )
                    .clicked()
                    {
                        self.library_tab = LibraryTab::Areas;
                    }
                    if widgets::tab(
                        ui,
                        "Tags",
                        Some(tags.len()),
                        self.library_tab == LibraryTab::Tags,
                    )
                    .clicked()
                    {
                        self.library_tab = LibraryTab::Tags;
                    }
                });
                ui.add_space(4.0);

                if self.library_area.is_some() || self.library_tag.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        if let Some((subject, grade)) = self.library_area.clone() {
                            let title = if subject.is_empty() {
                                "Uncategorised".to_string()
                            } else {
                                capitalize(&subject)
                            };
                            let label = match grade {
                                Some(grade) => format!("{title} · {grade}"),
                                None => title,
                            };
                            widgets::badge(ui, &label, theme::ACCENT, theme::ACCENT_SOFT);
                        }
                        if let Some(tag) = self.library_tag.clone() {
                            widgets::badge(ui, &tag, theme::ACCENT, theme::ACCENT_SOFT);
                        }
                        if widgets::ghost_button(ui, "Clear").clicked() {
                            self.library_area = None;
                            self.library_tag = None;
                        }
                    });
                    ui.add_space(4.0);
                }

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.library_tab {
                        LibraryTab::Materials => {
                            let needle = self.filter.trim().to_lowercase();
                            let area = self.library_area.clone();
                            let tag = self.library_tag.clone();
                            let mut visible: Vec<_> = self
                                .books
                                .iter()
                                .filter(|book| {
                                    let area_match =
                                        area.as_ref().is_none_or(|(subject, grade)| {
                                            book.subject == *subject && book.grade == *grade
                                        });
                                    let tag_match = tag.as_deref().is_none_or(|tag| {
                                        book.tags.iter().any(|value| value == tag)
                                    });
                                    let text_match = needle.is_empty()
                                        || book.title.to_lowercase().contains(&needle)
                                        || book.subject.to_lowercase().contains(&needle)
                                        || book.slug.contains(&needle);
                                    area_match && tag_match && text_match
                                })
                                .collect();
                            match self.sort_by {
                                SortBy::Recent => {}
                                SortBy::Title => {
                                    visible.sort_by_key(|book| book.title.to_lowercase())
                                }
                                SortBy::Subject => visible.sort_by(|a, b| {
                                    a.subject
                                        .to_lowercase()
                                        .cmp(&b.subject.to_lowercase())
                                        .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                                }),
                            }

                            if visible.is_empty() {
                                ui.add_space(20.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(if self.books.is_empty() {
                                            "No materials yet"
                                        } else {
                                            "Nothing matches"
                                        })
                                        .size(theme::FONT_SMALL)
                                        .color(theme::TEXT_MUTED),
                                    );
                                });
                            }

                            for book in visible {
                                if widgets::book_row(ui, book, self.selected == Some(book.id))
                                    .clicked()
                                {
                                    clicked = Some(book.id);
                                }
                            }
                        }
                        LibraryTab::Areas => {
                            if widgets::nav_row(
                                ui,
                                "All materials",
                                self.books.len(),
                                self.library_area.is_none(),
                            ) {
                                self.library_area = None;
                            }
                            ui.add_space(4.0);
                            for (subject, grade, count) in &areas {
                                let title = if subject.is_empty() {
                                    "Uncategorised".to_string()
                                } else {
                                    capitalize(subject)
                                };
                                let subtitle = grade.map(|grade| format!("Grade {grade}"));
                                let active = self
                                    .library_area
                                    .as_ref()
                                    .is_some_and(|(s, g)| s == subject && g == grade);
                                if widgets::filter_row(
                                    ui,
                                    &title,
                                    subtitle.as_deref(),
                                    *count,
                                    active,
                                ) {
                                    self.library_area = Some((subject.clone(), *grade));
                                    self.library_tag = None;
                                    self.library_tab = LibraryTab::Materials;
                                }
                            }
                        }
                        LibraryTab::Tags => {
                            if tags.is_empty() {
                                ui.add_space(20.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("No tags yet")
                                            .size(theme::FONT_SMALL)
                                            .color(theme::TEXT_MUTED),
                                    );
                                });
                            }
                            for (tag, count) in &tags {
                                let active = self.library_tag.as_deref() == Some(tag.as_str());
                                if widgets::filter_row(ui, tag, None, *count, active) {
                                    self.library_tag = Some(tag.clone());
                                    self.library_area = None;
                                    self.library_tab = LibraryTab::Materials;
                                }
                            }
                        }
                    });

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, "Search").clicked() {
                            run_search = true;
                        }
                        egui::ComboBox::from_id_salt("sort-books")
                            .selected_text(
                                RichText::new(self.sort_by.label()).size(theme::FONT_CAPTION),
                            )
                            .show_ui(ui, |ui| {
                                for sort in [SortBy::Recent, SortBy::Title, SortBy::Subject] {
                                    ui.selectable_value(&mut self.sort_by, sort, sort.label());
                                }
                            });
                    });
                });
            });

        if add {
            self.add_book_dialog();
        }
        if run_search {
            self.screen = Screen::Search;
            self.focus_search = true;
        }
        if let Some(id) = clicked {
            self.select(id);
        }
    }

    fn library_placeholder(&mut self, ui: &mut egui::Ui) {
        let stats = self.stats.clone();

        ui.label(
            RichText::new("Library overview")
                .size(theme::FONT_DISPLAY)
                .strong(),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new("Your teaching material, extracted, indexed and ready to cite.")
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );

        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            widgets::stat_card(
                ui,
                "Materials",
                &stats.total.to_string(),
                &format!("{} ready", stats.ready),
                theme::TEXT,
            );
            widgets::stat_card(
                ui,
                "Passages",
                &stats.chunks.to_string(),
                "citable passages",
                theme::ACCENT,
            );
            widgets::stat_card(
                ui,
                "Figures",
                &stats.figures.to_string(),
                "cropped from pages",
                theme::PURPLE,
            );
        });

        ui.add_space(16.0);

        if self.books.is_empty() {
            self.empty_library(ui);
        } else {
            widgets::card(ui, |ui| {
                ui.set_width(ui.available_width());
                widgets::section_label(ui, "Select a material");
                ui.label(
                    RichText::new("Pick a material to inspect its preview, figures and summaries.")
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(8.0);
                if widgets::primary_button(ui, "Add material").clicked() {
                    self.add_book_dialog();
                }
            });
        }
    }

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        let mut add = false;

        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Start with a PDF")
                            .size(theme::FONT_H2)
                            .color(theme::TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Drop a workbook anywhere in this window, or pick a file. \
                             Lore extracts text, detects headings, crops figures and builds \
                             a searchable index — all locally.",
                        )
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_add = self.sidecar.available();
                    let response = ui.add_enabled(
                        can_add,
                        egui::Button::new(
                            RichText::new("Add material").size(theme::FONT_SMALL).color(
                                if can_add {
                                    theme::ON_ACCENT
                                } else {
                                    theme::TEXT_SOFT
                                },
                            ),
                        )
                        .fill(if can_add {
                            theme::ACCENT
                        } else {
                            theme::PANEL_ELEVATED
                        }),
                    );
                    if response.clicked() {
                        add = true;
                    }
                    if !can_add {
                        response.on_disabled_hover_text(
                            "Python sidecar not found. See Settings → About.",
                        );
                    }
                });
            });
        });

        if add {
            self.add_book_dialog();
        }

        ui.add_space(14.0);
        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_label(ui, "How it works");
            ui.horizontal_wrapped(|ui| {
                step(
                    ui,
                    "1",
                    "Extract",
                    "Text blocks, headings and figure crops, with repeated headers removed.",
                );
                step(
                    ui,
                    "2",
                    "Index",
                    "Sections become passages of about 400 words (2,600 characters) that keep exercises intact.",
                );
                step(
                    ui,
                    "3",
                    "Cite",
                    "Every passage carries material, chapter and page for the agent.",
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if widgets::secondary_button(ui, "Open search").clicked() {
                    self.screen = Screen::Search;
                    self.focus_search = true;
                }
                if widgets::secondary_button(ui, "Settings").clicked() {
                    self.screen = Screen::Settings;
                }
            });
        });
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    let mut out = String::new();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out
}

fn step(ui: &mut egui::Ui, number: &str, title: &str, body: &str) {
    ui.allocate_ui_with_layout(
        Vec2::new(250.0, 100.0),
        Layout::top_down(Align::Min),
        |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 11.0, theme::ACCENT_SOFT);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                number,
                egui::FontId::proportional(theme::FONT_SMALL),
                theme::ACCENT,
            );
            ui.add_space(4.0);
            ui.label(RichText::new(title).size(theme::FONT_BODY).strong());
            ui.add_space(2.0);
            ui.label(
                RichText::new(body)
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
            );
        },
    );
}
