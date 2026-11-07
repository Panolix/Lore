use egui::{Align, Layout, RichText, ScrollArea, Sense, Vec2};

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
                    ui.label(RichText::new("Books").size(theme::FONT_H2).strong());
                    ui.label(
                        RichText::new(format!("{}", self.books.len()))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can_add = self.sidecar.available();
                        let response = ui.add_enabled(
                            can_add,
                            egui::Button::new(RichText::new("+").size(15.0))
                                .min_size(Vec2::new(32.0, 28.0)),
                        );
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
                        .hint_text("Filter books…")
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
                                        "No books yet"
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
        let stats = self.store.stats().unwrap_or_default();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Library").size(theme::FONT_DISPLAY).strong());
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Your teaching material, extracted, chunked and ready to cite.")
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
            });
        });

        ui.add_space(18.0);

        ui.horizontal_wrapped(|ui| {
            widgets::stat_card(
                ui,
                "Books",
                &stats.total.to_string(),
                &format!("{} ready", stats.ready),
                theme::TEXT,
            );
            widgets::stat_card(
                ui,
                "Chunks",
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

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("All books  ·  {}", self.books.len()))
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
                        egui::Button::new(RichText::new("Add book").size(13.0).color(if can_add {
                            theme::ON_ACCENT
                        } else {
                            theme::TEXT_SOFT
                        }))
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
                    "Chunk",
                    "Sections become 300–800 token passages that keep exercises intact.",
                );
                step(
                    ui,
                    "3",
                    "Cite",
                    "Every passage carries book, chapter and page for the agent.",
                );
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Open search").clicked() {
                    self.screen = Screen::Search;
                    self.focus_search = true;
                }
                if ui.button("Run a job").clicked() {
                    self.screen = Screen::Jobs;
                }
                if ui.button("Settings").clicked() {
                    self.screen = Screen::Settings;
                }
            });
        });
    }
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
