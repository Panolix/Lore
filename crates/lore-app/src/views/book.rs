use std::path::Path;

use egui::{
    Align, Align2, CornerRadius, FontId, Layout, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, Vec2,
};
use lore_core::{Book, FigureRow, Stage, StageStatus};

use crate::app::{DetailAction, DetailTab, LoreApp};
use crate::images::ImageCache;
use crate::theme;
use crate::widgets::{self, badge, stage_colors, status_colors};

impl LoreApp {
    pub(crate) fn book_detail(&mut self, ui: &mut Ui, ctx: &egui::Context, book_id: i64) {
        let Some(book) = self.books.iter().find(|book| book.id == book_id).cloned() else {
            return;
        };
        let Some(mut detail) = self.detail.take() else {
            if widgets::ghost_button(ui, "Back to library").clicked() {
                self.selected = None;
            }
            if self.detail_pending.is_some() {
                ui.spinner();
                ui.label("Loading material…");
            }
            if let Some(error) = &self.detail_error {
                ui.colored_label(theme::RED, error);
                if widgets::secondary_button(ui, "Retry").clicked() {
                    self.select(book_id);
                }
            }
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
            let reader_label = match detail.source_format {
                lore_core::SourceFormat::Docx => "Sections",
                lore_core::SourceFormat::Pptx => "Slides",
                lore_core::SourceFormat::Image => "Image",
                lore_core::SourceFormat::Pdf => "Pages",
            };
            if widgets::tab(ui, reader_label, detail.tab == DetailTab::Text).clicked() {
                detail.tab = DetailTab::Text;
            }
            if widgets::tab(
                ui,
                &format!("Figures  {}", detail.figures.len()),
                detail.tab == DetailTab::Figures,
            )
            .clicked()
            {
                detail.tab = DetailTab::Figures;
            }
            if widgets::tab(
                ui,
                &format!("Summaries  {}", detail.summaries.len()),
                detail.tab == DetailTab::Summaries,
            )
            .clicked()
            {
                detail.tab = DetailTab::Summaries;
            }
            if widgets::tab(ui, "Structure", detail.tab == DetailTab::Structure).clicked() {
                detail.tab = DetailTab::Structure;
            }
        });
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0, theme::BORDER);
        ui.add_space(theme::SPACE_MD);

        let body_height = ui.available_height();
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), body_height),
            Layout::top_down(Align::Min),
            |ui| match detail.tab {
                DetailTab::Text => {
                    let vault = &self.vault;
                    let images = &mut self.images;
                    text_tab(ui, ctx, &book, vault, images, &mut detail, &mut copy);
                }
                DetailTab::Figures => {
                    figures_tab(ui, ctx, &self.vault, &mut self.images, &book, &mut detail)
                }
                DetailTab::Summaries => summaries_tab(ui, &mut detail),
                DetailTab::Structure => structure_tab(ui, &mut detail, book.page_count),
            },
        );

        if let Some(force) = detail.request_caption.take() {
            self.start_caption(book.clone(), force);
        }
        if let Some(force) = detail.request_summaries.take() {
            self.start_summaries(book.clone(), force);
        }
        if let Some(page) = detail.request_rescue.take() {
            self.start_page_rescue(book.clone(), page);
        }
        if let Some(id) = detail.summary_approve.take() {
            self.start_summary_approve_write(book.clone(), id);
        }
        if let Some(id) = detail.summary_save.take() {
            let text = detail.summary_draft.trim().to_string();
            if text.is_empty() {
                self.set_toast("Summary cannot be empty", true);
            } else {
                detail.summary_editing = None;
                self.start_summary_save_write(book.clone(), id, text);
            }
        }
        if let Some(id) = detail.summary_restore.take() {
            self.start_summary_restore_write(book.clone(), id);
        }
        if let Some((id, index)) = detail.summary_restore_revision.take() {
            self.start_summary_revision_write(book.clone(), id, index);
        }

        let saved = metadata_modal(self, ctx, &book, &mut detail);
        figure_modal(self, ctx, &book, &mut detail);

        if saved {
            self.reload();
            self.select(book.id);
            return;
        }

        if detail.structure_save {
            detail.structure_save = false;
            let path = lore_core::structure_path(&self.vault.book_dir(&book.slug));
            let result = lore_core::write_structure(&path, &detail.structure)
                .and_then(|_| lore_extract::rechunk(&self.vault, &self.store, book.id));
            match result {
                Ok(count) => {
                    detail.tab = DetailTab::Structure;
                    self.detail = Some(detail);
                    self.reload();
                    self.select(book.id);
                    self.set_toast(format!("Structure saved · {count} units"), false);
                }
                Err(error) => {
                    self.detail = Some(detail);
                    self.set_toast(error.to_string(), true);
                }
            }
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
            DetailAction::Export => self.open_export_dialog(Some(book.slug.clone()), None, None),
            DetailAction::Delete => self.confirm_delete = Some(book.id),
            DetailAction::Reextract => self.reingest_book(&book),
            DetailAction::SuggestTags => self.suggest_tags(&book),
            DetailAction::SuggestSemanticTags => self.request_semantic_tags(&book),
            DetailAction::AssistMetadata => self.start_metadata_assist(book.clone()),
            DetailAction::None => {}
        }
    }
}

fn header(ui: &mut Ui, book: &Book, detail: &mut crate::app::Detail, action: &mut DetailAction) {
    ui.horizontal(|ui| {
        if widgets::ghost_button(ui, "←  Library")
            .on_hover_text("Back to Library")
            .clicked()
        {
            *action = DetailAction::Back;
        }
        ui.add_space(theme::SPACE_XS);

        ui.vertical(|ui| {
            ui.label(
                RichText::new(&book.title)
                    .size(theme::FONT_DISPLAY)
                    .strong(),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(widgets::book_meta_line(book))
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
                ui.label(
                    RichText::new("·")
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
                let (fg, _) = status_colors(book.status);
                ui.label(
                    RichText::new(book.status.label())
                        .size(theme::FONT_CAPTION)
                        .color(fg),
                );
                let added: String = book.added_at.chars().take(10).collect();
                if !added.is_empty() {
                    ui.label(
                        RichText::new(format!("· added {added}"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                }
            });
        });

        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.menu_button(
                RichText::new("•••")
                    .size(theme::FONT_BODY)
                    .color(theme::TEXT_MUTED),
                |ui| {
                    ui.set_min_width(190.0);
                    if ui.button("Edit details").clicked() {
                        detail.extractor = book.extractor;
                        detail.editing = true;
                        ui.close();
                    }
                    ui.menu_button("Suggestions", |ui| {
                        if ui.button("Suggest metadata").clicked() {
                            *action = DetailAction::AssistMetadata;
                            ui.close();
                        }
                        if ui.button("Tags from headings").clicked() {
                            *action = DetailAction::SuggestTags;
                            ui.close();
                        }
                        if ui.button("Curriculum tags (model)").clicked() {
                            *action = DetailAction::SuggestSemanticTags;
                            ui.close();
                        }
                    });                    if ui.button("Open folder").clicked() {
                        *action = DetailAction::OpenFolder;
                        ui.close();
                    }
                    if ui.button("Export bundle…").clicked() {
                        *action = DetailAction::Export;
                        ui.close();
                    }
                    if ui
                        .button("Re-extract with current settings")
                        .on_hover_text("Uses the saved book extractor, or the vault default, with current languages and DPI")
                        .clicked()
                    {
                        *action = DetailAction::Reextract;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(RichText::new("Delete material").color(theme::RED))
                        .clicked()
                    {
                        *action = DetailAction::Delete;
                        ui.close();
                    }
                },
            )
            .response
            .on_hover_text("More actions");
        });
    });

    if !book.tags.is_empty() {
        ui.add_space(theme::SPACE_SM);
        ui.horizontal_wrapped(|ui| {
            for tag in book.tags.iter().take(4) {
                badge(
                    ui,
                    &widgets::truncate(tag, 28),
                    theme::TEXT_MUTED,
                    theme::PANEL_ELEVATED,
                );
            }
            if book.tags.len() > 4 {
                let hidden = &book.tags[4..];
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("+{} more", hidden.len()))
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    )
                    .sense(Sense::hover()),
                )
                .on_hover_text(hidden.join("  ·  "));
            }
        });
    }
}

fn stage_strip(ui: &mut Ui, detail: &crate::app::Detail) {
    // One quiet line of pipeline state. The old version boxed each stage with
    // a second pill, which turned metadata into a control panel.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
        for stage in Stage::ALL.iter() {
            let status = detail
                .stages
                .iter()
                .find(|run| run.stage == *stage)
                .map(|run| run.status)
                .unwrap_or(StageStatus::Pending);
            let (fg, _) = stage_colors(status);

            let (rect, response) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.0, fg);
            let label = ui.label(
                RichText::new(stage.label())
                    .size(theme::FONT_CAPTION)
                    .color(if status == StageStatus::Pending {
                        theme::TEXT_SOFT
                    } else {
                        theme::TEXT_MUTED
                    }),
            );
            response.union(label).on_hover_text(format!(
                "{} · {}{}",
                stage.label(),
                status.as_str(),
                match stage {
                    Stage::Extract => ": text and page structure from the source file",
                    Stage::Figures => ": image crops found inside the source",
                    Stage::Caption =>
                        ": optional AI descriptions of figures, used by search and review",
                    Stage::Chunk => ": searchable passages built from the extracted text",
                    Stage::Summarize => ": optional chapter and section summaries",
                    Stage::Embed => ": optional semantic search vectors",
                }
            ));
            ui.add_space(theme::SPACE_MD);
        }
    });
}

fn text_tab(
    ui: &mut Ui,
    ctx: &egui::Context,
    book: &Book,
    vault: &lore_core::Vault,
    images: &mut ImageCache,
    detail: &mut crate::app::Detail,
    copy: &mut Option<String>,
) {
    if detail.pages.is_empty() {
        widgets::empty_state(
            ui,
            "No extracted pages yet",
            "Add the material again, or check the extraction log in Jobs.",
        );
        return;
    }

    let index = detail
        .pages
        .iter()
        .position(|(page, _)| *page == detail.page)
        .unwrap_or(0);
    let page = detail.pages[index].0;
    detail.page = page;
    let text = detail.pages[index].1.clone();
    let page_count = detail
        .pages
        .last()
        .map(|(position, _)| *position)
        .unwrap_or(book.page_count)
        .max(1);
    let first_position = detail
        .pages
        .first()
        .map(|(position, _)| *position)
        .unwrap_or(1);
    let printed = detail.printed_pages.get(&page).cloned();
    let image_path = vault
        .book_dir(&book.slug)
        .join("pages")
        .join(format!("page-{page:04}.png"));
    let has_page_image = image_path.is_file();

    ui.horizontal(|ui| {
        ui.label(detail.source_format.position_name());
        if widgets::ghost_button(ui, "‹ Prev").clicked() && index > 0 {
            detail.page = detail.pages[index - 1].0;
        }
        let mut value = detail.page as i32;
        if ui
            .add(
                egui::DragValue::new(&mut value)
                    .range(first_position as i32..=page_count as i32)
                    .speed(1.0),
            )
            .changed()
        {
            detail.page = value as u32;
        }
        ui.label(
            RichText::new(format!("/ {page_count}"))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        );
        if widgets::ghost_button(ui, "Next ›").clicked() && index + 1 < detail.pages.len() {
            detail.page = detail.pages[index + 1].0;
        }
        if let Some(printed) = &printed {
            ui.label(
                RichText::new(format!("printed page {printed}"))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::secondary_button(
                ui,
                format!("Copy {}", detail.source_format.position_name()),
            )
            .clicked()
            {
                *copy = Some(text.clone());
            }
            if has_page_image && widgets::ghost_button(ui, "Repair page with vision").clicked() {
                detail.request_rescue = Some(page);
            }
        });
    });

    ui.add_space(theme::SPACE_SM);
    if has_page_image {
        egui::CollapsingHeader::new(
            RichText::new("Source image")
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        )
        .id_salt("book-page-image")
        .show(ui, |ui| {
            if let Some(texture) = images.get(ctx, &image_path, 1600) {
                let width = ui.available_width().min(720.0);
                let height = width * texture.size_vec2().y / texture.size_vec2().x;
                ui.add(
                    egui::Image::new(&texture)
                        .max_size(Vec2::new(width, height))
                        .corner_radius(6),
                );
            } else {
                ui.label(
                    RichText::new("Page image could not be read")
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                );
            }
            if widgets::ghost_button(ui, "Open full size").clicked() {
                crate::app::reveal(&image_path);
            }
        });
        ui.add_space(theme::SPACE_SM);
    }

    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::NONE)
        .corner_radius(theme::RADIUS_LG)
        .inner_margin(egui::Margin::same(theme::SPACE_XL as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let max_height = (ui.available_height() - 8.0).max(180.0);
            ScrollArea::vertical()
                .id_salt("book-text")
                .auto_shrink([false, false])
                .max_height(max_height)
                .show(ui, |ui| {
                    ui.set_max_width(theme::MEASURE);
                    if text.trim().is_empty() {
                        widgets::empty_state(
                            ui,
                            "No OCR text on this page",
                            "The page image is the source; this may be a photo, a blank page or a cover.",
                        );
                    } else {
                        render_preview(ui, &text);
                    }
                });
        });
}

fn render_preview(ui: &mut Ui, text: &str) {
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            ui.add_space(5.0);
            continue;
        }
        if let Some(page) = line
            .strip_prefix(lore_core::chunk::PAGE_MARKER_PREFIX)
            .and_then(|rest| rest.strip_suffix(lore_core::chunk::PAGE_MARKER_SUFFIX))
        {
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("Page {}", page.trim()))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
            );
            ui.add_space(3.0);
            continue;
        }
        if line == "---" {
            ui.separator();
            continue;
        }

        let hashes = line.chars().take_while(|ch| *ch == '#').count();
        if hashes > 0 && line.chars().nth(hashes) == Some(' ') {
            let title = line[hashes..].trim();
            let size = if hashes == 1 {
                theme::FONT_H2
            } else {
                theme::FONT_BODY
            };
            ui.add_space(7.0);
            ui.label(RichText::new(title).size(size).strong().color(theme::TEXT));
            ui.add_space(2.0);
            continue;
        }

        ui.label(
            RichText::new(line.trim_start_matches(['*', '_']))
                .size(theme::FONT_BODY)
                .line_height(Some(theme::FONT_BODY * 1.5))
                .color(theme::TEXT),
        );
    }
}

fn structure_tab(ui: &mut Ui, detail: &mut crate::app::Detail, page_count: u32) {
    ui.horizontal(|ui| {
        if widgets::primary_button(ui, "Save structure").clicked() {
            detail.structure_save = true;
        }
        if widgets::ghost_button(ui, "Add chapter").clicked() {
            detail.structure.chapters.push(lore_core::ChapterBoundary {
                start_page: 1,
                title: String::new(),
            });
        }
        ui.label(
            RichText::new(if detail.source_format == lore_core::SourceFormat::Pdf {
                "Page numbers are scan positions, not the printed page."
            } else {
                "Positions refer to source sections, slides or images, not printed PDF pages."
            })
            .size(theme::FONT_CAPTION)
            .color(theme::TEXT_SOFT),
        );
    });
    ui.add_space(8.0);

    if detail.structure.chapters.is_empty() {
        widgets::empty_state(
            ui,
            "No chapter boundaries",
            "Add the first page of each unit, then save; chunks are rebuilt immediately.",
        );
        return;
    }

    let mut remove = None;
    ScrollArea::vertical()
        .id_salt("book-structure")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, chapter) in detail.structure.chapters.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:>2}", index + 1))
                            .monospace()
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.add(
                        egui::DragValue::new(&mut chapter.start_page)
                            .range(1..=page_count.max(1))
                            .speed(1.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut chapter.title)
                            .hint_text("Unit 1 · Australia")
                            .desired_width(420.0),
                    );
                    if widgets::ghost_button(ui, "Remove").clicked() {
                        remove = Some(index);
                    }
                });
                ui.add_space(4.0);
            }
        });
    if let Some(index) = remove {
        detail.structure.chapters.remove(index);
    }
}

fn summaries_tab(ui: &mut Ui, detail: &mut crate::app::Detail) {
    let has_summaries = !detail.summaries.is_empty();
    ui.horizontal(|ui| {
        let label = if has_summaries {
            "Regenerate summaries"
        } else {
            "Write summaries"
        };
        if widgets::secondary_button(ui, label).clicked() {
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
                ui.add_space(theme::SPACE_XS);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, "Save").clicked() {
                        detail.summary_save = Some(row.id.clone());
                    }
                    if widgets::secondary_button(ui, "Cancel").clicked() {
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
                ui.add_space(theme::SPACE_XS);
                ui.horizontal(|ui| {
                    if !row.reviewed && widgets::primary_button(ui, "Approve").clicked() {
                        detail.summary_approve = Some(row.id.clone());
                    }
                    if widgets::secondary_button(ui, "Edit").clicked() {
                        detail.summary_editing = Some(row.id.clone());
                        detail.summary_draft = row.text.clone();
                    }
                    if row.ai_draft.is_some()
                        && widgets::ghost_button(ui, "Restore AI draft").clicked()
                    {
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
                                    if widgets::ghost_button(ui, "Restore").clicked() {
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
    ui.horizontal_wrapped(|ui| {
        let label = if any_missing {
            "Describe figures"
        } else {
            "Regenerate descriptions"
        };
        if widgets::secondary_button(ui, label).clicked() {
            detail.request_caption = Some(!any_missing);
        }
        ui.label(
            RichText::new(
                "Optional: generates a short, searchable description of each image. \
                 Run this if you want figures included in search and review.",
            )
            .size(theme::FONT_CAPTION)
            .color(theme::TEXT_SOFT),
        );
    });
    ui.add_space(8.0);

    // Draw only the visible rows. A 260-page book can contain hundreds of
    // figures; laying out every card on every frame made the image cache thrash
    // and the thumbnails flash.
    let gap = 8.0;
    // The card frame is 240 px wide plus 8 px inner margin on each side.
    let card_width = 256.0;
    let columns = (((ui.available_width() + gap) / (card_width + gap)).floor() as usize).max(1);
    let rows = detail.figures.len().div_ceil(columns);
    let row_height = 210.0;
    ScrollArea::vertical()
        .id_salt("figure-grid")
        .auto_shrink([false, false])
        .show_rows(ui, row_height, rows, |ui, row_range| {
            for row in row_range {
                ui.horizontal(|ui| {
                    for column in 0..columns {
                        let index = row * columns + column;
                        let Some(figure) = detail.figures.get(index) else {
                            continue;
                        };
                        let path = base.join(&figure.path);
                        if figure_card(ui, ctx, images, &path, figure, detail.source_format) {
                            open = Some(figure.figure_id.clone());
                        }
                        ui.add_space(gap);
                    }
                });
            }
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
    format: lore_core::SourceFormat,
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
                    let label = if !path.is_file() {
                        "crop not on disk"
                    } else if images.failed(path, 420) {
                        "preview unavailable"
                    } else {
                        "loading preview…"
                    };
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        label,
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
                        RichText::new(format!("{prefix}{}", widgets::truncate(caption, 48)))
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
                        "{} {} · {}×{}",
                        format.position_name(),
                        figure.page,
                        figure.width,
                        figure.height
                    ))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
                );
            });
        })
        .response;

    let response = response.interact(Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0_f32, theme::BORDER_SOFT),
            StrokeKind::Inside,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn fit(actual: Vec2, slot: Vec2) -> Vec2 {
    if actual.x <= 0.0 || actual.y <= 0.0 {
        return slot;
    }
    actual * (slot.x / actual.x).min(slot.y / actual.y)
}

fn extractor_selector(ui: &mut Ui, extractor: &mut Option<lore_core::Extractor>) {
    egui::ComboBox::from_id_salt("book-extractor")
        .selected_text(
            extractor
                .map(lore_core::Extractor::label)
                .unwrap_or("Use vault default"),
        )
        .show_ui(ui, |ui| {
            ui.selectable_value(extractor, None, "Use vault default");
            for value in lore_core::Extractor::ALL {
                ui.selectable_value(extractor, Some(value), value.label());
            }
        });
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

    egui::Window::new("Material metadata")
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
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.grade)
                            .hint_text("9, 9/10 or 5-7")
                            .desired_width(90.0),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new("Material type")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.material_type)
                            .hint_text("book, worksheet, guide…")
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new("Language")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    widgets::language_input(ui, &mut detail.language);
                    ui.end_row();

                    ui.label(
                        RichText::new("Extractor")
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    if detail.source_format == lore_core::SourceFormat::Pdf {
                        extractor_selector(ui, &mut detail.extractor);
                    } else {
                        ui.label("Docling (required for Office/image materials)");
                    }
                    ui.end_row();
                });

            ui.add_space(theme::SPACE_SM);
            ui.label(
                RichText::new(format!(
                    "Vault default: {}. Applies on the next re-extract; saving does not run OCR.",
                    app.vault_config.extractor,
                ))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
            );
            if !detail.tags.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Auto tags")
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
                ui.horizontal_wrapped(|ui| {
                    for tag in &detail.tags {
                        widgets::badge(ui, tag, theme::TEXT_MUTED, theme::PANEL_ELEVATED);
                    }
                });
            }

            widgets::modal_actions(ui, |ui| {
                if widgets::primary_button(ui, "Save").clicked() {
                    save = true;
                }
                if widgets::secondary_button(ui, "Cancel").clicked() {
                    cancel = true;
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
        let grades = match lore_core::parse_grades(&detail.grade) {
            Ok(grades) => grades,
            Err(error) => {
                app.set_toast(error, true);
                return false;
            }
        };
        let grade = grades.first().copied();
        let language = lore_core::normalize_language(&detail.language);
        // "Auto" in the metadata editor keeps the detected language; clearing
        // it here would make a finished book look unhealthy until re-extract.
        let language = if language.is_empty() {
            book.language.clone()
        } else {
            language
        };
        let result = app
            .store
            .update_book_meta_with_grades(
                book.id,
                detail.title.trim(),
                detail.subject.trim(),
                grade,
                &grades,
                &language,
                &detail.material_type,
                &detail.tags,
            )
            .and_then(|_| app.store.set_book_extractor(book.id, detail.extractor))
            .and_then(|_| {
                let updated = app
                    .store
                    .get_book(book.id)?
                    .ok_or_else(|| lore_core::CoreError::msg("Material no longer exists"))?;
                lore_core::write_book_file(
                    &app.vault.book_dir(&book.slug),
                    &updated,
                    env!("CARGO_PKG_VERSION"),
                )
            });
        match result {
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

    let screen = ctx.content_rect();
    let response = egui::Window::new(&figure.figure_id)
        .title_bar(false)
        .collapsible(false)
        .resizable(true)
        .default_width(720.0)
        .max_width((screen.width() * 0.9).max(360.0))
        .max_height((screen.height() * 0.9).max(320.0))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_max_width((screen.width() * 0.85).max(340.0));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Figure · page {}", figure.page))
                        .size(theme::FONT_H2)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, "✕")
                        .on_hover_text("Close (Esc)")
                        .clicked()
                    {
                        open = false;
                    }
                });
            });
            ui.separator();
            if let Some(texture) = texture {
                let size = texture.size_vec2();
                let max_height = (screen.height() * 0.5).max(180.0);
                let scale = (ui.available_width() / size.x)
                    .min(max_height / size.y)
                    .clamp(0.05, 1.0);
                ui.add(egui::Image::new(egui::load::SizedTexture::new(
                    texture.id(),
                    size * scale,
                )));
            } else if !path.is_file() {
                widgets::empty_state(
                    ui,
                    "Crop not on disk",
                    "The extraction recorded this figure, but its image file is missing. Re-extract the material to rebuild the crops.",
                );
            } else if app.images.failed(&path, 1400) {
                widgets::empty_state(
                    ui,
                    "Preview unavailable",
                    "The crop exists but could not be decoded. The file may be corrupt; re-extract the material to rebuild it.",
                );
            } else {
                widgets::empty_state(ui, "Loading preview…", "The crop is being decoded.");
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
                        ui.add_space(theme::SPACE_XS);
                        ui.horizontal(|ui| {
                            if widgets::primary_button(ui, "Save").clicked() {
                                save = true;
                            }
                            if widgets::secondary_button(ui, "Cancel").clicked() {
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
                        ui.add_space(theme::SPACE_XS);
                        ui.horizontal(|ui| {
                            if !figure.reviewed && widgets::primary_button(ui, "Approve").clicked()
                            {
                                approve = true;
                            }
                            if widgets::secondary_button(ui, "Edit").clicked() {
                                start_edit = true;
                            }
                            if figure.ai_draft.is_some()
                                && widgets::ghost_button(ui, "Restore AI draft").clicked()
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
                                        if widgets::ghost_button(ui, "Restore").clicked() {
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

    if let Some(response) = response
        && ctx.input(|input| input.pointer.any_click())
        && ctx
            .pointer_interact_pos()
            .is_some_and(|pos| !response.response.rect.contains(pos))
    {
        open = false;
    }

    if cancel {
        detail.figure_editing = false;
    }
    if start_edit {
        detail.figure_editing = true;
        detail.figure_draft = figure.caption.clone().unwrap_or_default();
    }
    if approve {
        app.start_figure_approve_write(book.clone(), figure.figure_id.clone());
    }
    if save {
        let text = detail.figure_draft.trim().to_string();
        if text.is_empty() {
            app.set_toast("Description cannot be empty", true);
        } else {
            detail.figure_editing = false;
            app.start_figure_save_write(book.clone(), figure.figure_id.clone(), text);
        }
    }
    if restore {
        app.start_figure_restore_write(book.clone(), figure.figure_id.clone());
    }
    if let Some(index) = restore_revision {
        app.start_figure_revision_write(book.clone(), figure.figure_id.clone(), index);
    }

    if !open {
        detail.open_figure = None;
    }
}

#[cfg(test)]
mod extractor_tests {
    use super::extractor_selector;
    use egui_kittest::{Harness, kittest::Queryable};
    use lore_core::Extractor;

    #[test]
    fn select_each_backend_and_restore_vault_default() {
        let mut harness = Harness::new_ui_state(extractor_selector, None);
        for choice in Extractor::ALL {
            let current = harness
                .state()
                .map(Extractor::label)
                .unwrap_or("Use vault default");
            harness.get_by_value(current).click();
            harness.run();
            harness.get_by_label(choice.label()).click();
            harness.run();
            assert_eq!(*harness.state(), Some(choice));
        }
        harness
            .get_by_value(harness.state().unwrap().label())
            .click();
        harness.run();
        harness.get_by_label("Use vault default").click();
        harness.run();
        assert_eq!(*harness.state(), None);
    }

    #[test]
    fn rendering_saved_choice_does_not_change_it() {
        for choice in [None, Some(Extractor::Docling), Some(Extractor::Pymupdf)] {
            let mut harness = Harness::new_ui_state(extractor_selector, choice);
            harness.run();
            assert_eq!(*harness.state(), choice);
        }
    }
}
