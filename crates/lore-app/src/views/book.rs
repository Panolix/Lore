use std::collections::{HashMap, HashSet};
use std::path::Path;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use lore_core::{
    Book, Chunk, CorrectionOp, FigureRow, Stage, StageStatus, Vault, apply_corrections,
    load_corrections, new_correction, read_blocks, read_summaries, upsert_correction,
    write_corrections,
};

use crate::app::{BlockAction, BlockRow, DetailAction, DetailTab, LoreApp};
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
        let mut block_action = BlockAction::None;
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
                "Blocks",
                detail.blocks.as_ref().map(|blocks| blocks.len()),
                detail.tab == DetailTab::Blocks,
            )
            .clicked()
            {
                detail.tab = DetailTab::Blocks;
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
            if widgets::tab(
                ui,
                "Summaries",
                Some(detail.summaries.len()),
                detail.tab == DetailTab::Summaries,
            )
            .clicked()
            {
                detail.tab = DetailTab::Summaries;
            }
        });
        ui.add_space(8.0);

        match detail.tab {
            DetailTab::Text => text_tab(ui, &detail, &mut copy),
            DetailTab::Chunks => chunks_tab(ui, &mut detail, &mut copy),
            DetailTab::Blocks => blocks_tab(ui, &self.vault, &book, &mut detail, &mut block_action),
            DetailTab::Figures => {
                figures_tab(ui, ctx, &self.vault, &mut self.images, &book, &mut detail)
            }
            DetailTab::Summaries => summaries_tab(ui, &mut detail),
        }

        if let Some(force) = detail.request_caption.take() {
            self.start_caption(book.clone(), force);
        }
        if let Some(force) = detail.request_summaries.take() {
            self.start_summaries(book.clone(), force);
        }
        if let Some(id) = detail.summary_approve.take() {
            match self.review_summary(&book, &mut detail, &id, None) {
                Ok(()) => self.set_toast("Summary approved", false),
                Err(error) => self.set_toast(error, true),
            }
        }
        if let Some(id) = detail.summary_save.take() {
            let text = detail.summary_draft.trim().to_string();
            if text.is_empty() {
                self.set_toast("Summary cannot be empty", true);
            } else {
                match self.review_summary(&book, &mut detail, &id, Some(&text)) {
                    Ok(()) => {
                        detail.summary_editing = None;
                        self.set_toast("Summary saved", false);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
        }
        if let Some(id) = detail.summary_restore.take() {
            match self.restore_summary_file(&book, &id) {
                Ok(()) => {
                    if let Some(row) = detail.summaries.iter_mut().find(|row| row.id == id)
                        && let Some(draft) = row.ai_draft.take()
                    {
                        row.text = draft;
                        row.reviewed = false;
                    }
                    self.set_toast("AI draft restored", false);
                }
                Err(error) => self.set_toast(error, true),
            }
        }
        if let Some((id, index)) = detail.summary_restore_revision.take() {
            match self.restore_summary_revision(&book, &id, index) {
                Ok(()) => {
                    if let Ok(rows) =
                        read_summaries(&self.vault.book_dir(&book.slug).join("summaries.json"))
                        && let Some(saved) = rows.iter().find(|row| row.id == id)
                        && let Some(row) = detail.summaries.iter_mut().find(|row| row.id == id)
                    {
                        row.text = saved.text.clone();
                        row.ai_draft = saved.ai_draft.clone();
                        row.revisions = saved.revisions.clone();
                        row.reviewed = saved.reviewed;
                        row.ai_generated = saved.ai_generated;
                    }
                    self.set_toast("Revision restored", false);
                }
                Err(error) => self.set_toast(error, true),
            }
        }

        if !matches!(block_action, BlockAction::None) {
            match apply_block_action(self, &book, &mut detail, block_action) {
                Ok(message) => self.set_toast(message, false),
                Err(error) => self.set_toast(error, true),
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
            DetailAction::Back => {
                self.selected = None;
                self.detail = None;
            }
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
            Stroke::new(1.0_f32, theme::BORDER),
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
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let (fg, bg) = status_colors(book.status);
                pill(ui, book.status.label(), fg, bg);
                let added: String = book.added_at.chars().take(10).collect();
                ui.label(
                    RichText::new(format!("added {added}"))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
            });
        });

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Delete")
                            .size(theme::FONT_CAPTION)
                            .color(theme::RED),
                    )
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
            if ui.button("← All books").clicked() {
                *action = DetailAction::Back;
            }
        });
    });
}

fn sync_figure(detail: &mut crate::app::Detail, app: &LoreApp, book: &Book, figure_id: &str) {
    let path = app.vault.book_dir(&book.slug).join("figures.json");
    let Ok(figures) = lore_core::read_figures(&path) else {
        return;
    };
    let Some(saved) = figures.iter().find(|figure| figure.figure_id == figure_id) else {
        return;
    };
    if let Some(row) = detail
        .figures
        .iter_mut()
        .find(|row| row.figure_id == figure_id)
    {
        row.caption = saved.caption.clone();
        row.ai_draft = saved.ai_draft.clone();
        row.revisions = saved.revisions.clone();
        row.reviewed = saved.reviewed;
        row.ai_generated = saved.ai_generated;
    }
}

fn stage_strip(ui: &mut Ui, detail: &crate::app::Detail) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (index, stage) in Stage::ALL.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("·")
                                .size(theme::FONT_CAPTION)
                                .color(theme::BORDER_SOFT),
                        );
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
                                .size(theme::FONT_MICRO)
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
                                .size(theme::FONT_MICRO)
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
            .size(theme::FONT_CAPTION)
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
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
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
                                .size(theme::FONT_BODY - 0.5)
                                .line_height(Some((theme::FONT_BODY - 0.5) * 1.5))
                                .color(theme::TEXT),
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
                if let Some(index) = selected
                    && let Some(chunk) = detail.chunks.get(index)
                {
                    chunk_detail(ui, chunk, copy);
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
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
            });
            ui.add_space(3.0);
            ui.label(
                RichText::new(widgets::truncate(&chunk.text, 84))
                    .size(theme::FONT_MICRO)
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
                .size(theme::FONT_CAPTION)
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
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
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
            .size(theme::FONT_CAPTION)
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
                .size(theme::FONT_MICRO)
                .color(theme::TEXT_SOFT),
        ));
    });
}

fn summaries_tab(ui: &mut Ui, detail: &mut crate::app::Detail) {
    let has_summaries = !detail.summaries.is_empty();
    ui.horizontal(|ui| {
        let label = if has_summaries {
            "Regenerate summaries"
        } else {
            "Write summaries"
        };
        if ui.button(label).clicked() {
            detail.request_summaries = Some(has_summaries);
        }
        ui.label(
            RichText::new("Runs the local summarizer in the background.")
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        );
    });
    ui.add_space(8.0);

    if detail.summaries.is_empty() {
        widgets::empty_state(
            ui,
            "No summaries yet",
            "Write chapter and section summaries with the button above.",
        );
        return;
    }

    let chapters: Vec<lore_core::SummaryRow> = detail
        .summaries
        .iter()
        .filter(|row| row.level == "chapter")
        .cloned()
        .collect();
    let sections: Vec<lore_core::SummaryRow> = detail
        .summaries
        .iter()
        .filter(|row| row.level == "section")
        .cloned()
        .collect();

    ScrollArea::vertical()
        .id_salt("summary-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for chapter in &chapters {
                summary_card(ui, detail, chapter);
                let children: Vec<&lore_core::SummaryRow> = sections
                    .iter()
                    .filter(|row| row.parent.as_deref() == Some(chapter.id.as_str()))
                    .collect();
                let duplicate =
                    children.len() == 1 && children[0].text.trim() == chapter.text.trim();
                if !duplicate {
                    for section in children {
                        summary_card(ui, detail, section);
                    }
                }
                ui.add_space(10.0);
            }

            for section in sections.iter().filter(|row| row.parent.is_none()) {
                summary_card(ui, detail, section);
            }
        });
}

fn summary_card(ui: &mut Ui, detail: &mut crate::app::Detail, row: &lore_core::SummaryRow) {
    let chapter = row.level == "chapter";
    let title_size = if chapter { 14.0 } else { 12.5 };
    let text_size = if chapter {
        theme::FONT_BODY
    } else {
        theme::FONT_SMALL
    };

    egui::Frame::new()
        .fill(if chapter {
            theme::PANEL
        } else {
            theme::PANEL_ELEVATED
        })
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if chapter { "CHAPTER" } else { "SECTION" })
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
                ui.label(
                    RichText::new(&row.title)
                        .size(title_size)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if row.ai_generated {
                        ui.label(
                            RichText::new(if row.reviewed {
                                "AI · reviewed"
                            } else {
                                "AI · review"
                            })
                            .size(theme::FONT_MICRO)
                            .color(if row.reviewed {
                                theme::GREEN
                            } else {
                                theme::TEXT_SOFT
                            }),
                        );
                    }
                    if !row.pages.is_empty() {
                        ui.label(
                            RichText::new(format!("p. {}", row.pages))
                                .size(theme::FONT_MICRO)
                                .color(theme::TEXT_MUTED),
                        );
                    }
                });
            });
            ui.add_space(5.0);
            if detail.summary_editing.as_deref() == Some(row.id.as_str()) {
                ui.add(
                    egui::TextEdit::multiline(&mut detail.summary_draft)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        detail.summary_save = Some(row.id.clone());
                    }
                    if ui.button("Cancel").clicked() {
                        detail.summary_editing = None;
                    }
                });
            } else {
                ui.label(
                    RichText::new(&row.text)
                        .size(text_size)
                        .line_height(Some(text_size * 1.45))
                        .color(theme::TEXT),
                );
                if let Some(draft) = &row.ai_draft
                    && draft != &row.text
                {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("AI draft: {draft}"))
                            .size(theme::FONT_CAPTION)
                            .line_height(Some(theme::FONT_CAPTION * 1.4))
                            .color(theme::TEXT_SOFT),
                    );
                }
                ui.horizontal(|ui| {
                    if !row.reviewed && ui.button("Approve").clicked() {
                        detail.summary_approve = Some(row.id.clone());
                    }
                    if ui.button("Edit").clicked() {
                        detail.summary_editing = Some(row.id.clone());
                        detail.summary_draft = row.text.clone();
                    }
                    if row.ai_draft.is_some() && ui.button("Restore AI draft").clicked() {
                        detail.summary_restore = Some(row.id.clone());
                    }
                });
                if !row.revisions.is_empty() {
                    egui::CollapsingHeader::new(format!("History ({})", row.revisions.len()))
                        .id_salt(("summary-history", &row.id))
                        .show(ui, |ui| {
                            for (index, revision) in row.revisions.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {}",
                                            revision.at.chars().take(16).collect::<String>(),
                                            if revision.ai_generated { "AI" } else { "edit" }
                                        ))
                                        .size(theme::FONT_MICRO)
                                        .color(theme::TEXT_SOFT),
                                    );
                                    if ui.button("Restore").clicked() {
                                        detail.summary_restore_revision =
                                            Some((row.id.clone(), index));
                                    }
                                });
                                ui.label(
                                    RichText::new(&revision.text)
                                        .size(theme::FONT_CAPTION)
                                        .line_height(Some(theme::FONT_CAPTION * 1.4))
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                        });
                }
            }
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

    let any_missing = detail.figures.iter().any(|figure| figure.caption.is_none());
    ui.horizontal(|ui| {
        let label = if any_missing {
            "Describe figures"
        } else {
            "Regenerate descriptions"
        };
        if ui.button(label).clicked() {
            detail.request_caption = Some(!any_missing);
        }
        ui.label(
            RichText::new("Runs the captioning model in the background.")
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        );
    });
    ui.add_space(8.0);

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
        detail.figure_editing = false;
        detail.figure_draft.clear();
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
    let slot = Vec2::new(240.0, 128.0);

    let response = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(240.0);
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
                        FontId::proportional(theme::FONT_MICRO),
                        theme::TEXT_SOFT,
                    );
                }

                ui.add_space(4.0);
                if let Some(caption) = &figure.caption {
                    let prefix = if figure.ai_generated {
                        if figure.reviewed {
                            "AI · reviewed · "
                        } else {
                            "AI · "
                        }
                    } else {
                        ""
                    };
                    ui.label(
                        RichText::new(format!("{prefix}{}", widgets::truncate(caption, 92)))
                            .size(theme::FONT_MICRO)
                            .color(if figure.ai_generated {
                                theme::TEXT_MUTED
                            } else {
                                theme::TEXT_SOFT
                            }),
                    );
                    ui.add_space(2.0);
                }
                ui.label(
                    RichText::new(format!(
                        "p.{} · {}×{}",
                        figure.page, figure.width, figure.height
                    ))
                    .size(theme::FONT_MICRO)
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

fn blocks_tab(
    ui: &mut Ui,
    vault: &Vault,
    book: &Book,
    detail: &mut crate::app::Detail,
    action: &mut BlockAction,
) {
    if detail.blocks.is_none() {
        detail.blocks = load_block_rows(vault, &book.slug);
        detail.selected_block = None;
    }

    let Some(rows) = detail.blocks.take() else {
        widgets::empty_state(
            ui,
            "No blocks available",
            "This book was extracted before blocks.jsonl existed. Re-add it to enable block editing.",
        );
        return;
    };

    if rows.is_empty() {
        widgets::empty_state(ui, "No blocks", "The extraction produced no text blocks.");
        detail.blocks = Some(rows);
        return;
    }

    if detail.selected_block.is_none() {
        detail.selected_block = Some(0);
        detail.block_draft = rows[0].text.clone();
    }

    let mut selected = detail.selected_block;
    let height = (ui.available_height() - 8.0).max(220.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(300.0, height),
            Layout::top_down(Align::Min),
            |ui| {
                ScrollArea::vertical()
                    .id_salt("block-list")
                    .auto_shrink([false, false])
                    .show_rows(ui, 56.0, rows.len(), |ui, range| {
                        for index in range {
                            let row = &rows[index];
                            let response = egui::Frame::new()
                                .fill(if selected == Some(index) {
                                    theme::ACCENT_FAINT
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(8)
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("p{}", row.page))
                                                .size(theme::FONT_MICRO)
                                                .color(theme::TEXT_SOFT),
                                        );
                                        let (fg, bg) = if row.heading {
                                            (
                                                theme::PURPLE,
                                                Color32::from_rgba_unmultiplied(
                                                    0x8b, 0x5c, 0xf6, 0x26,
                                                ),
                                            )
                                        } else {
                                            (theme::TEXT_MUTED, theme::PANEL_ELEVATED)
                                        };
                                        badge(
                                            ui,
                                            &if row.heading {
                                                format!("h{}", row.level.max(1))
                                            } else {
                                                "text".to_string()
                                            },
                                            fg,
                                            bg,
                                        );
                                        if row.corrected {
                                            badge(
                                                ui,
                                                "edited",
                                                theme::GREEN,
                                                Color32::from_rgba_unmultiplied(
                                                    0x22, 0xc5, 0x5e, 0x20,
                                                ),
                                            );
                                        }
                                    });
                                    ui.label(
                                        RichText::new(widgets::truncate(
                                            &row.text.replace('\n', " "),
                                            62,
                                        ))
                                        .size(theme::FONT_CAPTION)
                                        .color(theme::TEXT_MUTED),
                                    );
                                })
                                .response;

                            if response.interact(Sense::click()).clicked() {
                                selected = Some(index);
                                detail.selected_block = Some(index);
                                detail.block_draft = rows[index].text.clone();
                            }
                        }
                    });
            },
        );

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), height),
            Layout::top_down(Align::Min),
            |ui| {
                let Some(index) = selected else {
                    widgets::empty_state(
                        ui,
                        "Select a block",
                        "Blocks are the source text before chunking.",
                    );
                    return;
                };
                let Some(row) = rows.get(index) else {
                    return;
                };

                ui.horizontal(|ui| {
                    let (fg, bg) = if row.heading {
                        (
                            theme::PURPLE,
                            Color32::from_rgba_unmultiplied(0x8b, 0x5c, 0xf6, 0x26),
                        )
                    } else {
                        (theme::TEXT_MUTED, theme::PANEL_ELEVATED)
                    };
                    badge(
                        ui,
                        &if row.heading {
                            format!("h{}", row.level.max(1))
                        } else {
                            "text".to_string()
                        },
                        fg,
                        bg,
                    );
                    ui.label(
                        RichText::new(&row.block_id)
                            .monospace()
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.label(
                        RichText::new(format!("page {}", row.page))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                    if row.corrected {
                        badge(
                            ui,
                            "corrected",
                            theme::GREEN,
                            Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x20),
                        );
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Saving writes corrections.jsonl and re-chunks this book. The source PDF is untouched.",
                    )
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
                );
                ui.add_space(6.0);

                ui.add(
                    egui::TextEdit::multiline(&mut detail.block_draft)
                        .desired_rows(12)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace),
                );

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Save correction").color(theme::ON_ACCENT),
                            )
                            .fill(theme::ACCENT),
                        )
                        .clicked()
                    {
                        *action = BlockAction::Save {
                            block_id: row.block_id.clone(),
                            text: detail.block_draft.trim().to_string(),
                        };
                    }
                    if ui.button("Delete block").clicked() {
                        *action = BlockAction::Delete {
                            block_id: row.block_id.clone(),
                        };
                    }
                    if row.corrected && ui.button("Restore").clicked() {
                        *action = BlockAction::Restore {
                            block_id: row.block_id.clone(),
                        };
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Clear all corrections").clicked() {
                            *action = BlockAction::Clear;
                        }
                    });
                });
            },
        );
    });

    detail.selected_block = selected;
    detail.blocks = Some(rows);
}

fn load_block_rows(vault: &Vault, slug: &str) -> Option<Vec<BlockRow>> {
    let book_dir = vault.book_dir(slug);
    let mut pages = read_blocks(&book_dir.join("blocks.jsonl")).ok()?;
    let corrections = load_corrections(&book_dir.join("corrections.jsonl")).unwrap_or_default();

    let corrected: HashSet<String> = corrections
        .iter()
        .map(|correction| correction.block_id.clone())
        .collect();
    let originals: HashMap<String, String> = pages
        .iter()
        .flat_map(|page| page.blocks.iter())
        .filter_map(|block| block.block_id.clone().map(|id| (id, block.text.clone())))
        .collect();

    apply_corrections(&mut pages, &corrections);

    let mut rows = Vec::new();
    for page in pages {
        let page_number = page.page;
        for block in page.blocks {
            let Some(block_id) = block.block_id else {
                continue;
            };
            rows.push(BlockRow {
                block_id: block_id.clone(),
                page: page_number,
                heading: block.heading,
                level: block.level,
                text: block.text.clone(),
                original: originals
                    .get(&block_id)
                    .cloned()
                    .unwrap_or_else(|| block.text.clone()),
                corrected: corrected.contains(&block_id),
            });
        }
    }

    Some(rows)
}

fn apply_block_action(
    app: &mut LoreApp,
    book: &Book,
    detail: &mut crate::app::Detail,
    action: BlockAction,
) -> Result<String, String> {
    let book_dir = app.vault.book_dir(&book.slug);
    let corrections_path = book_dir.join("corrections.jsonl");

    let keep_id = match &action {
        BlockAction::Save { block_id, .. }
        | BlockAction::Delete { block_id }
        | BlockAction::Restore { block_id } => Some(block_id.clone()),
        BlockAction::Clear | BlockAction::None => None,
    };

    match action {
        BlockAction::None => return Ok(String::new()),

        BlockAction::Save { block_id, text } => {
            if text.trim().is_empty() {
                return Err("text cannot be empty; use Delete block instead".to_string());
            }
            let original = detail
                .blocks
                .as_ref()
                .and_then(|rows| rows.iter().find(|row| row.block_id == block_id))
                .map(|row| row.original.clone())
                .ok_or_else(|| "block not found".to_string())?;

            let correction = new_correction(
                block_id,
                &original,
                CorrectionOp::EditText,
                Some(text),
                None,
            );
            upsert_correction(&corrections_path, correction).map_err(|error| error.to_string())?;
        }

        BlockAction::Delete { block_id } => {
            let original = detail
                .blocks
                .as_ref()
                .and_then(|rows| rows.iter().find(|row| row.block_id == block_id))
                .map(|row| row.original.clone())
                .ok_or_else(|| "block not found".to_string())?;

            let correction = new_correction(block_id, &original, CorrectionOp::Delete, None, None);
            upsert_correction(&corrections_path, correction).map_err(|error| error.to_string())?;
        }

        BlockAction::Restore { block_id } => {
            let mut corrections =
                load_corrections(&corrections_path).map_err(|error| error.to_string())?;
            corrections.retain(|correction| correction.block_id != block_id);
            write_corrections(&corrections_path, &corrections)
                .map_err(|error| error.to_string())?;
        }

        BlockAction::Clear => {
            if corrections_path.is_file() {
                std::fs::remove_file(&corrections_path).map_err(|error| error.to_string())?;
            }
        }
    }

    let chunks = lore_extract::rechunk(&app.vault, &app.store, book.id)
        .map_err(|error| error.to_string())?;
    app.reload();

    detail.blocks = load_block_rows(&app.vault, &book.slug);
    detail.selected_block = detail.blocks.as_ref().and_then(|rows| {
        keep_id
            .as_ref()
            .and_then(|id| rows.iter().position(|row| &row.block_id == id))
            .or_else(|| (!rows.is_empty()).then_some(0))
    });

    if let Some(index) = detail.selected_block {
        if let Some(row) = detail.blocks.as_ref().and_then(|rows| rows.get(index)) {
            detail.block_draft = row.text.clone();
        }
    } else {
        detail.block_draft.clear();
    }

    Ok(format!("Corrections applied · {chunks} chunks"))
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
                    ui.label(
                        RichText::new("Title")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.title).desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new("Subject")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.subject)
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new("Grade")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(egui::TextEdit::singleline(&mut detail.grade).desired_width(60.0));
                    ui.end_row();

                    ui.label(
                        RichText::new("Language")
                            .size(theme::FONT_CAPTION)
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
                        egui::Button::new(RichText::new("Save").size(12.0).color(theme::ON_ACCENT))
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
    let mut approve = false;
    let mut start_edit = false;
    let mut save = false;
    let mut cancel = false;
    let mut restore = false;
    let mut restore_revision: Option<usize> = None;

    egui::Window::new(&figure.figure_id)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(720.0)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            if let Some(texture) = texture {
                let size = texture.size_vec2();
                let scale = (ui.available_width() / size.x).clamp(0.2, 1.0);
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
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
            );
            ui.add(egui::Label::new(
                RichText::new(&figure.path)
                    .monospace()
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
            ));

            ui.add_space(6.0);
            match &figure.caption {
                Some(caption) => {
                    if figure.ai_generated {
                        ui.label(
                            RichText::new(if figure.reviewed {
                                "AI description · reviewed"
                            } else {
                                "AI description · needs review"
                            })
                            .size(theme::FONT_MICRO)
                            .color(if figure.reviewed {
                                theme::GREEN
                            } else {
                                theme::TEXT_SOFT
                            }),
                        );
                    }

                    if detail.figure_editing {
                        ui.add(
                            egui::TextEdit::multiline(&mut detail.figure_draft)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY),
                        );
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() {
                                save = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    } else {
                        ui.label(
                            RichText::new(caption)
                                .size(theme::FONT_CAPTION)
                                .line_height(Some(theme::FONT_CAPTION * 1.45)),
                        );
                        if let Some(draft) = &figure.ai_draft
                            && figure.caption.as_deref() != Some(draft.as_str())
                        {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("AI draft: {draft}"))
                                    .size(theme::FONT_CAPTION)
                                    .line_height(Some(theme::FONT_CAPTION * 1.4))
                                    .color(theme::TEXT_SOFT),
                            );
                        }
                        ui.horizontal(|ui| {
                            if !figure.reviewed && ui.button("Approve").clicked() {
                                approve = true;
                            }
                            if ui.button("Edit").clicked() {
                                start_edit = true;
                            }
                            if figure.ai_draft.is_some() && ui.button("Restore AI draft").clicked()
                            {
                                restore = true;
                            }
                        });
                        if !figure.revisions.is_empty() {
                            egui::CollapsingHeader::new(format!(
                                "History ({})",
                                figure.revisions.len()
                            ))
                            .id_salt(("figure-history", &figure.figure_id))
                            .show(ui, |ui| {
                                for (index, revision) in figure.revisions.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {}",
                                                revision.at.chars().take(16).collect::<String>(),
                                                if revision.ai_generated { "AI" } else { "edit" }
                                            ))
                                            .size(theme::FONT_MICRO)
                                            .color(theme::TEXT_SOFT),
                                        );
                                        if ui.button("Restore").clicked() {
                                            restore_revision = Some(index);
                                        }
                                    });
                                    ui.label(
                                        RichText::new(&revision.text)
                                            .size(theme::FONT_CAPTION)
                                            .line_height(Some(theme::FONT_CAPTION * 1.4))
                                            .color(theme::TEXT_MUTED),
                                    );
                                }
                            });
                        }
                    }
                }
                None => {
                    ui.label(
                        RichText::new(
                            "No description yet — use Describe figures in the Figures tab.",
                        )
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                    );
                }
            }
        });

    if cancel {
        detail.figure_editing = false;
    }
    if start_edit {
        detail.figure_editing = true;
        detail.figure_draft = figure.caption.clone().unwrap_or_default();
    }
    if approve {
        match app.approve_figure(book, &figure.figure_id) {
            Ok(()) => {
                if let Some(row) = detail
                    .figures
                    .iter_mut()
                    .find(|row| row.figure_id == figure.figure_id)
                {
                    row.reviewed = true;
                }
                app.set_toast("Figure description approved", false);
            }
            Err(error) => app.set_toast(error, true),
        }
    }
    if save {
        let text = detail.figure_draft.trim().to_string();
        if text.is_empty() {
            app.set_toast("Description cannot be empty", true);
        } else {
            match app.save_figure_text(book, &figure.figure_id, &text) {
                Ok(()) => {
                    if let Some(row) = detail
                        .figures
                        .iter_mut()
                        .find(|row| row.figure_id == figure.figure_id)
                    {
                        row.ai_draft = figure.ai_draft.clone().or_else(|| figure.caption.clone());
                        row.caption = Some(text);
                        row.ai_generated = true;
                        row.reviewed = true;
                    }
                    detail.figure_editing = false;
                    app.set_toast("Figure description saved", false);
                }
                Err(error) => app.set_toast(error, true),
            }
        }
    }
    if restore {
        match app.restore_figure_draft(book, &figure.figure_id) {
            Ok(()) => {
                sync_figure(detail, app, book, &figure.figure_id);
                app.set_toast("AI draft restored", false);
            }
            Err(error) => app.set_toast(error, true),
        }
    }
    if let Some(index) = restore_revision {
        match app.restore_figure_revision(book, &figure.figure_id, index) {
            Ok(()) => {
                sync_figure(detail, app, book, &figure.figure_id);
                app.set_toast("Revision restored", false);
            }
            Err(error) => app.set_toast(error, true),
        }
    }

    if !open {
        detail.open_figure = None;
    }
}
