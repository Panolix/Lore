use egui::{Align, Layout, RichText, ScrollArea, Sense, Stroke, Vec2};

use crate::app::{LoreApp, Screen, SortBy};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn library_view(&mut self, ctx: &egui::Context) {
        // The sidebar is a book switcher for the detail view. On the overview
        // the table is the only list, so the whole width goes to it.
        if self.selected.is_some() {
            self.library_sidebar(ctx);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                if let Some(id) = self.selected {
                    self.book_detail(ui, ctx, id);
                } else {
                    self.library_overview(ui);
                }
            });
    }

    fn library_sidebar(&mut self, ctx: &egui::Context) {
        let mut add = false;
        let mut clicked = None;

        egui::SidePanel::left("books")
            .exact_width(300.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_APP)
                    .inner_margin(egui::Margin::symmetric(12, 16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Materials").size(theme::FONT_H2).strong());
                    ui.label(
                        RichText::new(format!("{}", self.books.len()))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can_add = self.sidecar.available();
                        let response = ui.add_enabled(can_add, {
                            let mut button = egui::Button::new(
                                RichText::new("+")
                                    .size(theme::FONT_SMALL)
                                    .color(theme::TEXT),
                            )
                            .min_size(Vec2::new(32.0, 28.0));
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

                ui.add_space(10.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter materials…")
                        .desired_width(f32::INFINITY)
                        .margin(Vec2::new(9.0, 7.0)),
                );
                ui.add_space(10.0);

                let needle = self.filter.trim().to_lowercase();
                let visible: Vec<i64> = self
                    .books
                    .iter()
                    .filter(|book| {
                        needle.is_empty()
                            || book.title.to_lowercase().contains(&needle)
                            || book.subject.to_lowercase().contains(&needle)
                            || book.slug.contains(&needle)
                    })
                    .map(|book| book.id)
                    .collect();

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if visible.is_empty() {
                            ui.add_space(24.0);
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
                            return;
                        }

                        for id in &visible {
                            let Some(book) = self.books.iter().find(|book| book.id == *id) else {
                                continue;
                            };
                            if widgets::book_row(ui, book, self.selected == Some(*id)).clicked() {
                                clicked = Some(*id);
                            }
                        }
                    });
            });

        if add {
            self.add_book_dialog();
        }
        if let Some(id) = clicked {
            self.select(id);
        }
    }

    fn library_overview(&mut self, ui: &mut egui::Ui) {
        let stats = self.stats.clone();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Library").size(theme::FONT_DISPLAY).strong());
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Your teaching material, extracted, indexed and ready to cite.")
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
            });
        });

        ui.add_space(18.0);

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
            widgets::stat_card(
                ui,
                "Needs attention",
                &stats.failed.to_string(),
                if stats.failed > 0 {
                    "open Jobs"
                } else {
                    "all clear"
                },
                if stats.failed > 0 {
                    theme::RED
                } else {
                    theme::GREEN
                },
            );
        });

        ui.add_space(22.0);

        if self.books.is_empty() {
            self.empty_library(ui);
            return;
        }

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

        if !areas.is_empty() {
            widgets::section_label(ui, "Areas");
            ui.horizontal_wrapped(|ui| {
                for (subject, grade, count) in &areas {
                    let title = if subject.is_empty() {
                        "Uncategorised".to_string()
                    } else {
                        capitalize(subject)
                    };
                    let materials = if *count == 1 { "material" } else { "materials" };
                    let subtitle = match grade {
                        Some(grade) => format!("Grade {grade} · {count} {materials}"),
                        None => format!("{count} {materials}"),
                    };
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .corner_radius(10)
                        .inner_margin(egui::Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&title).size(theme::FONT_SMALL).strong(),
                                    );
                                    ui.label(
                                        RichText::new(&subtitle)
                                            .size(theme::FONT_MICRO)
                                            .color(theme::TEXT_SOFT),
                                    );
                                });
                                ui.add_space(6.0);
                                if ui.button("Upload").clicked() {
                                    self.upload_subject = subject.clone();
                                    self.upload_grade =
                                        grade.map(|grade| grade.to_string()).unwrap_or_default();
                                    self.upload_title.clear();
                                    self.upload_open = true;
                                }
                            });
                        });
                }
            });
            ui.add_space(18.0);
        }

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("All materials  ·  {}", self.books.len()))
                    .size(theme::FONT_H2)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("sort-books")
                    .selected_text(RichText::new(self.sort_by.label()).size(theme::FONT_SMALL))
                    .show_ui(ui, |ui| {
                        for sort in [SortBy::Recent, SortBy::Title, SortBy::Subject] {
                            ui.selectable_value(&mut self.sort_by, sort, sort.label());
                        }
                    });
                ui.label(
                    RichText::new("Sort")
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                );
            });
        });

        ui.add_space(6.0);
        widgets::table_header(ui);

        let mut books = self.books.clone();
        match self.sort_by {
            SortBy::Recent => {}
            SortBy::Title => books.sort_by_key(|book| book.title.to_lowercase()),
            SortBy::Subject => books.sort_by(|a, b| {
                a.subject
                    .to_lowercase()
                    .cmp(&b.subject.to_lowercase())
                    .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            }),
        }

        let mut clicked = None;

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut current_subject: Option<String> = None;

                for book in &books {
                    if self.sort_by == SortBy::Subject {
                        let subject = if book.subject.is_empty() {
                            "Unfiled".to_string()
                        } else {
                            book.subject.clone()
                        };
                        if current_subject.as_deref() != Some(subject.as_str()) {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(subject.to_uppercase())
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_SOFT),
                            );
                            current_subject = Some(subject);
                        }
                    }

                    if widgets::library_row(ui, book, self.selected == Some(book.id)).clicked() {
                        clicked = Some(book.id);
                    }
                }
            });

        if let Some(id) = clicked {
            self.select(id);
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

        ui.add_space(18.0);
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
            ui.add_space(10.0);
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
        Vec2::new(270.0, 108.0),
        Layout::top_down(Align::Min),
        |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 12.0, theme::ACCENT_SOFT);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                number,
                egui::FontId::proportional(theme::FONT_SMALL),
                theme::ACCENT,
            );
            ui.add_space(5.0);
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
