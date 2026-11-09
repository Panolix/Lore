use egui::{RichText, ScrollArea};

use crate::app::{
    DetailTab, LoreApp, ReviewConfirmation, ReviewItem, ReviewKind, ReviewMode, Screen,
    SuggestionItem, SuggestionKind,
};
use crate::theme;
use crate::widgets;

enum Action {
    Refresh,
    Approve(ReviewItem),
    ApproveAll(Vec<ReviewItem>),
    Edit(ReviewItem),
    Save(ReviewItem, String),
    Restore(ReviewItem),
    Cancel,
    Open(ReviewItem),
    ApproveSuggestion(SuggestionItem),
    RejectSuggestion(SuggestionItem),
    Bulk(Vec<SuggestionItem>, bool),
    RefreshSuggestions,
}

impl LoreApp {
    fn review_approval_dialog(&mut self, ctx: &egui::Context) -> Option<Action> {
        let confirmation = self.review_confirmation.take()?;
        let count = match &confirmation {
            ReviewConfirmation::Content(items) => items.len(),
            ReviewConfirmation::Suggestions(items) => items.len(),
        };
        let mut approve = false;
        let mut cancel = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        egui::Modal::new(egui::Id::new("review-bulk-confirmation")).show(ctx, |ui| {
            ui.set_max_width(430.0);
            ui.heading(format!("Approve {count} items?"));
            ui.label("Approval records these items as human-reviewed. Confirm only after checking their content and evidence.");
            match &confirmation {
                ReviewConfirmation::Content(items) => {
                    let figures = items.iter().filter(|item| item.kind == ReviewKind::Figure).count();
                    ui.label(format!("{figures} figure captions · {} summaries", count - figures));
                }
                ReviewConfirmation::Suggestions(_) => { ui.label("Embedding-only candidates are excluded and require individual review."); }
            }
            ui.horizontal(|ui| {
                cancel |= widgets::secondary_button(ui, "Cancel").clicked();
                approve = widgets::primary_button(ui, "Confirm approval").clicked();
            });
        });
        if approve {
            Some(match confirmation {
                ReviewConfirmation::Content(items) => Action::ApproveAll(items),
                ReviewConfirmation::Suggestions(items) => Action::Bulk(items, true),
            })
        } else {
            if !cancel {
                self.review_confirmation = Some(confirmation);
            }
            None
        }
    }

    /// Collect every AI-generated caption or summary that has not been reviewed.
    pub(crate) fn refresh_review(&mut self) {
        self.request_review();
    }

    pub(crate) fn refresh_suggestions(&mut self) {
        self.request_review();
    }

    pub(crate) fn review_view(&mut self, ctx: &egui::Context) {
        let mut action = None;

        if self.review_items.is_none() {
            self.refresh_review();
        }
        if self.suggestion_items.is_none() {
            self.refresh_suggestions();
        }
        let items = self.review_items.clone().unwrap_or_default();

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
                let all_suggestions = self.suggestion_items.clone().unwrap_or_default();
                let no_suggestions = all_suggestions.is_empty();
                let book_options: Vec<(String, String)> = self
                    .books
                    .iter()
                    .map(|book| (book.slug.clone(), book.title.clone()))
                    .collect();
                let suggestions: Vec<SuggestionItem> = all_suggestions
                    .into_iter()
                    .filter(|item| {
                        self.suggestion_book
                            .as_ref()
                            .is_none_or(|slug| &item.book_slug == slug)
                    })
                    .collect();
                let heading_count = suggestions
                    .iter()
                    .filter(|item| {
                        item.kind == SuggestionKind::Proposal || matches!(item.source.as_str(), "rule" | "rule+embedding")
                    })
                    .count();
                let visible: Vec<SuggestionItem> = if self.suggestion_all {
                    suggestions.clone()
                } else {
                    suggestions
                        .iter()
                        .filter(|item| {
                            item.kind == SuggestionKind::Proposal || matches!(item.source.as_str(), "rule" | "rule+embedding")
                        })
                        .cloned()
                        .collect()
                };
                let open = if self.review_mode == ReviewMode::Content {
                    items.len()
                } else {
                    visible.len()
                };
                widgets::content(ui, |ui| {
                    widgets::page_header(
                        ui,
                        "Review",
                        Some(if self.review_mode == ReviewMode::Content {
                            "AI captions and summaries stay here until you approve them."
                        } else {
                            "Tag suggestions and assistant proposals. Nothing is applied until approved."
                        }),
                        |ui| {
                            if self.review_mode == ReviewMode::Content
                                && !items.is_empty()
                                && widgets::primary_button(
                                    ui,
                                    format!("Approve all ({open})"),
                                )
                                .clicked()
                            {
                                self.review_confirmation = Some(ReviewConfirmation::Content(items.clone()));
                            }
                            if widgets::secondary_button(
                                ui,
                                if self.review_mode == ReviewMode::Content {
                                    "Suggestions"
                                } else {
                                    "Captions & summaries"
                                },
                            )
                            .clicked()
                            {
                                self.review_mode = if self.review_mode == ReviewMode::Content {
                                    ReviewMode::Suggestions
                                } else {
                                    ReviewMode::Content
                                };
                            }
                            if widgets::ghost_button(ui, "Refresh").clicked() {
                                action = Some(if self.review_mode == ReviewMode::Content {
                                    Action::Refresh
                                } else {
                                    Action::RefreshSuggestions
                                });
                            }
                        },
                    );

                    ui.add_space(theme::SPACE_LG);

                    for error in &self.review_errors { ui.colored_label(theme::RED, error); }
                    if self.review_pending.is_some() { ui.spinner(); ui.label("Loading review queue…"); return; }
                    if !self.review_errors.is_empty() && items.is_empty() && no_suggestions {
                        ui.label("Some files could not be read. Fix the reported files, then Refresh; this is not an empty review queue.");
                        return;
                    }

                    if self.review_mode == ReviewMode::Suggestions {
                        if suggestions.is_empty() {
                            widgets::empty_state(
                                ui,
                                "Nothing to review",
                                "Open a material’s menu and choose Suggest tags, Find semantic tags (model), or Suggest metadata.",
                            );
                            return;
                        }

                        ui.horizontal(|ui| {
                            let current_book = self
                                .suggestion_book
                                .as_ref()
                                .and_then(|slug| {
                                    book_options
                                        .iter()
                                        .find(|(candidate, _)| candidate == slug)
                                        .map(|(_, title)| title.clone())
                                })
                                .unwrap_or_else(|| "All books".to_string());
                            egui::ComboBox::from_id_salt("suggestion-book")
                                .selected_text(
                                    RichText::new(widgets::truncate(&current_book, 22))
                                        .size(theme::FONT_CAPTION),
                                )
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            self.suggestion_book.is_none(),
                                            "All books",
                                        )
                                        .clicked()
                                    {
                                        self.suggestion_book = None;
                                    }
                                    for (slug, title) in &book_options {
                                        if ui
                                            .selectable_label(
                                                self.suggestion_book.as_ref() == Some(slug),
                                                widgets::truncate(title, 40),
                                            )
                                            .clicked()
                                        {
                                            self.suggestion_book = Some(slug.clone());
                                        }
                                    }
                                });
                            ui.add_space(6.0);
                            if widgets::tab(
                                ui,
                                &format!("Headings ({heading_count})"),
                                !self.suggestion_all,
                            )
                            .clicked()
                            {
                                self.suggestion_all = false;
                            }
                            if widgets::tab(
                                ui,
                                &format!("All matches ({})", suggestions.len()),
                                self.suggestion_all,
                            )
                            .clicked()
                            {
                                self.suggestion_all = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let eligible: Vec<_> = visible.iter().filter(|item| bulk_eligible(item)).cloned().collect();
                                    if !eligible.is_empty()
                                        && widgets::secondary_button(
                                            ui,
                                            format!("Approve shown ({})", eligible.len()),
                                        )
                                        .clicked()
                                    {
                                        self.review_confirmation = Some(ReviewConfirmation::Suggestions(eligible));
                                    }
                                    if !visible.is_empty()
                                        && widgets::ghost_button(ui, "Reject shown").clicked()
                                    {
                                        action = Some(Action::Bulk(visible.clone(), false));
                                    }
                                },
                            );
                        });
                        ui.add_space(theme::SPACE_MD);

                        if visible.is_empty() {
                            widgets::empty_state(
                                ui,
                                "No heading matches",
                                "Switch to All matches to see suggestions inferred from the text.",
                            );
                            return;
                        }

                        ScrollArea::vertical()
                            .id_salt("suggestion-queue")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for item in &visible {
                                    suggestion_card(ui, item, &mut action);
                                    ui.add_space(theme::SPACE_MD);
                                }
                            });
                        return;
                    }

                    if items.is_empty() {
                        widgets::empty_state(
                            ui,
                            "Nothing to review",
                            "Generated captions and summaries appear here until they are approved.",
                        );
                        return;
                    }

                    ScrollArea::vertical()
                        .id_salt("review-queue")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for item in &items {
                                review_card(ui, ctx, self, item, &mut action);
                                ui.add_space(theme::SPACE_MD);
                            }
                        });
                });
            });

        if let Some(confirmed) = self.review_approval_dialog(ctx) {
            action = Some(confirmed);
        }
        let Some(action) = action else {
            return;
        };

        match action {
            Action::Refresh => {
                self.review_items = None;
            }
            Action::Approve(item) => {
                if !content_is_current(&self.vault, &self.store, &item).unwrap_or(false) {
                    self.review_items = None;
                    self.set_toast(
                        "Review item changed or is unavailable; refresh before approving",
                        true,
                    );
                    return;
                }
                let Some(book) = self
                    .books
                    .iter()
                    .find(|book| book.id == item.book_id)
                    .cloned()
                else {
                    return;
                };
                let result = match item.kind {
                    ReviewKind::Figure => self
                        .approve_figure(&book, &item.ref_id)
                        .map(|_| "Figure description approved"),
                    ReviewKind::Summary => self
                        .review_summary_file(&book, &item.ref_id, None)
                        .map(|_| "Summary approved"),
                };
                match result {
                    Ok(message) => {
                        if let Some(items) = &mut self.review_items {
                            items.retain(|candidate| candidate.key != item.key);
                        }
                        self.set_toast(message, false);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Action::ApproveAll(items) => {
                let total = items.len();
                let mut approved = 0usize;
                let mut failed = 0usize;
                for item in items {
                    if !content_is_current(&self.vault, &self.store, &item).unwrap_or(false) {
                        failed += 1;
                        continue;
                    }
                    let Some(book) = self
                        .books
                        .iter()
                        .find(|book| book.id == item.book_id)
                        .cloned()
                    else {
                        failed += 1;
                        continue;
                    };
                    let result = match item.kind {
                        ReviewKind::Figure => self.approve_figure(&book, &item.ref_id),
                        ReviewKind::Summary => self
                            .review_summary_file(&book, &item.ref_id, None)
                            .map(|_| ()),
                    };
                    if result.is_ok() {
                        approved += 1;
                    } else {
                        failed += 1;
                    }
                }
                self.review_items = None;
                self.set_toast(
                    format!("Approved {approved} of {total}; {failed} failed"),
                    failed > 0,
                );
            }
            Action::RefreshSuggestions => {
                self.suggestion_items = None;
            }
            Action::ApproveSuggestion(item) => {
                let result: Result<String, String> = match item.kind {
                    SuggestionKind::Tag => lore_core::approve_tag(
                        &self.vault,
                        &self.store,
                        &item.book_slug,
                        &item.unit_id,
                        &item.node_id,
                    )
                    .map(|_| "Tag approved and added to the book".to_string())
                    .map_err(|error| error.to_string()),
                    SuggestionKind::Proposal => {
                        lore_core::assist::approve(&self.vault, &self.store, &item.proposal_id)
                            .map_err(|error| error.to_string())
                    }
                };
                match result {
                    Ok(message) => {
                        self.suggestion_items = None;
                        self.reload();
                        self.set_toast(message, false);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Action::RejectSuggestion(item) => {
                let result = match item.kind {
                    SuggestionKind::Tag => lore_core::decide_tag(
                        &self.vault,
                        &item.book_slug,
                        &item.unit_id,
                        &item.node_id,
                        "rejected",
                    )
                    .map(|_| "Suggestion rejected".to_string()),
                    SuggestionKind::Proposal => {
                        lore_core::mark_proposal(&self.vault, &item.proposal_id, "rejected")
                            .map(|_| "Proposal rejected".to_string())
                    }
                };
                match result {
                    Ok(message) => {
                        self.suggestion_items = None;
                        self.invalidate_search();
                        self.set_toast(message, false);
                    }
                    Err(error) => self.set_toast(error.to_string(), true),
                }
            }
            Action::Bulk(items, approve) => {
                let total = items.len();
                let mut changed = 0usize;
                let mut failed = 0usize;
                for item in items {
                    let result: Result<(), String> = match item.kind {
                        SuggestionKind::Tag => {
                            let changed = if approve {
                                lore_core::approve_tag(
                                    &self.vault,
                                    &self.store,
                                    &item.book_slug,
                                    &item.unit_id,
                                    &item.node_id,
                                )
                            } else {
                                lore_core::decide_tag(
                                    &self.vault,
                                    &item.book_slug,
                                    &item.unit_id,
                                    &item.node_id,
                                    "rejected",
                                )
                            };
                            match changed {
                                Ok(true) => Ok(()),
                                Ok(false) => Err("suggestion no longer exists".to_string()),
                                Err(error) => Err(error.to_string()),
                            }
                        }
                        SuggestionKind::Proposal => {
                            if approve {
                                lore_core::assist::approve(
                                    &self.vault,
                                    &self.store,
                                    &item.proposal_id,
                                )
                                .map(|_| ())
                                .map_err(|error| error.to_string())
                            } else {
                                lore_core::mark_proposal(&self.vault, &item.proposal_id, "rejected")
                                    .map(|_| ())
                                    .map_err(|error| error.to_string())
                            }
                        }
                    };
                    if result.is_ok() {
                        changed += 1;
                    } else {
                        failed += 1;
                    }
                }
                self.suggestion_items = None;
                if changed > 0 {
                    self.reload();
                }
                self.set_toast(
                    format!(
                        "{} {changed} of {total} suggestions",
                        if approve { "Approved" } else { "Rejected" }
                    ),
                    failed > 0,
                );
            }
            Action::Edit(item) => {
                self.review_editing = Some(item.key.clone());
                self.review_draft = item.text.clone();
            }
            Action::Save(item, text) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    self.set_toast("Text cannot be empty", true);
                    return;
                }
                let Some(book) = self
                    .books
                    .iter()
                    .find(|book| book.id == item.book_id)
                    .cloned()
                else {
                    return;
                };
                let result = match item.kind {
                    ReviewKind::Figure => self
                        .save_figure_text(&book, &item.ref_id, &text)
                        .map(|_| "Figure description saved"),
                    ReviewKind::Summary => self
                        .review_summary_file(&book, &item.ref_id, Some(&text))
                        .map(|_| "Summary saved"),
                };
                match result {
                    Ok(message) => {
                        self.review_editing = None;
                        self.review_items = None;
                        self.set_toast(message, false);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Action::Cancel => {
                self.review_editing = None;
            }
            Action::Restore(item) => {
                let Some(book) = self
                    .books
                    .iter()
                    .find(|book| book.id == item.book_id)
                    .cloned()
                else {
                    return;
                };
                let result = match item.kind {
                    ReviewKind::Figure => self
                        .restore_figure_draft(&book, &item.ref_id)
                        .map(|_| "AI draft restored"),
                    ReviewKind::Summary => self
                        .restore_summary_file(&book, &item.ref_id)
                        .map(|_| "AI draft restored"),
                };
                match result {
                    Ok(message) => {
                        self.review_items = None;
                        self.set_toast(message, false);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Action::Open(item) => {
                self.screen = Screen::Library;
                self.selected = Some(item.book_id);
                self.select(item.book_id);
                if let Some(detail) = &mut self.detail {
                    match item.kind {
                        ReviewKind::Figure => {
                            detail.tab = DetailTab::Figures;
                            detail.open_figure = Some(item.ref_id.clone());
                        }
                        ReviewKind::Summary => {
                            detail.tab = DetailTab::Summaries;
                        }
                    }
                }
            }
        }
    }
}

fn bulk_eligible(item: &SuggestionItem) -> bool {
    item.kind == SuggestionKind::Proposal || item.source != "embedding"
}

fn content_is_current(
    vault: &lore_core::Vault,
    store: &lore_core::Store,
    item: &ReviewItem,
) -> lore_core::Result<bool> {
    let Some(book) = store.get_book(item.book_id)? else {
        return Ok(false);
    };
    match item.kind {
        ReviewKind::Figure => Ok(lore_core::read_figures(
            &vault.book_dir(&book.slug).join("figures.json"),
        )?
        .iter()
        .any(|figure| {
            figure.figure_id == item.ref_id
                && !figure.reviewed
                && figure.caption.as_deref() == Some(item.text.as_str())
        })),
        ReviewKind::Summary => Ok(lore_core::read_summaries(
            &vault.book_dir(&book.slug).join("summaries.json"),
        )?
        .iter()
        .any(|summary| {
            summary.id == item.ref_id && !summary.reviewed && summary.text == item.text
        })),
    }
}

fn review_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    app: &mut LoreApp,
    item: &ReviewItem,
    action: &mut Option<Action>,
) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        let (label, fg) = match item.kind {
            ReviewKind::Figure => ("figure", theme::PURPLE),
            ReviewKind::Summary => (item.badge.as_str(), theme::ACCENT),
        };

        ui.horizontal(|ui| {
            widgets::pill(ui, label, fg, theme::tint(fg, 0x22));
            ui.label(RichText::new(&item.title).size(theme::FONT_H2).strong());
        });
        ui.add_space(theme::SPACE_XS);
        ui.label(
            RichText::new(format!("{} · p. {}", item.book_title, item.pages))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        );

        ui.add_space(theme::SPACE_MD);

        let editing = app.review_editing.as_deref() == Some(item.key.as_str());
        match (&item.image, editing) {
            (Some(path), _) => {
                let texture = app.images.get(ctx, path, 360);
                ui.horizontal_top(|ui| {
                    if let Some(texture) = texture {
                        let size = texture.size_vec2();
                        let scale = (200.0 / size.x).min(130.0 / size.y).min(1.0);
                        ui.add(egui::Image::new(egui::load::SizedTexture::new(
                            texture.id(),
                            size * scale,
                        )));
                        ui.add_space(theme::SPACE_MD);
                    }
                    ui.vertical(|ui| {
                        ui.set_max_width(theme::MEASURE);
                        review_body(ui, app, item, editing, action);
                    });
                });
            }
            (None, _) => {
                ui.scope(|ui| {
                    ui.set_max_width(theme::MEASURE);
                    review_body(ui, app, item, editing, action);
                });
            }
        }

        if !editing {
            ui.add_space(theme::SPACE_MD);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, "Approve").clicked() {
                    *action = Some(Action::Approve(item.clone()));
                }
                if widgets::secondary_button(ui, "Edit").clicked() {
                    *action = Some(Action::Edit(item.clone()));
                }
                if widgets::ghost_button(ui, "Open source").clicked() {
                    *action = Some(Action::Open(item.clone()));
                }
            });
        }
    });
}

fn review_body(
    ui: &mut egui::Ui,
    app: &mut LoreApp,
    item: &ReviewItem,
    editing: bool,
    action: &mut Option<Action>,
) {
    if editing {
        if let Some(draft) = &item.draft
            && draft != &item.text
        {
            ui.label(
                RichText::new(format!("AI draft: {draft}"))
                    .size(theme::FONT_CAPTION)
                    .line_height(Some(theme::FONT_CAPTION * 1.4))
                    .color(theme::TEXT_SOFT),
            );
            ui.add_space(4.0);
        }
        ui.add(
            egui::TextEdit::multiline(&mut app.review_draft)
                .desired_rows(5)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, "Save").clicked() {
                *action = Some(Action::Save(item.clone(), app.review_draft.clone()));
            }
            if widgets::secondary_button(ui, "Cancel").clicked() {
                *action = Some(Action::Cancel);
            }
        });
    } else {
        ui.label(
            RichText::new(&item.text)
                .size(theme::FONT_BODY)
                .line_height(Some(theme::FONT_BODY * 1.55))
                .color(theme::TEXT),
        );
        if let Some(draft) = &item.draft
            && draft != &item.text
        {
            ui.add_space(theme::SPACE_SM);
            ui.label(
                RichText::new(format!("AI draft: {draft}"))
                    .size(theme::FONT_CAPTION)
                    .line_height(Some(theme::FONT_CAPTION * 1.5))
                    .color(theme::TEXT_SOFT),
            );
            if widgets::secondary_button(ui, "Restore AI draft").clicked() {
                *action = Some(Action::Restore(item.clone()));
            }
        }
    }
}

fn suggestion_card(ui: &mut egui::Ui, item: &SuggestionItem, action: &mut Option<Action>) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width().min(1100.0));
        ui.horizontal(|ui| {
            let (label, color) = match item.kind {
                SuggestionKind::Tag => ("curriculum tag", theme::ACCENT),
                SuggestionKind::Proposal => ("assistant proposal", theme::PURPLE),
            };
            widgets::badge(ui, label, color, theme::tint(color, 0x20));
            ui.label(
                RichText::new(&item.headline)
                    .size(theme::FONT_BODY)
                    .strong(),
            );
        });
        ui.label(
            RichText::new(&item.detail)
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, "Approve").clicked() {
                *action = Some(Action::ApproveSuggestion(item.clone()));
            }
            if widgets::secondary_button(ui, "Reject").clicked() {
                *action = Some(Action::RejectSuggestion(item.clone()));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedding_only_candidates_cannot_enter_bulk_approval() {
        let mut item = SuggestionItem {
            kind: SuggestionKind::Tag,
            source: "embedding".into(),
            book_slug: "book".into(),
            headline: String::new(),
            detail: String::new(),
            unit_id: String::new(),
            node_id: String::new(),
            proposal_id: String::new(),
        };
        assert!(!bulk_eligible(&item));
        item.source = "rule+embedding".into();
        assert!(bulk_eligible(&item));
        item.source = "rule".into();
        assert!(bulk_eligible(&item));
    }

    #[test]
    fn changed_caption_cannot_be_approved_from_a_stale_queue() {
        let dir = tempfile::tempdir().unwrap();
        let vault = lore_core::Vault::open(dir.path()).unwrap();
        let store = lore_core::Store::open(vault.db_path()).unwrap();
        let book = lore_core::Book::new("book", "Book", None, "English", Some(7), "en", "test");
        let id = store.upsert_book(&book).unwrap();
        std::fs::create_dir_all(vault.book_dir("book")).unwrap();
        let mut figure = lore_core::FigureRow {
            figure_id: "figure".into(),
            page: 1,
            path: "image.png".into(),
            width: 1,
            height: 1,
            caption: Some("Original".into()),
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: true,
            provenance: Default::default(),
        };
        let path = vault.book_dir("book").join("figures.json");
        lore_core::write_figures(&path, std::slice::from_ref(&figure)).unwrap();
        let item = ReviewItem {
            kind: ReviewKind::Figure,
            key: "figure:book:figure".into(),
            book_id: id,
            book_title: "Book".into(),
            ref_id: "figure".into(),
            title: "Figure".into(),
            badge: "figure".into(),
            pages: "1".into(),
            order: 1,
            text: "Original".into(),
            draft: None,
            image: None,
        };
        assert!(content_is_current(&vault, &store, &item).unwrap());
        figure.caption = Some("Changed".into());
        lore_core::write_figures(&path, &[figure]).unwrap();
        assert!(!content_is_current(&vault, &store, &item).unwrap());
    }
}
