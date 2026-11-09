use egui::{Align, Layout, RichText, ScrollArea, Vec2};

use crate::app::{LoreApp, SortBy};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn library_view(&mut self, ctx: &egui::Context) {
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
                if let Some(id) = self.selected {
                    widgets::content(ui, |ui| self.book_detail(ui, ctx, id));
                } else {
                    widgets::content(ui, |ui| self.library_home(ui));
                }
            });
    }

    fn library_home(&mut self, ui: &mut egui::Ui) {
        let mut add = false;
        let mut export = false;
        let mut open = None;

        let stats = self.stats.clone();
        let subtitle = format!(
            "{} · {} · {}",
            crate::app::plural(stats.total, "material"),
            crate::app::plural(stats.chunks, "passage"),
            crate::app::plural(stats.figures, "figure"),
        );

        widgets::page_header(ui, "Library", Some(&subtitle), |ui| {
            if widgets::primary_button(ui, "Add material").clicked() {
                add = true;
            }
            if widgets::secondary_button(ui, "Export").clicked() {
                export = true;
            }
        });

        ui.add_space(theme::SPACE_XL);

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Search materials")
                    .desired_width(280.0)
                    .margin(Vec2::new(10.0, 7.0)),
            );

            let needle = self.filter.trim().to_lowercase();
            let total = self.books.len();
            let matching = self
                .books
                .iter()
                .filter(|book| {
                    needle.is_empty()
                        || book.title.to_lowercase().contains(&needle)
                        || book.subject.to_lowercase().contains(&needle)
                        || book.slug.contains(&needle)
                })
                .count();

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Sort belongs with the list, not with the page actions.
                egui::ComboBox::from_id_salt("sort-books")
                    .selected_text(RichText::new(self.sort_by.label()).size(theme::FONT_SMALL))
                    .show_ui(ui, |ui| {
                        for sort in [SortBy::Recent, SortBy::Title, SortBy::Subject] {
                            ui.selectable_value(&mut self.sort_by, sort, sort.label());
                        }
                    });
                if !needle.is_empty() {
                    ui.label(
                        RichText::new(format!("{matching} of {total}"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                }
            });
        });

        ui.add_space(theme::SPACE_LG);

        if self.books.is_empty() {
            self.empty_library(ui, &mut add);
        } else {
            let needle = self.filter.trim().to_lowercase();
            let mut visible: Vec<_> = self
                .books
                .iter()
                .filter(|book| {
                    needle.is_empty()
                        || book.title.to_lowercase().contains(&needle)
                        || book.subject.to_lowercase().contains(&needle)
                        || book.slug.contains(&needle)
                })
                .cloned()
                .collect();
            match self.sort_by {
                SortBy::Recent => {}
                SortBy::Title => visible.sort_by_key(|book| book.title.to_lowercase()),
                SortBy::Subject => visible.sort_by(|a, b| {
                    a.subject
                        .to_lowercase()
                        .cmp(&b.subject.to_lowercase())
                        .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                }),
            }

            if visible.is_empty() {
                ui.add_space(theme::SPACE_XL);
                ui.label(
                    RichText::new("No materials match that search.")
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
            } else {
                ScrollArea::vertical()
                    .id_salt("library-grid")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let gap = theme::SPACE_MD;
                        let columns = if ui.available_width() >= 780.0 { 2 } else { 1 };
                        let column_width =
                            (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;

                        for chunk in visible.chunks(columns) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for book in chunk {
                                    let response = ui
                                        .allocate_ui_with_layout(
                                            Vec2::new(column_width, 76.0),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                ui.set_width(column_width);
                                                widgets::book_card(ui, book, false)
                                            },
                                        )
                                        .inner;
                                    if response.clicked() {
                                        open = Some(book.id);
                                    }
                                }
                            });
                            ui.add_space(gap);
                        }
                    });
            }
        }

        if add {
            self.add_book_dialog();
        }
        if export {
            self.export_open = true;
        }
        if let Some(id) = open {
            self.select(id);
        }
    }

    fn empty_library(&mut self, ui: &mut egui::Ui, add: &mut bool) {
        ui.add_space(theme::SPACE_XXL);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Nothing in the library yet").size(theme::FONT_TITLE));
            ui.add_space(theme::SPACE_SM);
            ui.label(
                RichText::new(
                    "Drop PDF, Word, PowerPoint or image files here, or add one file. Lore extracts text, \
                     figures and headings locally — nothing leaves the machine.",
                )
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(theme::SPACE_LG);
            if widgets::primary_button(ui, "Add material").clicked() {
                *add = true;
            }
        });
    }
}
