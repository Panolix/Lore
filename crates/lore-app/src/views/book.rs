use std::path::Path;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use lore_core::{Book, Chunk, FigureRow, Stage, StageStatus};

use crate::app::{DetailAction, DetailTab, LoreApp};
use crate::images::ImageCache;
use crate::theme;
use crate::widgets::{self, badge, kind_style, pill, stage_colors, status_colors};

impl LoreApp {
    pub(crate) fn book_detail(&mut self, ui: &mut Ui, ctx: &egui::Context, book_id: i64) {
        let Some(book) = self.books.iter().find(|book| book.id == book_id).cloned() else {
            return;
        };
        let Some(mut detail) = self.detail.take() else {
            return;
        };
        if detail.book_id != book_id {
            self.detail = Some(detail);
            return;
        }

        let mut action = DetailAction::None;
        let mut copy: Option<String> = None;

        header(ui, &book, &mut detail, &mut action);
        ui.add_space(14.0);
        stage_strip(ui, &detail);
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            if widgets::tab(ui, "Text", None, detail.tab == DetailTab::Text).clicked() {
                detail.tab = DetailTab::Text;
            }
            if widgets::tab(
                ui,
                "Chunks",
                Some(detail.chunks.len()),
                detail.tab == DetailTab::Chunks,
            )
            .clicked()
            {
                detail.tab = DetailTab::Chunks;
            }
            if widgets::tab(
                ui,
                "Figures",
                Some(detail.figures.len()),
                detail.tab == DetailTab::Figures,
            )
            .clicked()
            {
                detail.tab = DetailTab::Figures;
            }
        });
        ui.add_space(8.0);

        match detail.tab {
            DetailTab::Text => text_tab(ui, &detail, &mut copy),
            DetailTab::Chunks => chunks_tab(ui, &mut detail, &mut copy),
            DetailTab::Figures => {
                figures_tab(ui, ctx, &self.vault, &mut self.images, &book, &mut detail)
            }
        }

        let saved = metadata_modal(self, ctx, &book, &mut detail);
        figure_modal(self, ctx, &book, &mut detail);

        if saved {
            self.reload();
            self.select(book.id);
            return;
        }

        if let Some(text) = copy {
            ctx.copy_text(text);
            self.set_toast("Copied to clipboard", false);
        }

        self.detail = Some(detail);

        match action {
            DetailAction::OpenFolder => crate::app::reveal(&self.vault.book_dir(&book.slug)),
            DetailAction::Delete => self.confirm_delete = Some(book.id),
            DetailAction::None => {}
        }
    }
}

fn header(ui: &mut Ui, book: &Book, detail: &mut crate::app::Detail, action: &mut DetailAction) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(52.0, 68.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(9), theme::PANEL_ELEVATED);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.0, theme::BORDER),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            book.title
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string(),
            FontId::proportional(22.0),
            theme::ACCENT,
        );

        ui.add_space(6.0);

        ui.vertical(|ui| {
            ui.label(RichText::new(&book.title).size(20.0).strong());
            ui.add_space(1.0);
            ui.label(
                RichText::new(book.meta_line())
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let (fg, bg) = status_colors(book.status);
                pill(ui, book.status.label(), fg, bg);
                let added: String = book.added_at.chars().take(10).collect();
                ui.label(
                    RichText::new(format!("added {added}"))
                        .size(9.5)
                        .color(theme::TEXT_SOFT),
                );
            });
        });

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("Delete").size(11.0).color(theme::RED))
                        .fill(Color32::TRANSPARENT),
                )
                .clicked()
            {
                *action = DetailAction::Delete;
            }
            if ui.button("Open folder").clicked() {
                *action = DetailAction::OpenFolder;
            }
            if ui.button("Edit").clicked() {
                detail.editing = true;
            }
        });
    });
}

fn stage_strip(ui: &mut Ui, detail: &crate::app::Detail) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (index, stage) in Stage::ALL.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.0);
                        ui.label(RichText::new("·").size(10.0).color(theme::BORDER_SOFT));
                        ui.add_space(4.0);
                    }

                    let status = detail
                        .stages
                        .iter()
                        .find(|run| run.stage == *stage)
                        .map(|run| run.status)
                        .unwrap_or(StageStatus::Pending);
                    let (fg, bg) = stage_colors(status);

                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(stage.label())
                                .size(9.5)
                                .color(theme::TEXT_SOFT),
                        );
                        ui.add_space(2.0);
                        pill(ui, status.as_str(), fg, bg);
                    });
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let message = Stage::ALL
                        .iter()
                        .rev()
                        .filter_map(|stage| detail.stages.iter().find(|run| run.stage == *stage))
                        .find_map(|run| run.message.clone())
                        .unwrap_or_default();
                    if !message.is_empty() {
                        ui.label(
                            RichText::new(widgets::truncate(&message, 52))
                                .size(9.5)
                                .color(theme::TEXT_SOFT),
                        );
                    }
                });
            });
        });
}

fn text_tab(ui: &mut Ui, detail: &crate::app::Detail, copy: &mut Option<String>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{} characters · showing first {}",
                detail.text_len,
                detail.preview.chars().count()
            ))
            .size(10.0)
            .color(theme::TEXT_SOFT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Copy text").clicked() {
                *copy = Some(detail.preview.clone());
            }
        });
    });

    ui.add_space(4.0);
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let max_height = (ui.available_height() - 8.0).max(180.0);
            ScrollArea::vertical()
                .id_salt("book-text")
                .auto_shrink([false, false])
                .max_height(max_height)
                .show(ui, |ui| {
                    ui.set_max_width(780.0);
                    if detail.preview.trim().is_empty() {
                        widgets::empty_state(
                            ui,
                            "No extracted text yet",
                            "Add the book again, or check the extraction log in Jobs.",
                        );
                    } else {
                        ui.add(egui::Label::new(
                            RichText::new(&detail.preview)
                                .monospace()
                                .size(10.5)
                                .color(theme::TEXT_MUTED),
                        ));
                    }
                });
        });
}

fn chunks_tab(ui: &mut Ui, detail: &mut crate::app::Detail, copy: &mut Option<String>) {
    if detail.chunks.is_empty() {
        widgets::empty_state(
            ui,
            "No chunks yet",
            "Chunking runs after extraction. Re-add the book to run the full pipeline.",
        );
        return;
    }

    if detail.selected_chunk.is_none() {
        detail.selected_chunk = Some(0);
    }
    let mut selected = detail.selected_chunk;
    let height = (ui.available_height() - 8.0).max(220.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(244.0, height),
            Layout::top_down(Align::Min),
            |ui| {
                ScrollArea::vertical()
                    .id_salt("chunk-list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (index, chunk) in detail.chunks.iter().enumerate() {
                            if chunk_row(ui, chunk, selected == Some(index)) {
                                selected = Some(index);
                            }
                        }
                    });
            },
        );

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), height),
            Layout::top_down(Align::Min),
            |ui| {
                if let Some(index) = selected {
                    if let Some(chunk) = detail.chunks.get(index) {
                        chunk_detail(ui, chunk, copy);
                    }
                }
            },
        );
    });

    detail.selected_chunk = selected;
}

fn chunk_row(ui: &mut Ui, chunk: &Chunk, selected: bool) -> bool {
    let (fg, bg) = kind_style(&chunk.kind);

    let response = egui::Frame::new()
        .fill(if selected {
            theme::ACCENT_FAINT
        } else {
            Color32::TRANSPARENT
        })
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                badge(ui, &chunk.kind, fg, bg);
                ui.label(
                    RichText::new(format!("p.{}", chunk.pages))
                        .size(9.0)
                        .color(theme::TEXT_SOFT),
                );
            });
            ui.add_space(3.0);
            ui.label(
                RichText::new(widgets::truncate(&chunk.text, 84))
                    .size(9.5)
                    .color(if selected {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_SOFT
                    }),
            );
        })
        .response;

    response.interact(Sense::click()).clicked()
}

fn chunk_detail(ui: &mut Ui, chunk: &Chunk, copy: &mut Option<String>) {
    let (fg, bg) = kind_style(&chunk.kind);

    ui.horizontal(|ui| {
        badge(ui, &chunk.kind, fg, bg);
        badge(
            ui,
            &format!("p. {}", chunk.pages),
            theme::TEXT_MUTED,
            theme::PANEL_ELEVATED,
        );
        badge(
            ui,
            &format!("~{} tok", chunk.tokens),
            theme::TEXT_MUTED,
            theme::PANEL_ELEVATED,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Copy").clicked() {
                *copy = Some(chunk.text.clone());
            }
        });
    });

    ui.add_space(6.0);
    if let Some(chapter) = &chunk.chapter {
        ui.label(
            RichText::new(widgets::truncate(chapter, 72))
                .size(10.0)
                .color(theme::TEXT_SOFT),
        );
    }
    if let Some(section) = &chunk.section {
        ui.label(
            RichText::new(widgets::truncate(section, 72))
                .size(13.0)
                .strong(),
        );
    }
    ui.add_space(8.0);

    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let max_height = (ui.available_height() - 96.0).max(140.0);
            ScrollArea::vertical()
                .id_salt("chunk-body")
                .auto_shrink([false, false])
                .max_height(max_height)
                .show(ui, |ui| {
                    ui.set_max_width(720.0);
                    ui.add(egui::Label::new(
                        RichText::new(&chunk.text).size(13.5).color(theme::TEXT),
                    ));
                });
        });

    ui.add_space(2.0);
    egui::CollapsingHeader::new(
        RichText::new("Provenance")
            .size(10.0)
            .color(theme::TEXT_SOFT),
    )
    .id_salt("chunk-provenance")
    .show(ui, |ui| {
        let payload = serde_json::json!({
            "chunk_id": chunk.chunk_id,
            "chapter": chunk.chapter,
            "section": chunk.section,
            "pages": chunk.pages,
            "kind": chunk.kind,
            "tokens": chunk.tokens,
        });
        ui.add(egui::Label::new(
            RichText::new(serde_json::to_string_pretty(&payload).unwrap_or_default())
                .monospace()
                .size(9.0)
                .color(theme::TEXT_SOFT),
        ));
    });
}

fn figures_tab(
    ui: &mut Ui,
    ctx: &egui::Context,
    vault: &lore_core::Vault,
    images: &mut ImageCache,
    book: &Book,
    detail: &mut crate::app::Detail,
) {
    if detail.figures.is_empty() {
        widgets::empty_state(
            ui,
            "No figures found",
            "Figures are cropped from embedded raster images. Vector diagrams are not captured yet.",
        );
        return;
    }

    let base = vault.book_dir(&book.slug);
    let mut open: Option<String> = None;

    ScrollArea::vertical()
        .id_salt("figure-grid")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for figure in &detail.figures {
                    let path = base.join(&figure.path);
                    if figure_card(ui, ctx, images, &path, figure) {
                        open = Some(figure.figure_id.clone());
                    }
                }
            });
        });

    if let Some(figure_id) = open {
        detail.open_figure = Some(figure_id);
    }
}

fn figure_card(
    ui: &mut Ui,
    ctx: &egui::Context,
    images: &mut ImageCache,
    path: &Path,
    figure: &FigureRow,
) -> bool {
    let texture = images.get(ctx, path, 420);
    let slot = Vec2::new(196.0, 108.0);

    let response = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(196.0);
            ui.vertical(|ui| {
                if let Some(texture) = texture {
                    let size = fit(texture.size_vec2(), slot);
                    let (rect, _) = ui.allocate_exact_size(slot, Sense::hover());
                    ui.put(
                        egui::Rect::from_center_size(rect.center(), size),
                        egui::Image::new(egui::load::SizedTexture::new(texture.id(), size)),
                    );
                } else {
                    let (rect, _) = ui.allocate_exact_size(slot, Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(6), theme::PANEL_ELEVATED);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "image missing",
                        FontId::proportional(9.5),
                        theme::TEXT_SOFT,
                    );
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "p.{} · {}×{}",
                        figure.page, figure.width, figure.height
                    ))
                    .size(9.0)
                    .color(theme::TEXT_SOFT),
                );
            });
        })
        .response;

    response.interact(Sense::click()).clicked()
}

fn fit(actual: Vec2, slot: Vec2) -> Vec2 {
    if actual.x <= 0.0 || actual.y <= 0.0 {
        return slot;
    }
    actual * (slot.x / actual.x).min(slot.y / actual.y)
}

fn metadata_modal(
    app: &mut LoreApp,
    ctx: &egui::Context,
    book: &Book,
    detail: &mut crate::app::Detail,
) -> bool {
    if !detail.editing {
        return false;
    }

    let mut open = true;
    let mut save = false;
    let mut cancel = false;

    egui::Window::new("Book metadata")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(360.0);
            egui::Grid::new("meta-grid")
                .num_columns(2)
                .spacing([10.0, 7.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Title").size(11.0).color(theme::TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.title).desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(RichText::new("Subject").size(11.0).color(theme::TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.subject)
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(RichText::new("Grade").size(11.0).color(theme::TEXT_MUTED));
                    ui.add(egui::TextEdit::singleline(&mut detail.grade).desired_width(60.0));
                    ui.end_row();

                    ui.label(
                        RichText::new("Language")
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(egui::TextEdit::singleline(&mut detail.language).desired_width(60.0));
                    ui.end_row();
                });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Save").size(12.0).color(Color32::WHITE))
                            .fill(theme::ACCENT),
                    )
                    .clicked()
                {
                    save = true;
                }
            });
        });

    if cancel {
        open = false;
    }

    if !open && !save {
        detail.editing = false;
        return false;
    }

    if save {
        let grade = detail.grade.trim().parse::<u8>().ok();
        match app.store.update_book_meta(
            book.id,
            detail.title.trim(),
            detail.subject.trim(),
            grade,
            detail.language.trim(),
        ) {
            Ok(()) => {
                app.set_toast("Metadata saved", false);
                return true;
            }
            Err(error) => app.set_toast(error.to_string(), true),
        }
    }

    false
}

fn figure_modal(
    app: &mut LoreApp,
    ctx: &egui::Context,
    book: &Book,
    detail: &mut crate::app::Detail,
) {
    let Some(figure_id) = detail.open_figure.clone() else {
        return;
    };
    let Some(figure) = detail
        .figures
        .iter()
        .find(|figure| figure.figure_id == figure_id)
        .cloned()
    else {
        detail.open_figure = None;
        return;
    };

    let path = app.vault.book_dir(&book.slug).join(&figure.path);
    let texture = app.images.get(ctx, &path, 1400);

    let mut open = true;
    egui::Window::new(&figure.figure_id)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(720.0)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            if let Some(texture) = texture {
                let size = texture.size_vec2();
                let scale = (ui.available_width() / size.x).min(1.0).max(0.2);
                ui.add(egui::Image::new(egui::load::SizedTexture::new(
                    texture.id(),
                    size * scale,
                )));
            } else {
                widgets::empty_state(ui, "Image missing", "The crop is not on disk.");
            }

            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "page {} · {}×{} px",
                    figure.page, figure.width, figure.height
                ))
                .size(10.0)
                .color(theme::TEXT_MUTED),
            );
            ui.add(egui::Label::new(
                RichText::new(&figure.path)
                    .monospace()
                    .size(9.5)
                    .color(theme::TEXT_SOFT),
            ));

            ui.add_space(6.0);
            match &figure.caption {
                Some(caption) => {
                    ui.label(RichText::new(caption).size(11.0));
                }
                None => {
                    ui.label(
                        RichText::new("No caption yet — figure description is a later stage.")
                            .size(10.0)
                            .color(theme::TEXT_SOFT),
                    );
                }
            }
        });

    if !open {
        detail.open_figure = None;
    }
}
