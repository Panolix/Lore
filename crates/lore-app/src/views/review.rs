use egui::{Align, Layout, RichText, ScrollArea};

use crate::app::{
    DetailTab, LoreApp, ReviewItem, ReviewKind, ReviewMode, Screen, SuggestionItem, SuggestionKind,
};
use crate::theme;
use crate::widgets;

enum Action {
    Refresh,
    Approve(ReviewItem),
    ApproveAll,
    Edit(ReviewItem),
    Save(ReviewItem, String),
    Restore(ReviewItem),
    Cancel,
    Open(ReviewItem),
    ApproveSuggestion(SuggestionItem),
    RejectSuggestion(SuggestionItem),
    RefreshSuggestions,
}

impl LoreApp {
    /// Collect every AI-generated caption or summary that has not been reviewed.
    pub(crate) fn refresh_review(&mut self) {
        let mut items = Vec::new();

        for book in &self.books {
            let base = self.vault.book_dir(&book.slug);

            if let Ok(figures) = lore_core::read_figures(&base.join("figures.json")) {
                for figure in figures {
                    if !figure.ai_generated || figure.reviewed {
                        continue;
                    }
                    let Some(caption) = figure.caption else {
                        continue;
                    };
                    items.push(ReviewItem {
                        kind: ReviewKind::Figure,
                        key: format!("figure:{}:{}", book.slug, figure.figure_id),
                        book_id: book.id,
                        book_title: book.title.clone(),
                        ref_id: figure.figure_id.clone(),
                        title: format!("Figure {}", figure.figure_id),
                        badge: "figure".to_string(),
                        pages: figure.page.to_string(),
                        order: figure.page,
                        text: caption,
                        draft: figure.ai_draft,
                        image: Some(base.join(&figure.path)),
                    });
                }
            }

            if let Ok(summaries) = lore_core::read_summaries(&base.join("summaries.json")) {
                for row in summaries {
                    if !row.ai_generated || row.reviewed || row.text.trim().is_empty() {
                        continue;
                    }
                    items.push(ReviewItem {
                        kind: ReviewKind::Summary,
                        key: format!("summary:{}:{}", book.slug, row.id),
                        book_id: book.id,
                        book_title: book.title.clone(),
                        ref_id: row.id.clone(),
                        title: row.title.clone(),
                        badge: row.level.clone(),
                        pages: row.pages.clone(),
                        order: page_start(&row.pages),
                        text: row.text,
                        draft: row.ai_draft,
                        image: None,
                    });
                }
            }
        }

        items.sort_by(|a, b| {
            a.book_title
                .to_lowercase()
                .cmp(&b.book_title.to_lowercase())
                .then(a.order.cmp(&b.order))
                .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });

        self.review_editing = None;
        self.review_items = Some(items);
    }

    pub(crate) fn refresh_suggestions(&mut self) {
        let mut items = Vec::new();

        for proposal in lore_core::read_proposals(&self.vault).unwrap_or_default() {
            if proposal.status != "pending" {
                continue;
            }
            items.push(SuggestionItem {
                kind: SuggestionKind::Proposal,
                book_slug: proposal.target.clone(),
                headline: format!("{} · {}", proposal.task, proposal.target),
                detail: proposal.after.to_string(),
                unit_id: String::new(),
                node_id: String::new(),
                proposal_id: proposal.id,
            });
        }

        for book in &self.books {
            let file =
                lore_core::curriculum::read_tags(&self.vault, &book.slug).unwrap_or_default();
            for suggestion in file.suggestions {
                if suggestion.status != "suggested" {
                    continue;
                }
                items.push(SuggestionItem {
                    kind: SuggestionKind::Tag,
                    book_slug: book.slug.clone(),
                    headline: format!("{} · {}", suggestion.label, book.title),
                    detail: format!(
                        "node {} · {} unit(s) · score {:.2} · {}",
                        suggestion.node_id,
                        suggestion.unit_count.max(1),
                        suggestion.score,
                        suggestion.section_key.replace('\u{1f}', " / ")
                    ),
                    unit_id: suggestion.unit_id,
                    node_id: suggestion.node_id,
                    proposal_id: String::new(),
                });
            }
        }

        self.suggestion_items = Some(items);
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
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                let suggestions = self.suggestion_items.clone().unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Review").size(theme::FONT_DISPLAY).strong());
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(if self.review_mode == ReviewMode::Content {
                                "AI-generated captions and summaries that have not been approved. Approve, edit, or open the source."
                            } else {
                                "Curriculum tag suggestions and local assistant proposals. Nothing is applied until you approve it."
                            })
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.review_mode == ReviewMode::Content {
                            if ui.button("Refresh").clicked() {
                                action = Some(Action::Refresh);
                            }
                            if !items.is_empty()
                                && widgets::primary_button(
                                    ui,
                                    format!("Approve all ({})", items.len()),
                                )
                                .clicked()
                            {
                                action = Some(Action::ApproveAll);
                            }
                        } else if ui.button("Refresh").clicked() {
                            action = Some(Action::RefreshSuggestions);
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
                        widgets::pill(
                            ui,
                            &format!(
                                "{} open",
                                if self.review_mode == ReviewMode::Content {
                                    items.len()
                                } else {
                                    suggestions.len()
                                }
                            ),
                            theme::AMBER,
                            theme::PANEL,
                        );
                    });
                });

                ui.add_space(14.0);

                if self.review_mode == ReviewMode::Suggestions {
                    if suggestions.is_empty() {
                        widgets::empty_state(
                            ui,
                            "Nothing to review",
                            "Run `lore tags suggest` or `lore assist run` to create suggestions.",
                        );
                        return;
                    }
                    ScrollArea::vertical()
                        .id_salt("suggestion-queue")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for item in &suggestions {
                                suggestion_card(ui, item, &mut action);
                                ui.add_space(10.0);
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
                            ui.add_space(10.0);
                        }
                    });
            });

        let Some(action) = action else {
            return;
        };

        match action {
            Action::Refresh => {
                self.review_items = None;
            }
            Action::Approve(item) => {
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
            Action::ApproveAll => {
                let items = self.review_items.take().unwrap_or_default();
                let total = items.len();
                let mut approved = 0usize;
                let mut failed = 0usize;
                for item in items {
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
                        let proposals = lore_core::read_proposals(&self.vault).unwrap_or_default();
                        let proposal = proposals
                            .iter()
                            .find(|proposal| proposal.id == item.proposal_id);
                        match proposal {
                            Some(proposal) => {
                                match lore_core::apply_proposal(&self.vault, &self.store, proposal)
                                {
                                    Ok(message) => {
                                        let _ = lore_core::mark_proposal(
                                            &self.vault,
                                            &item.proposal_id,
                                            "approved",
                                        );
                                        Ok(message)
                                    }
                                    Err(error) => Err(error.to_string()),
                                }
                            }
                            None => Err("proposal not found".to_string()),
                        }
                    }
                };
                match result {
                    Ok(message) => {
                        self.suggestion_items = None;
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
                        self.set_toast(message, false);
                    }
                    Err(error) => self.set_toast(error.to_string(), true),
                }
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

fn review_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    app: &mut LoreApp,
    item: &ReviewItem,
    action: &mut Option<Action>,
) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width().min(1000.0));

        ui.horizontal(|ui| {
            let (label, fg) = match item.kind {
                ReviewKind::Figure => ("figure", theme::PURPLE),
                ReviewKind::Summary => (item.badge.as_str(), theme::ACCENT),
            };
            widgets::pill(ui, label, fg, theme::PANEL_ELEVATED);
            ui.label(
                RichText::new(&item.title)
                    .size(theme::FONT_BODY + 0.5)
                    .strong(),
            );
            ui.label(
                RichText::new(format!("{} · p. {}", item.book_title, item.pages))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Open source").clicked() {
                    *action = Some(Action::Open(item.clone()));
                }
                if ui.button("Edit").clicked() {
                    *action = Some(Action::Edit(item.clone()));
                }
                if widgets::primary_button(ui, "Approve").clicked() {
                    *action = Some(Action::Approve(item.clone()));
                }
            });
        });

        ui.add_space(8.0);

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
                        ui.add_space(8.0);
                    }
                    ui.vertical(|ui| {
                        review_body(ui, app, item, editing, action);
                    });
                });
            }
            (None, _) => {
                review_body(ui, app, item, editing, action);
            }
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
            if ui.button("Save").clicked() {
                *action = Some(Action::Save(item.clone(), app.review_draft.clone()));
            }
            if ui.button("Cancel").clicked() {
                *action = Some(Action::Cancel);
            }
        });
    } else {
        ui.label(
            RichText::new(&item.text)
                .size(theme::FONT_SMALL)
                .line_height(Some(theme::FONT_SMALL * 1.45))
                .color(theme::TEXT),
        );
        if let Some(draft) = &item.draft
            && draft != &item.text
        {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("AI draft: {draft}"))
                    .size(theme::FONT_CAPTION)
                    .line_height(Some(theme::FONT_CAPTION * 1.4))
                    .color(theme::TEXT_SOFT),
            );
            if ui.button("Restore AI draft").clicked() {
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

fn page_start(pages: &str) -> u32 {
    pages
        .split('-')
        .next()
        .and_then(|page| page.trim().parse().ok())
        .unwrap_or(0)
}
