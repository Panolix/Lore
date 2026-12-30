use egui::{RichText, ScrollArea};

use crate::app::{
    DetailTab, LoreApp, ReviewConfirmation, ReviewItem, ReviewKind, ReviewMode, Screen,
    SuggestionItem, SuggestionKind,
};
use crate::i18n::{self, t};
use crate::review_writes;
use crate::theme;
use crate::vault_worker::VaultOutcome;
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
    RecoverProposal(lore_core::Proposal, bool),
    RefreshSuggestions,
}

impl LoreApp {
    fn review_approval_dialog(&mut self, ctx: &egui::Context) -> Option<Action> {
        let lang = self.ui_language;
        let confirmation = self.review_confirmation.take()?;
        let count = match &confirmation {
            ReviewConfirmation::Content(items) => items.len(),
            ReviewConfirmation::Suggestions(items) => items.len(),
        };
        let mut open = true;
        let mut approve = false;
        let mut cancel = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let dialog_title = match lang {
            i18n::UiLanguage::De => format!("{count} Einträge freigeben?"),
            i18n::UiLanguage::En => format!("Approve {count} items?"),
        };
        widgets::dialog(
            ctx,
            "review-bulk-confirmation",
            &dialog_title,
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Die Freigabe markiert diese Einträge als geprüft. Erst bestätigen, wenn Inhalt und Belege kontrolliert wurden.",
                        "Approval records these items as human-reviewed. Confirm only after checking their content and evidence.",
                    ))
                    .size(theme::FONT_BODY)
                    .color(theme::TEXT),
                );
                ui.add_space(theme::SPACE_SM);
                let detail = match &confirmation {
                    ReviewConfirmation::Content(items) => {
                        let figures = items
                            .iter()
                            .filter(|item| item.kind == ReviewKind::Figure)
                            .count();
                        let summaries = items
                            .iter()
                            .filter(|item| item.kind == ReviewKind::Summary)
                            .count();
                        let media = count - figures - summaries;
                        match lang {
                            i18n::UiLanguage::De => format!(
                                "{figures} Bildtexte · {summaries} Zusammenfassungen · {media} Medienbeschreibungen"
                            ),
                            i18n::UiLanguage::En => format!(
                                "{figures} figure captions · {summaries} summaries · {media} media descriptions"
                            ),
                        }
                    }
                    ReviewConfirmation::Suggestions(_) => t(
                        lang,
                        "Reine Embedding-Kandidaten sind ausgenommen und erfordern eine Einzelprüfung.",
                        "Embedding-only candidates are excluded and require individual review.",
                    )
                    .to_string(),
                };
                ui.label(
                    RichText::new(detail)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    approve = widgets::primary_button(
                        ui,
                        t(lang, "Freigabe bestätigen", "Confirm approval"),
                    )
                    .clicked();
                    cancel |=
                        widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked();
                });
            },
        );
        if !open {
            cancel = true;
        }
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
        let lang = self.ui_language;
        let mut action = None;

        if self.review_items.is_none() {
            self.refresh_review();
        }
        if self.suggestion_items.is_none() {
            self.refresh_suggestions();
        }
        let items = self.review_items.clone().unwrap_or_default();

        egui::CentralPanel::default()
            .frame(widgets::screen_frame())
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
                let mode = self.review_mode;
                let mut approve_all = false;
                let mut refresh = false;
                self.render_lens_header(
                    ui,
                    &[
                        (Screen::Review, t(lang, "Prüfung", "Review")),
                        (Screen::Health, t(lang, "Qualität", "Health")),
                    ],
                    Some(if mode == ReviewMode::Content {
                        t(
                            lang,
                            "KI-Bildtexte und Zusammenfassungen bleiben hier bis zur Freigabe.",
                            "AI captions and summaries stay here until you approve them.",
                        )
                    } else {
                        t(
                            lang,
                            "Tag-Vorschläge und Assistenten-Entwürfe. Nichts wird vor deiner Freigabe übernommen.",
                            "Tag suggestions and assistant proposals. Nothing is applied until approved.",
                        )
                    }),
                    |ui| {
                        if mode == ReviewMode::Content
                            && !items.is_empty()
                            && widgets::accent_soft_button(
                                ui,
                                format!("{} ({open})", t(lang, "Alle freigeben", "Approve all")),
                            )
                            .clicked()
                        {
                            approve_all = true;
                        }
                        if widgets::ghost_button(ui, t(lang, "Aktualisieren", "Refresh")).clicked() {
                            refresh = true;
                        }
                    },
                );
                if approve_all {
                    self.review_confirmation = Some(ReviewConfirmation::Content(items.clone()));
                }
                if refresh {
                    action = Some(if mode == ReviewMode::Content {
                        Action::Refresh
                    } else {
                        Action::RefreshSuggestions
                    });
                }

                widgets::content_wide(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                        if widgets::chip(
                            ui,
                            self.review_mode == ReviewMode::Content,
                            t(
                                lang,
                                "Bildtexte & Zusammenfassungen",
                                "Captions & Summaries",
                            ),
                        )
                        .clicked()
                        {
                            self.review_mode = ReviewMode::Content;
                        }
                        if widgets::chip(
                            ui,
                            self.review_mode == ReviewMode::Suggestions,
                            t(lang, "Vorschläge", "Suggestions"),
                        )
                        .clicked()
                        {
                            self.review_mode = ReviewMode::Suggestions;
                        }
                    });
                    ui.add_space(theme::SPACE_SM);

                    if self.vault_work.is_slow() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(&self.vault_work.message);
                        });
                        ui.add_space(theme::SPACE_SM);
                    }

                    for error in &self.review_errors { ui.colored_label(theme::RED, error); }
                    if !self.incomplete_proposals.is_empty() {
                        widgets::card(ui, |ui| {
                            ui.colored_label(
                                theme::RED,
                                t(
                                    lang,
                                    "Ein Assistenten-Vorschlag wurde beim Übernehmen unterbrochen.",
                                    "An assistant proposal was interrupted while applying.",
                                ),
                            );
                            for proposal in &self.incomplete_proposals {
                                ui.label(format!("{} · {}", proposal.task, proposal.target));
                                ui.horizontal(|ui| {
                                    if widgets::secondary_button(
                                        ui,
                                        t(lang, "Erneut anwenden", "Retry apply"),
                                    )
                                    .clicked()
                                    {
                                        action = Some(Action::RecoverProposal(
                                            proposal.clone(),
                                            true,
                                        ));
                                    }
                                    if widgets::ghost_button(ui, t(lang, "Verwerfen…", "Dismiss…"))
                                        .clicked()
                                    {
                                        action = Some(Action::RecoverProposal(
                                            proposal.clone(),
                                            false,
                                        ));
                                    }
                                });
                            }
                            ui.label(t(
                                lang,
                                "Verwerfen schließt den Protokolleintrag, macht aber Änderungen am Ziel nicht rückgängig.",
                                "Dismiss closes the journal record; it does not undo target changes.",
                            ));
                        });
                        ui.add_space(theme::SPACE_SM);
                    }
                    if self.review_pending.is_some() && self.review_items.is_none() {
                        if crate::app::is_slow(self.review_pending_since) {
                            ui.spinner();
                            ui.label(t(lang, "Lade Prüfwarteschlange…", "Loading review queue…"));
                        }
                        return;
                    }
                    if !self.review_errors.is_empty() && items.is_empty() && no_suggestions {
                        ui.label(t(
                            lang,
                            "Einige Dateien konnten nicht gelesen werden. Prüfe die gemeldeten Dateien und klicke danach auf Aktualisieren.",
                            "Some files could not be read. Fix the reported files, then Refresh; this is not an empty review queue.",
                        ));
                        return;
                    }

                    if self.review_mode == ReviewMode::Suggestions {
                        if suggestions.is_empty() {
                            widgets::empty_state_icon(
                                ui,
                                widgets::Icon::Review,
                                t(lang, "Nichts zu prüfen", "Nothing to review"),
                                t(
                                    lang,
                                    "Öffne das Menü eines Materials und wähle Tags aus Überschriften, Lehrplan-Tags (Modell) oder Metadaten vorschlagen.",
                                    "Open a material’s menu and choose Suggest tags, Find semantic tags (model), or Suggest metadata.",
                                ),
                            );
                            return;
                        }

                        let all_books = t(lang, "Alle Materialien", "All books");
                        let current_book = self
                            .suggestion_book
                            .as_ref()
                            .and_then(|slug| {
                                book_options
                                    .iter()
                                    .find(|(candidate, _)| candidate == slug)
                                    .map(|(_, title)| title.clone())
                            })
                            .unwrap_or_else(|| all_books.to_string());
                        let current_label = widgets::truncate(&current_book, 22);
                        let headings_label =
                            format!("{} ({heading_count})", t(lang, "Überschriften", "Headings"));
                        let all_matches_label = format!(
                            "{} ({})",
                            t(lang, "Alle Treffer", "All matches"),
                            suggestions.len()
                        );
                        let eligible: Vec<_> = visible
                            .iter()
                            .filter(|item| bulk_eligible(item))
                            .cloned()
                            .collect();
                        let wide_toolbar = ui.available_width() >= 900.0;
                        let draw_filters = |ui: &mut egui::Ui,
                                            suggestion_book: &mut Option<String>,
                                            suggestion_all: &mut bool| {
                            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                            widgets::suite_combo("suggestion-book")
                                .selected_text(theme::medium_text(
                                    current_label.clone(),
                                    theme::FONT_CAPTION,
                                ))
                                .show_ui(ui, |ui| {
                                    if widgets::combo_option(
                                        ui,
                                        suggestion_book.is_none(),
                                        all_books,
                                    )
                                    .clicked()
                                    {
                                        *suggestion_book = None;
                                    }
                                    for (slug, title) in &book_options {
                                        if widgets::combo_option(
                                            ui,
                                            suggestion_book.as_ref() == Some(slug),
                                            widgets::truncate(title, 40),
                                        )
                                        .clicked()
                                        {
                                            *suggestion_book = Some(slug.clone());
                                        }
                                    }
                                });
                            if widgets::chip(ui, !*suggestion_all, &headings_label).clicked() {
                                *suggestion_all = false;
                            }
                            if widgets::chip(ui, *suggestion_all, &all_matches_label).clicked() {
                                *suggestion_all = true;
                            }
                        };
                        let draw_actions = |ui: &mut egui::Ui,
                                            review_confirmation: &mut Option<ReviewConfirmation>,
                                            action: &mut Option<Action>| {
                            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                            if !eligible.is_empty()
                                && widgets::accent_soft_button(
                                    ui,
                                    format!(
                                        "{} ({})",
                                        t(lang, "Angezeigte freigeben", "Approve shown"),
                                        eligible.len()
                                    ),
                                )
                                .clicked()
                            {
                                *review_confirmation =
                                    Some(ReviewConfirmation::Suggestions(eligible.clone()));
                            }
                            if !visible.is_empty()
                                && widgets::ghost_button(
                                    ui,
                                    t(lang, "Angezeigte ablehnen", "Reject shown"),
                                )
                                .clicked()
                            {
                                *action = Some(Action::Bulk(visible.clone(), false));
                            }
                        };

                        if wide_toolbar {
                            ui.horizontal(|ui| {
                                draw_filters(
                                    ui,
                                    &mut self.suggestion_book,
                                    &mut self.suggestion_all,
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        draw_actions(
                                            ui,
                                            &mut self.review_confirmation,
                                            &mut action,
                                        );
                                    },
                                );
                            });
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                draw_filters(
                                    ui,
                                    &mut self.suggestion_book,
                                    &mut self.suggestion_all,
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        draw_actions(
                                            ui,
                                            &mut self.review_confirmation,
                                            &mut action,
                                        );
                                    },
                                );
                            });
                        }
                        ui.add_space(theme::SPACE_MD);

                        if visible.is_empty() {
                            widgets::empty_state_icon(
                                ui,
                                widgets::Icon::Review,
                                t(lang, "Keine Überschriften-Treffer", "No heading matches"),
                                t(
                                    lang,
                                    "Wechsle zu „Alle Treffer“, um Vorschläge aus dem Text oder vom Modell zu sehen.",
                                    "Switch to All matches to see suggestions inferred from the text.",
                                ),
                            );
                            return;
                        }

                        ScrollArea::vertical()
                            .id_salt("suggestion-queue")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for item in &visible {
                                    suggestion_card(ui, item, &mut action, lang);
                                    ui.add_space(theme::SPACE_MD);
                                }
                            });
                        return;
                    }

                    if items.is_empty() {
                        widgets::empty_state_icon(
                            ui,
                            widgets::Icon::Review,
                            t(lang, "Nichts zu prüfen", "Nothing to review"),
                            t(
                                lang,
                                "Erzeugte Bildbeschreibungen und Zusammenfassungen erscheinen hier bis zur Freigabe.",
                                "Generated captions and summaries appear here until they are approved.",
                            ),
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
                self.start_review_approve(item);
            }
            Action::ApproveAll(items) => {
                self.start_review_approve_all(items);
            }
            Action::RefreshSuggestions => {
                self.suggestion_items = None;
            }
            Action::ApproveSuggestion(item) => {
                self.start_suggestion(item, true);
            }
            Action::RejectSuggestion(item) => {
                self.start_suggestion(item, false);
            }
            Action::Bulk(items, approve) => {
                self.start_suggestion_bulk(items, approve);
            }
            Action::RecoverProposal(proposal, retry) => {
                self.start_recover_proposal(proposal, retry);
            }
            Action::Edit(item) => {
                self.review_editing = Some(item.key.clone());
                self.review_draft = item.text.clone();
            }
            Action::Save(item, text) => {
                self.start_review_save(item, text);
            }
            Action::Cancel => {
                self.review_editing = None;
            }
            Action::Restore(item) => {
                self.start_review_restore(item);
            }
            Action::Open(item) => {
                let (tab, open_figure) = match item.kind {
                    ReviewKind::Figure => (DetailTab::Figures, Some(item.ref_id.clone())),
                    ReviewKind::Summary => (DetailTab::Summaries, None),
                    ReviewKind::MediaDescription => (DetailTab::Text, None),
                };
                self.open_review_target(item.book_id, tab, open_figure);
            }
        }
    }

    fn start_review_approve(&mut self, item: ReviewItem) {
        let lang = self.ui_language;
        let is_summary = item.kind == ReviewKind::Summary;
        self.submit_vault(
            t(lang, "Prüfeintrag wird freigegeben…", "Approving review item…"),
            move |vault, store, _ctx| {
                if !review_writes::content_is_current(vault, store, &item)
                    .map_err(|error| error.to_string())?
                {
                    return Err(t(
                        lang,
                        "Prüfeintrag wurde geändert oder ist nicht verfügbar; bitte zuerst aktualisieren",
                        "Review item changed or is unavailable; refresh before approving",
                    )
                    .to_string());
                }
                let book = store
                    .get_book(item.book_id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| t(lang, "Material nicht gefunden", "book not found").to_string())?;
                match item.kind {
                    ReviewKind::Figure => {
                        review_writes::approve_figure(vault, store, &book, &item.ref_id)?
                    }
                    ReviewKind::Summary => {
                        review_writes::review_summary_file(vault, &book, &item.ref_id, None)?
                    }
                    ReviewKind::MediaDescription => {
                        review_writes::approve_media_description(vault, store, &book, &item.ref_id)?
                    }
                }
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: match item.kind {
                        ReviewKind::Summary => {
                            t(lang, "Zusammenfassung freigegeben", "Summary approved").to_string()
                        }
                        ReviewKind::MediaDescription => {
                            t(lang, "Medienbeschreibung freigegeben", "Media description approved")
                                .to_string()
                        }
                        ReviewKind::Figure => {
                            t(lang, "Bildbeschreibung freigegeben", "Figure description approved")
                                .to_string()
                        }
                    },
                    reload: false,
                    review_dirty: true,
                    catalog_dirty: is_summary,
                    search_dirty: false,
                })
            },
        );
    }

    fn start_review_approve_all(&mut self, items: Vec<ReviewItem>) {
        let lang = self.ui_language;
        let total = items.len();
        if total == 0 {
            return;
        }
        let start_msg = match lang {
            i18n::UiLanguage::De => format!("{total} Einträge werden freigegeben…"),
            i18n::UiLanguage::En => format!("Approving {total} items…"),
        };
        self.submit_vault(start_msg, move |vault, store, ctx| {
            let mut changed = 0usize;
            let mut failed = 0usize;
            for (index, item) in items.into_iter().enumerate() {
                if !ctx.is_current() {
                    break;
                }
                ctx.progress(
                    Some(index as f32 / total as f32),
                    match lang {
                        i18n::UiLanguage::De => format!("gebe frei {}/{}", index + 1, total),
                        i18n::UiLanguage::En => format!("approving {}/{}", index + 1, total),
                    },
                );
                if !review_writes::content_is_current(vault, store, &item).unwrap_or(false) {
                    failed += 1;
                    continue;
                }
                let Some(book) = store
                    .get_book(item.book_id)
                    .map_err(|error| error.to_string())?
                else {
                    failed += 1;
                    continue;
                };
                let result = match item.kind {
                    ReviewKind::Figure => {
                        review_writes::approve_figure(vault, store, &book, &item.ref_id)
                    }
                    ReviewKind::Summary => {
                        review_writes::review_summary_file(vault, &book, &item.ref_id, None)
                    }
                    ReviewKind::MediaDescription => {
                        review_writes::approve_media_description(vault, store, &book, &item.ref_id)
                    }
                };
                if result.is_ok() {
                    changed += 1;
                } else {
                    failed += 1;
                }
            }
            Ok(VaultOutcome {
                changed,
                failed,
                message: match lang {
                    i18n::UiLanguage::De => {
                        format!("{changed} von {total} freigegeben; {failed} fehlgeschlagen")
                    }
                    i18n::UiLanguage::En => {
                        format!("Approved {changed} of {total}; {failed} failed")
                    }
                },
                reload: true,
                review_dirty: true,
                catalog_dirty: true,
                search_dirty: false,
            })
        });
    }

    fn start_review_save(&mut self, item: ReviewItem, text: String) {
        let lang = self.ui_language;
        let text = text.trim().to_string();
        if text.is_empty() {
            self.set_toast(
                t(lang, "Text darf nicht leer sein", "Text cannot be empty"),
                true,
            );
            return;
        }
        let is_summary = item.kind == ReviewKind::Summary;
        self.submit_vault(
            t(lang, "Prüfeintrag wird gespeichert…", "Saving review item…"),
            move |vault, store, _ctx| {
                if !review_writes::content_is_current(vault, store, &item)
                    .map_err(|error| error.to_string())?
                {
                    return Err(t(
                        lang,
                        "Prüfeintrag wurde geändert oder ist nicht verfügbar; bitte zuerst aktualisieren",
                        "Review item changed or is unavailable; refresh before saving",
                    )
                    .to_string());
                }
                let book = store
                    .get_book(item.book_id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| t(lang, "Material nicht gefunden", "book not found").to_string())?;
                match item.kind {
                    ReviewKind::Figure => {
                        review_writes::save_figure_text(vault, store, &book, &item.ref_id, &text)?
                    }
                    ReviewKind::Summary => {
                        review_writes::review_summary_file(vault, &book, &item.ref_id, Some(&text))?
                    }
                    ReviewKind::MediaDescription => review_writes::save_media_description(
                        vault,
                        store,
                        &book,
                        &item.ref_id,
                        &text,
                    )?,
                }
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: match item.kind {
                        ReviewKind::Summary => {
                            t(lang, "Zusammenfassung gespeichert", "Summary saved").to_string()
                        }
                        ReviewKind::MediaDescription => {
                            t(lang, "Medienbeschreibung gespeichert", "Media description saved")
                                .to_string()
                        }
                        ReviewKind::Figure => {
                            t(lang, "Bildbeschreibung gespeichert", "Figure description saved")
                                .to_string()
                        }
                    },
                    reload: false,
                    review_dirty: true,
                    catalog_dirty: is_summary,
                    search_dirty: false,
                })
            },
        );
    }

    fn start_review_restore(&mut self, item: ReviewItem) {
        let lang = self.ui_language;
        let is_summary = item.kind == ReviewKind::Summary;
        self.submit_vault(
            t(
                lang,
                "KI-Entwurf wird wiederhergestellt…",
                "Restoring AI draft…",
            ),
            move |vault, store, _ctx| {
                let book = store
                    .get_book(item.book_id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| {
                        t(lang, "Material nicht gefunden", "book not found").to_string()
                    })?;
                match item.kind {
                    ReviewKind::Figure => {
                        review_writes::restore_figure_draft(vault, store, &book, &item.ref_id)?
                    }
                    ReviewKind::Summary => {
                        review_writes::restore_summary_file(vault, &book, &item.ref_id)?
                    }
                    ReviewKind::MediaDescription => {
                        review_writes::restore_media_description(vault, store, &book, &item.ref_id)?
                    }
                }
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: match item.kind {
                        ReviewKind::Summary => {
                            t(lang, "KI-Entwurf wiederhergestellt", "AI draft restored").to_string()
                        }
                        ReviewKind::MediaDescription => t(
                            lang,
                            "Medienbeschreibung auf Entwurf zurückgesetzt",
                            "Media description returned to draft",
                        )
                        .to_string(),
                        ReviewKind::Figure => {
                            t(lang, "KI-Entwurf wiederhergestellt", "AI draft restored").to_string()
                        }
                    },
                    reload: false,
                    review_dirty: true,
                    catalog_dirty: is_summary,
                    search_dirty: false,
                })
            },
        );
    }

    fn start_suggestion(&mut self, item: SuggestionItem, approve: bool) {
        let lang = self.ui_language;
        let is_proposal = item.kind == SuggestionKind::Proposal;
        self.submit_vault(
            if approve {
                t(lang, "Vorschlag wird übernommen…", "Approving suggestion…")
            } else {
                t(lang, "Vorschlag wird abgelehnt…", "Rejecting suggestion…")
            },
            move |vault, store, _ctx| {
                let changed = match item.kind {
                    SuggestionKind::Tag => {
                        let result = if approve {
                            lore_core::approve_tag(
                                vault,
                                store,
                                &item.book_slug,
                                &item.unit_id,
                                &item.node_id,
                            )
                        } else {
                            lore_core::decide_tag(
                                vault,
                                &item.book_slug,
                                &item.unit_id,
                                &item.node_id,
                                "rejected",
                            )
                        };
                        result.map_err(|error| error.to_string())?
                    }
                    SuggestionKind::Proposal => {
                        if approve {
                            lore_core::assist::approve(vault, store, &item.proposal_id)
                                .map(|_| true)
                                .map_err(|error| error.to_string())?
                        } else {
                            lore_core::mark_proposal(vault, &item.proposal_id, "rejected")
                                .map_err(|error| error.to_string())?
                        }
                    }
                };
                if !changed {
                    return Err(t(
                        lang,
                        "Vorschlag existiert nicht mehr",
                        "Suggestion no longer exists",
                    )
                    .to_string());
                }
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: if approve {
                        t(lang, "Vorschlag übernommen", "Suggestion approved").to_string()
                    } else {
                        t(lang, "Vorschlag abgelehnt", "Suggestion rejected").to_string()
                    },
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: is_proposal || item.kind == SuggestionKind::Tag,
                    search_dirty: true,
                })
            },
        );
    }

    fn start_suggestion_bulk(&mut self, items: Vec<SuggestionItem>, approve: bool) {
        let lang = self.ui_language;
        let total = items.len();
        if total == 0 {
            return;
        }
        let start_msg = match (lang, approve) {
            (i18n::UiLanguage::De, true) => format!("{total} Vorschläge werden übernommen…"),
            (i18n::UiLanguage::De, false) => format!("{total} Vorschläge werden abgelehnt…"),
            (i18n::UiLanguage::En, true) => format!("Approving {total} suggestions…"),
            (i18n::UiLanguage::En, false) => format!("Rejecting {total} suggestions…"),
        };
        self.submit_vault(start_msg, move |vault, store, ctx| {
            let mut changed = 0usize;
            let mut failed = 0usize;
            for (index, item) in items.into_iter().enumerate() {
                if !ctx.is_current() {
                    break;
                }
                ctx.progress(
                    Some(index as f32 / total as f32),
                    match (lang, approve) {
                        (i18n::UiLanguage::De, true) => {
                            format!("übernehme {}/{}", index + 1, total)
                        }
                        (i18n::UiLanguage::De, false) => {
                            format!("lehne ab {}/{}", index + 1, total)
                        }
                        (i18n::UiLanguage::En, true) => {
                            format!("approving {}/{}", index + 1, total)
                        }
                        (i18n::UiLanguage::En, false) => {
                            format!("rejecting {}/{}", index + 1, total)
                        }
                    },
                );
                let result: Result<(), String> = match item.kind {
                    SuggestionKind::Tag => {
                        let result = if approve {
                            lore_core::approve_tag(
                                vault,
                                store,
                                &item.book_slug,
                                &item.unit_id,
                                &item.node_id,
                            )
                        } else {
                            lore_core::decide_tag(
                                vault,
                                &item.book_slug,
                                &item.unit_id,
                                &item.node_id,
                                "rejected",
                            )
                        };
                        result
                            .map_err(|error| error.to_string())
                            .and_then(|changed| {
                                changed.then_some(()).ok_or_else(|| {
                                    t(
                                        lang,
                                        "Vorschlag existiert nicht mehr",
                                        "suggestion no longer exists",
                                    )
                                    .to_string()
                                })
                            })
                    }
                    SuggestionKind::Proposal => {
                        if approve {
                            lore_core::assist::approve(vault, store, &item.proposal_id)
                                .map(|_| ())
                                .map_err(|error| error.to_string())
                        } else {
                            lore_core::mark_proposal(vault, &item.proposal_id, "rejected")
                                .map_err(|error| error.to_string())
                                .and_then(|changed| {
                                    changed.then_some(()).ok_or_else(|| {
                                        t(
                                            lang,
                                            "Vorschlag existiert nicht mehr",
                                            "proposal no longer exists",
                                        )
                                        .to_string()
                                    })
                                })
                        }
                    }
                };
                if result.is_ok() {
                    changed += 1;
                } else {
                    failed += 1;
                }
            }
            Ok(VaultOutcome {
                changed,
                failed,
                message: match (lang, approve) {
                    (i18n::UiLanguage::De, true) => {
                        format!("{changed} von {total} Vorschlägen übernommen")
                    }
                    (i18n::UiLanguage::De, false) => {
                        format!("{changed} von {total} Vorschlägen abgelehnt")
                    }
                    (i18n::UiLanguage::En, true) => {
                        format!("Approved {changed} of {total} suggestions")
                    }
                    (i18n::UiLanguage::En, false) => {
                        format!("Rejected {changed} of {total} suggestions")
                    }
                },
                reload: true,
                review_dirty: true,
                catalog_dirty: true,
                search_dirty: true,
            })
        });
    }

    pub(crate) fn start_figure_approve_write(&mut self, book: lore_core::Book, figure_id: String) {
        let lang = self.ui_language;
        self.submit_vault(
            t(lang, "Abbildung wird freigegeben…", "Approving figure…"),
            move |vault, store, _ctx| {
                review_writes::approve_figure(vault, store, &book, &figure_id)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(
                        lang,
                        "Bildbeschreibung freigegeben",
                        "Figure description approved",
                    )
                    .into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: false,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_figure_save_write(
        &mut self,
        book: lore_core::Book,
        figure_id: String,
        text: String,
    ) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Bildbeschreibung wird gespeichert…",
                "Saving figure description…",
            ),
            move |vault, store, _ctx| {
                review_writes::save_figure_text(vault, store, &book, &figure_id, &text)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(
                        lang,
                        "Bildbeschreibung gespeichert",
                        "Figure description saved",
                    )
                    .into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: false,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_figure_restore_write(&mut self, book: lore_core::Book, figure_id: String) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Bildentwurf wird wiederhergestellt…",
                "Restoring figure draft…",
            ),
            move |vault, store, _ctx| {
                review_writes::restore_figure_draft(vault, store, &book, &figure_id)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(lang, "KI-Entwurf wiederhergestellt", "AI draft restored").into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: false,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_figure_revision_write(
        &mut self,
        book: lore_core::Book,
        figure_id: String,
        index: usize,
    ) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Version wird wiederhergestellt…",
                "Restoring figure revision…",
            ),
            move |vault, store, _ctx| {
                review_writes::restore_figure_revision(vault, store, &book, &figure_id, index)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(lang, "Version wiederhergestellt", "Revision restored").into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: false,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_summary_approve_write(&mut self, book: lore_core::Book, id: String) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Zusammenfassung wird freigegeben…",
                "Approving summary…",
            ),
            move |vault, _store, _ctx| {
                review_writes::review_summary_file(vault, &book, &id, None)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(lang, "Zusammenfassung freigegeben", "Summary approved").into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: true,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_summary_save_write(
        &mut self,
        book: lore_core::Book,
        id: String,
        text: String,
    ) {
        let lang = self.ui_language;
        self.submit_vault(
            t(lang, "Zusammenfassung wird gespeichert…", "Saving summary…"),
            move |vault, _store, _ctx| {
                review_writes::review_summary_file(vault, &book, &id, Some(&text))?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(lang, "Zusammenfassung gespeichert", "Summary saved").into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: true,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_summary_restore_write(&mut self, book: lore_core::Book, id: String) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Zusammenfassungsentwurf wird wiederhergestellt…",
                "Restoring summary draft…",
            ),
            move |vault, _store, _ctx| {
                review_writes::restore_summary_file(vault, &book, &id)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(lang, "KI-Entwurf wiederhergestellt", "AI draft restored").into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: true,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn start_summary_revision_write(
        &mut self,
        book: lore_core::Book,
        id: String,
        index: usize,
    ) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Version wird wiederhergestellt…",
                "Restoring summary revision…",
            ),
            move |vault, _store, _ctx| {
                review_writes::restore_summary_revision(vault, &book, &id, index)?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message: t(lang, "Version wiederhergestellt", "Revision restored").into(),
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: true,
                    search_dirty: false,
                })
            },
        );
    }

    fn start_recover_proposal(&mut self, proposal: lore_core::Proposal, retry: bool) {
        let lang = self.ui_language;
        self.submit_vault(
            if retry {
                t(
                    lang,
                    "Unterbrochener Vorschlag wird erneut angewendet…",
                    "Retrying interrupted proposal…",
                )
            } else {
                t(
                    lang,
                    "Unterbrochener Vorschlag wird verworfen…",
                    "Dismissing interrupted proposal…",
                )
            },
            move |vault, store, _ctx| {
                let action = if retry {
                    lore_core::ProposalRecovery::Retry
                } else {
                    lore_core::ProposalRecovery::Dismiss
                };
                let message = lore_core::recover_proposal(vault, store, &proposal.id, action)
                    .map_err(|error| error.to_string())?;
                Ok(VaultOutcome {
                    changed: 1,
                    failed: 0,
                    message,
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: retry,
                    search_dirty: retry,
                })
            },
        );
    }
}

fn bulk_eligible(item: &SuggestionItem) -> bool {
    item.kind == SuggestionKind::Proposal || item.source != "embedding"
}

fn review_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    app: &mut LoreApp,
    item: &ReviewItem,
    action: &mut Option<Action>,
) {
    let lang = app.ui_language;
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        let label_owned = match item.kind {
            ReviewKind::Figure => t(lang, "Abbildung", "figure").to_string(),
            ReviewKind::Summary | ReviewKind::MediaDescription => {
                i18n::kind_badge_label(lang, &item.badge)
            }
        };
        let fg = match item.kind {
            ReviewKind::Figure => theme::PURPLE,
            ReviewKind::Summary | ReviewKind::MediaDescription => theme::ACCENT,
        };

        ui.horizontal(|ui| {
            widgets::pill(ui, &label_owned, fg, theme::tint(fg, 0x22));
            ui.label(theme::semibold_text(&item.title, theme::FONT_H2).color(theme::TEXT));
        });
        ui.add_space(theme::SPACE_XS);
        ui.label(
            RichText::new(format!(
                "{} · {} {}",
                item.book_title,
                t(lang, "S.", "p."),
                item.pages
            ))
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
                if widgets::accent_soft_button(ui, t(lang, "Freigeben", "Approve")).clicked() {
                    *action = Some(Action::Approve(item.clone()));
                }
                if widgets::secondary_button(ui, t(lang, "Bearbeiten", "Edit")).clicked() {
                    *action = Some(Action::Edit(item.clone()));
                }
                if widgets::ghost_button(ui, t(lang, "Quelle öffnen", "Open source")).clicked() {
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
    let lang = app.ui_language;
    if editing {
        if let Some(draft) = &item.draft
            && draft != &item.text
        {
            ui.label(
                RichText::new(format!("{}: {draft}", t(lang, "KI-Entwurf", "AI draft")))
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
            if widgets::accent_soft_button(ui, t(lang, "Speichern", "Save")).clicked() {
                *action = Some(Action::Save(item.clone(), app.review_draft.clone()));
            }
            if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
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
                RichText::new(format!("{}: {draft}", t(lang, "KI-Entwurf", "AI draft")))
                    .size(theme::FONT_CAPTION)
                    .line_height(Some(theme::FONT_CAPTION * 1.5))
                    .color(theme::TEXT_SOFT),
            );
            if widgets::secondary_button(
                ui,
                t(lang, "KI-Entwurf wiederherstellen", "Restore AI draft"),
            )
            .clicked()
            {
                *action = Some(Action::Restore(item.clone()));
            }
        }
    }
}

fn suggestion_card(
    ui: &mut egui::Ui,
    item: &SuggestionItem,
    action: &mut Option<Action>,
    lang: i18n::UiLanguage,
) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (label, color) = match item.kind {
                SuggestionKind::Tag => (t(lang, "Lehrplan-Tag", "curriculum tag"), theme::ACCENT),
                SuggestionKind::Proposal => (
                    t(lang, "Assistentenvorschlag", "assistant proposal"),
                    theme::PURPLE,
                ),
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
            if widgets::accent_soft_button(ui, t(lang, "Übernehmen", "Approve")).clicked() {
                *action = Some(Action::ApproveSuggestion(item.clone()));
            }
            if widgets::secondary_button(ui, t(lang, "Ablehnen", "Reject")).clicked() {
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
        assert!(review_writes::content_is_current(&vault, &store, &item).unwrap());
        figure.caption = Some("Changed".into());
        lore_core::write_figures(&path, &[figure]).unwrap();
        assert!(!review_writes::content_is_current(&vault, &store, &item).unwrap());
    }
}
