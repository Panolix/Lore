use std::path::Path;

use egui::{
    Align, Align2, CornerRadius, FontId, Layout, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, Vec2,
};
use lore_core::{Book, FigureRow, Stage, StageStatus};

use crate::app::{DetailAction, DetailTab, DetectedChapter, LoreApp};
use crate::i18n::{self, t};
use crate::images::ImageCache;
use crate::theme;
use crate::widgets::{self, Icon, badge, stage_colors, status_colors};

impl LoreApp {
    pub(crate) fn book_detail(&mut self, ui: &mut Ui, ctx: &egui::Context, book_id: i64) {
        let lang = self.ui_language;
        let Some(book) = self.books.iter().find(|book| book.id == book_id).cloned() else {
            return;
        };
        let Some(mut detail) = self.detail.take() else {
            // Keep the header & tab well locked in exact final coordinates from frame 0
            // so opening a book never jumps or flashes a raw left-side spinner.
            let fmt = lore_core::SourceFormat::from_path(Path::new(&book.source_file))
                .unwrap_or(lore_core::SourceFormat::Pdf);
            let mut loading_action = DetailAction::None;
            let mut dummy_edit = false;
            let total_w = ui.available_width();
            let back_label = t(lang, "← Bibliothek", "← Library");
            let open_label = i18n::open_source_label(lang, fmt);
            let edit_label = t(lang, "Details bearbeiten", "Edit details");
            let btn_font = FontId::new(theme::FONT_SMALL, theme::medium_family());
            let back_w = ui
                .painter()
                .layout_no_wrap(back_label.to_string(), btn_font.clone(), theme::TEXT)
                .size()
                .x
                + 24.0;
            let open_w = ui
                .painter()
                .layout_no_wrap(open_label.to_string(), btn_font.clone(), theme::TEXT)
                .size()
                .x
                + 24.0;
            let edit_w = ui
                .painter()
                .layout_no_wrap(edit_label.to_string(), btn_font, theme::TEXT)
                .size()
                .x
                + 24.0;
            let right_w = open_w + 8.0 + edit_w + 8.0 + 32.0;
            let gap = theme::SPACE_MD;
            let center_w = (total_w - back_w - right_w - gap * 2.0).max(160.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(back_w, 34.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        if widgets::secondary_button(ui, back_label).clicked() {
                            loading_action = DetailAction::Back;
                        }
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(center_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(center_w);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let format_lbl = std::path::Path::new(&book.source_file)
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| e.to_ascii_uppercase())
                                .unwrap_or_else(|| "DOC".to_string());
                            ui.label(
                                theme::medium_text(format_lbl, theme::FONT_MICRO)
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new("·")
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_SOFT),
                            );
                            let (fg, bg) = status_colors(book.status);
                            widgets::status_pill(ui, i18n::status_label(lang, book.status), fg, bg);
                        });
                        ui.add(
                            egui::Label::new(
                                theme::semibold_text(&book.title, theme::FONT_TITLE)
                                    .color(theme::TEXT),
                            )
                            .wrap(),
                        );
                        let mut meta_parts: Vec<String> = Vec::new();
                        if book.page_count > 0 {
                            meta_parts.push(format!(
                                "{} {} · {}",
                                book.page_count,
                                if book.page_count == 1 {
                                    i18n::position_name(lang, fmt)
                                } else {
                                    i18n::position_plural(lang, fmt)
                                },
                                i18n::count_passages(lang, book.chunk_count)
                            ));
                        }
                        let meta = i18n::book_meta_line(lang, &book);
                        if !meta.is_empty() {
                            meta_parts.push(meta);
                        }
                        let added: String = book.added_at.chars().take(10).collect();
                        if !added.is_empty() {
                            meta_parts.push(format!("{} {added}", t(lang, "hinzugefügt", "added")));
                        }
                        ui.label(
                            RichText::new(meta_parts.join(" · "))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 34.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_enabled_ui(false, |ui| {
                            let _ = widgets::secondary_button(ui, "•••");
                            let _ = widgets::secondary_button(ui, edit_label);
                            let _ = widgets::secondary_button(ui, open_label);
                        });
                        dummy_edit = true;
                    },
                );
            });
            let _ = dummy_edit;
            ui.add_space(theme::SPACE_SM);
            ui.horizontal(|ui| {
                egui::Frame::NONE
                    .fill(theme::BG_APP)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let _ = widgets::tab_icon(
                                ui,
                                Icon::Text,
                                i18n::reader_tab_label(lang, fmt),
                                true,
                            );
                            let _ = widgets::tab_icon(
                                ui,
                                Icon::Figures,
                                t(lang, "Abbildungen", "Figures"),
                                false,
                            );
                            let _ = widgets::tab_icon(
                                ui,
                                Icon::Summaries,
                                t(lang, "Zusammenfassungen", "Summaries"),
                                false,
                            );
                            let _ = widgets::tab_icon(
                                ui,
                                Icon::Structure,
                                t(lang, "Struktur", "Structure"),
                                false,
                            );
                        });
                    });
            });
            ui.add_space(theme::SPACE_SM);
            if let Some(error) = &self.detail_error {
                ui.colored_label(theme::RED, error);
                if widgets::secondary_button(ui, t(lang, "Erneut versuchen", "Retry")).clicked() {
                    self.select(book_id);
                }
            } else if self.detail_pending.is_some() {
                // Quiet skeleton block in the body slot (zero left-side spinner flash).
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let w = ui.available_width();
                        for frac in [0.46_f32, 0.84_f32, 0.68_f32] {
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(w * frac, 12.0), Sense::hover());
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(6), theme::BUTTON_BG);
                            ui.add_space(10.0);
                        }
                    });
            }
            if matches!(loading_action, DetailAction::Back) {
                self.selected = None;
            }
            return;
        };
        if detail.book_id != book_id {
            self.detail = Some(detail);
            return;
        }

        let source_path =
            lore_core::source_path(&self.vault.book_dir(&book.slug), &book.source_file)
                .ok()
                .filter(|path| path.is_file());
        let mut action = DetailAction::None;
        let mut copy: Option<String> = None;

        header(
            ui,
            &book,
            &mut detail,
            source_path.is_some(),
            &mut action,
            lang,
        );
        ui.add_space(theme::SPACE_SM);

        ui.horizontal(|ui| {
            egui::Frame::NONE
                .fill(theme::BG_APP)
                .stroke(Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let reader_label = i18n::reader_tab_label(lang, detail.source_format);
                        if widgets::tab_icon(
                            ui,
                            Icon::Text,
                            reader_label,
                            detail.tab == DetailTab::Text,
                        )
                        .clicked()
                        {
                            detail.tab = DetailTab::Text;
                        }
                        if widgets::tab_icon(
                            ui,
                            Icon::Figures,
                            &format!(
                                "{} ({})",
                                t(lang, "Abbildungen", "Figures"),
                                detail.figures.len()
                            ),
                            detail.tab == DetailTab::Figures,
                        )
                        .clicked()
                        {
                            detail.tab = DetailTab::Figures;
                        }
                        if widgets::tab_icon(
                            ui,
                            Icon::Summaries,
                            &format!(
                                "{} ({})",
                                t(lang, "Zusammenfassungen", "Summaries"),
                                detail.summaries.len()
                            ),
                            detail.tab == DetailTab::Summaries,
                        )
                        .clicked()
                        {
                            detail.tab = DetailTab::Summaries;
                        }
                        if widgets::tab_icon(
                            ui,
                            Icon::Structure,
                            t(lang, "Struktur", "Structure"),
                            detail.tab == DetailTab::Structure,
                        )
                        .clicked()
                        {
                            detail.tab = DetailTab::Structure;
                        }
                    });
                });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if !detail.summaries.is_empty() {
                    widgets::status_pill(
                        ui,
                        t(lang, "Zusammenfassungen bereit", "Summaries ready"),
                        theme::PURPLE,
                        theme::tint(theme::PURPLE, 0x29),
                    );
                }
                let core_done = [Stage::Extract, Stage::Chunk].iter().all(|stage| {
                    detail
                        .stages
                        .iter()
                        .find(|s| s.stage == *stage)
                        .is_some_and(|s| s.status == StageStatus::Done)
                });
                if core_done {
                    widgets::status_pill(
                        ui,
                        t(lang, "Indexiert", "Indexed"),
                        theme::GREEN,
                        theme::tint(theme::GREEN, 0x29),
                    );
                }
            });
        });
        ui.add_space(theme::SPACE_SM);
        stage_strip(ui, &detail, lang);
        ui.add_space(theme::SPACE_SM);

        let body_height = ui.available_height();
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), body_height),
            Layout::top_down(Align::Min),
            |ui| match detail.tab {
                DetailTab::Text => {
                    text_tab(
                        ui,
                        ctx,
                        &book,
                        (&self.vault, &mut self.images, lang),
                        &mut detail,
                        &mut copy,
                    );
                }
                DetailTab::Figures => figures_tab(
                    ui,
                    ctx,
                    &self.vault,
                    &mut self.images,
                    &book,
                    &mut detail,
                    lang,
                ),
                DetailTab::Summaries => summaries_tab(ui, &mut detail, lang),
                DetailTab::Structure => {
                    let detected = detail.detected_chapters.clone();
                    structure_tab(ui, &mut detail, book.page_count, &detected, lang)
                }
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
                self.set_toast(
                    t(
                        lang,
                        "Zusammenfassung darf nicht leer sein",
                        "Summary cannot be empty",
                    ),
                    true,
                );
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
            // Manual edits in the Structure tab are authoritative for the rest
            // of the book; drop any auto-seeded partial-outline coverage cap.
            detail.structure.max_page = None;
            let path = lore_core::structure_path(&self.vault.book_dir(&book.slug));
            let result =
                lore_extract::pipeline::edit_and_rechunk(&self.vault, &self.store, book.id, |_| {
                    lore_core::write_structure(&path, &detail.structure)
                });
            match result {
                Ok(outcome) => {
                    let warning = i18n::correction_warning(lang, &outcome.report);
                    detail.tab = DetailTab::Structure;
                    self.detail = Some(detail);
                    self.reload();
                    self.select(book.id);
                    self.set_toast(
                        format!(
                            "{} · {}{warning}",
                            t(lang, "Struktur gespeichert", "Structure saved"),
                            i18n::count_units(lang, outcome.chunks)
                        ),
                        !warning.is_empty(),
                    );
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
            self.set_toast(
                t(lang, "In Zwischenablage kopiert", "Copied to clipboard"),
                false,
            );
        }

        self.detail = Some(detail);

        match action {
            DetailAction::Back => {
                self.selected = None;
                self.detail = None;
            }
            DetailAction::OpenSource => {
                if let Some(path) = source_path
                    && let Err(error) = crate::app::open_file(&path)
                {
                    self.set_toast(error, true);
                }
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

fn header(
    ui: &mut Ui,
    book: &Book,
    detail: &mut crate::app::Detail,
    has_source: bool,
    action: &mut DetailAction,
    lang: i18n::UiLanguage,
) {
    // Compact single-header layout matching Target Image 2:
    // Left: [← Bibliothek] beside format/status pills, SemiBold title, 1-line metadata.
    // Right: [PDF öffnen] [Details bearbeiten] [•••].
    // Fixed column allocations keep the row snug so `right_to_left` never expands vertically.
    let total_w = ui.available_width();
    let back_label = t(lang, "← Bibliothek", "← Library");
    let open_label = i18n::open_source_label(lang, detail.source_format);
    let edit_label = t(lang, "Details bearbeiten", "Edit details");
    let btn_font = FontId::new(theme::FONT_SMALL, theme::medium_family());
    let back_w = ui
        .painter()
        .layout_no_wrap(back_label.to_string(), btn_font.clone(), theme::TEXT)
        .size()
        .x
        + 24.0;
    let open_w = ui
        .painter()
        .layout_no_wrap(open_label.to_string(), btn_font.clone(), theme::TEXT)
        .size()
        .x
        + 24.0;
    let edit_w = ui
        .painter()
        .layout_no_wrap(edit_label.to_string(), btn_font, theme::TEXT)
        .size()
        .x
        + 24.0;
    let right_w = open_w + 8.0 + edit_w + 8.0 + 32.0;
    let gap = theme::SPACE_MD;
    let center_w = (total_w - back_w - right_w - gap * 2.0).max(160.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        ui.allocate_ui_with_layout(
            Vec2::new(back_w, 34.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if widgets::secondary_button(ui, back_label)
                    .on_hover_text(t(lang, "Zurück zur Bibliothek (Esc)", "Back to Library (Esc)"))
                    .clicked()
                {
                    *action = DetailAction::Back;
                }
            },
        );

        ui.allocate_ui_with_layout(
            Vec2::new(center_w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(center_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let format_lbl = std::path::Path::new(&book.source_file)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_uppercase())
                        .unwrap_or_else(|| "DOC".to_string());
                    ui.label(
                        theme::medium_text(format_lbl, theme::FONT_MICRO).color(theme::TEXT_MUTED),
                    );
                    ui.label(RichText::new("·").size(theme::FONT_MICRO).color(theme::TEXT_SOFT));
                    let (fg, bg) = status_colors(book.status);
                    widgets::status_pill(ui, i18n::status_label(lang, book.status), fg, bg);
                });

                ui.add(
                    egui::Label::new(
                        theme::semibold_text(&book.title, theme::FONT_TITLE).color(theme::TEXT),
                    )
                    .wrap(),
                );

                let mut meta_parts: Vec<String> = Vec::new();
                if book.page_count > 0 {
                    meta_parts.push(format!(
                        "{} {} · {}",
                        book.page_count,
                        if book.page_count == 1 {
                            i18n::position_name(lang, detail.source_format)
                        } else {
                            i18n::position_plural(lang, detail.source_format)
                        },
                        i18n::count_passages(lang, book.chunk_count)
                    ));
                }
                let meta = i18n::book_meta_line(lang, book);
                if !meta.is_empty() {
                    meta_parts.push(meta);
                }
                let added: String = book.added_at.chars().take(10).collect();
                if !added.is_empty() {
                    meta_parts.push(format!("{} {added}", t(lang, "hinzugefügt", "added")));
                }
                ui.label(
                    RichText::new(meta_parts.join(" · "))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
            },
        );

        ui.allocate_ui_with_layout(
            Vec2::new(right_w, 34.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                widgets::overflow_menu(
                    ui,
                    ("book-actions", book.id),
                    t(lang, "Weitere Aktionen", "More actions"),
                    |ui| {
                        if widgets::menu_item(
                            ui,
                            t(lang, "Ordner öffnen", "Open folder"),
                            false,
                            true,
                        )
                        .clicked()
                        {
                            *action = DetailAction::OpenFolder;
                            ui.close();
                        }
                        if widgets::menu_item(
                            ui,
                            t(lang, "Paket exportieren…", "Export bundle…"),
                            false,
                            true,
                        )
                        .clicked()
                        {
                            *action = DetailAction::Export;
                            ui.close();
                        }
                        if widgets::menu_item(
                            ui,
                            t(
                                lang,
                                "Mit aktuellen Einstellungen neu extrahieren",
                                "Re-extract with current settings",
                            ),
                            false,
                            true,
                        )
                        .on_hover_text(t(
                            lang,
                            "Nutzt den gewählten Extraktor (oder die Tresorvorgabe) samt aktueller Sprache und DPI",
                            "Uses the saved book extractor, or the vault default, with current languages and DPI",
                        ))
                        .clicked()
                        {
                            *action = DetailAction::Reextract;
                            ui.close();
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(t(lang, "Vorschläge", "Suggestions"))
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_SOFT),
                            );
                        });
                        if widgets::menu_item(
                            ui,
                            t(lang, "Metadaten vorschlagen", "Suggest metadata"),
                            false,
                            true,
                        )
                        .clicked()
                        {
                            *action = DetailAction::AssistMetadata;
                            ui.close();
                        }
                        if widgets::menu_item(
                            ui,
                            t(lang, "Tags aus Überschriften", "Tags from headings"),
                            false,
                            true,
                        )
                        .clicked()
                        {
                            *action = DetailAction::SuggestTags;
                            ui.close();
                        }
                        if widgets::menu_item(
                            ui,
                            t(lang, "Lehrplan-Tags (Modell)", "Curriculum tags (model)"),
                            false,
                            true,
                        )
                        .clicked()
                        {
                            *action = DetailAction::SuggestSemanticTags;
                            ui.close();
                        }
                        ui.separator();
                        if widgets::menu_item(
                            ui,
                            t(lang, "Material löschen", "Delete material"),
                            true,
                            true,
                        )
                        .clicked()
                        {
                            *action = DetailAction::Delete;
                            ui.close();
                        }
                    },
                );
                if widgets::secondary_button(ui, edit_label).clicked() {
                    detail.extractor = book.extractor;
                    detail.editing = true;
                }
                if has_source {
                    if widgets::secondary_button(ui, open_label)
                        .on_hover_text(t(
                            lang,
                            "Tresor-Kopie im Standardprogramm öffnen",
                            "Open the vault copy in your default application",
                        ))
                        .clicked()
                    {
                        *action = DetailAction::OpenSource;
                    }
                } else {
                    ui.add_enabled_ui(false, |ui| widgets::secondary_button(ui, open_label))
                        .inner
                        .on_disabled_hover_text(t(
                            lang,
                            "Quelldatei nicht im Tresor enthalten",
                            "Source file is not included in the vault",
                        ));
                }
            },
        );
    });

    // Skip tags that merely repeat title, subject, material type, or already-shown grades.
    let title_lower = book.title.trim().to_lowercase();
    let subject_lower = book.subject.trim().to_lowercase();
    let type_lower = book.material_type.trim().to_lowercase();
    let grade_tags: Vec<String> = book
        .effective_grades()
        .into_iter()
        .map(|g| format!("grade {g}"))
        .collect();
    let visible_tags: Vec<&String> = book
        .tags
        .iter()
        .filter(|tag| {
            let t = tag.trim().to_lowercase();
            !t.is_empty()
                && t != title_lower
                && t != subject_lower
                && t != type_lower
                && !grade_tags.iter().any(|g| g == &t)
        })
        .collect();

    if !visible_tags.is_empty() {
        ui.add_space(theme::SPACE_XS);
        ui.horizontal_wrapped(|ui| {
            for tag in visible_tags.iter().take(4) {
                badge(
                    ui,
                    &widgets::truncate(tag, 28),
                    theme::TEXT_MUTED,
                    theme::PANEL_ELEVATED,
                );
            }
            if visible_tags.len() > 4 {
                let hidden: Vec<&str> = visible_tags[4..].iter().map(|s| s.as_str()).collect();
                ui.add(
                    egui::Label::new(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => format!("+{} weitere", hidden.len()),
                            i18n::UiLanguage::En => format!("+{} more", hidden.len()),
                        })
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

fn stage_strip(ui: &mut Ui, detail: &crate::app::Detail, lang: i18n::UiLanguage) {
    let any_failed = detail
        .stages
        .iter()
        .any(|s| s.status == StageStatus::Failed);
    let core_done = [Stage::Extract, Stage::Chunk].iter().all(|stage| {
        detail
            .stages
            .iter()
            .find(|s| s.stage == *stage)
            .is_some_and(|s| s.status == StageStatus::Done)
    });
    let (fill, border) = if any_failed {
        (theme::tint(theme::RED, 0x12), theme::tint(theme::RED, 0x35))
    } else if core_done {
        (
            theme::tint(theme::GREEN, 0x14),
            theme::tint(theme::GREEN, 0x36),
        )
    } else {
        (theme::PANEL, theme::BORDER)
    };

    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(theme::RADIUS_SM)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (idx, stage) in Stage::ALL.iter().enumerate() {
                    if idx > 0 {
                        ui.label(
                            RichText::new("·")
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_SOFT),
                        );
                    }
                    let status = detail
                        .stages
                        .iter()
                        .find(|run| run.stage == *stage)
                        .map(|run| run.status)
                        .unwrap_or(StageStatus::Pending);
                    let (fg, _) = stage_colors(status);

                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 2.8, fg);
                    let label = ui.label(
                        theme::medium_text(i18n::stage_label(lang, *stage), theme::FONT_CAPTION)
                            .color(if status == StageStatus::Pending {
                                theme::TEXT_SOFT
                            } else if status == StageStatus::Done {
                                theme::TEXT
                            } else {
                                theme::TEXT_MUTED
                            }),
                    );
                    response.union(label).on_hover_text(format!(
                        "{} · {}{}",
                        i18n::stage_label(lang, *stage),
                        i18n::stage_status_label(lang, status),
                        i18n::stage_desc(lang, *stage)
                    ));
                }
            });
        });
}

fn text_tab(
    ui: &mut Ui,
    ctx: &egui::Context,
    book: &Book,
    (vault, images, lang): (&lore_core::Vault, &mut ImageCache, i18n::UiLanguage),
    detail: &mut crate::app::Detail,
    copy: &mut Option<String>,
) {
    if detail.pages.is_empty() {
        widgets::empty_state_icon(
            ui,
            Icon::Text,
            t(
                lang,
                "Noch keine extrahierten Seiten",
                "No extracted pages yet",
            ),
            t(
                lang,
                "Füge das Material erneut hinzu oder prüfe das Protokoll unter Aufträge.",
                "Add the material again, or check the extraction log in Jobs.",
            ),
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

    let copy_label = match lang {
        i18n::UiLanguage::De => format!(
            "{} kopieren",
            i18n::position_name(lang, detail.source_format)
        ),
        i18n::UiLanguage::En => {
            format!("Copy {}", i18n::position_name(lang, detail.source_format))
        }
    };

    let scan_id = ui.make_persistent_id(egui::Id::new("book-page-image"));
    let mut scan_state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), scan_id, true);
    let mut scan_open = has_page_image && scan_state.is_open();

    let printed_prefix = t(lang, "gedruckte Seite", "printed page");
    // Reserve one stable slot for the printed-page note across the whole book so
    // 9 → 10 (or a page without a printed number) never shifts the source-image
    // chip that follows it.
    let printed_slot_w = detail
        .printed_pages
        .values()
        .map(|value| {
            ui.painter()
                .layout_no_wrap(
                    format!("· {printed_prefix} {value}"),
                    FontId::proportional(theme::FONT_CAPTION),
                    theme::TEXT_MUTED,
                )
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        .ceil();

    let draw_nav = |ui: &mut Ui, detail: &mut crate::app::Detail, toggle_open: &mut bool| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(i18n::position_name(lang, detail.source_format))
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
        let mut value = detail.page;
        if widgets::numeric_field(ui, &mut value, first_position..=page_count).changed() {
            detail.page = value;
        }
        ui.label(
            RichText::new(format!("/ {page_count}"))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        );
        if widgets::secondary_button(ui, t(lang, "‹ Zurück", "‹ Prev")).clicked() && index > 0
        {
            detail.page = detail.pages[index - 1].0;
        }
        if widgets::secondary_button(ui, t(lang, "Weiter ›", "Next ›")).clicked()
            && index + 1 < detail.pages.len()
        {
            detail.page = detail.pages[index + 1].0;
        }
        if printed_slot_w > 0.0 {
            let (slot, _) = ui.allocate_exact_size(Vec2::new(printed_slot_w, 32.0), Sense::hover());
            if let Some(printed) = &printed {
                let galley = ui.painter().layout_no_wrap(
                    format!("· {printed_prefix} {printed}"),
                    FontId::proportional(theme::FONT_CAPTION),
                    theme::TEXT_MUTED,
                );
                ui.painter().galley(
                    egui::pos2(slot.left(), slot.center().y - galley.size().y * 0.5),
                    galley,
                    theme::TEXT_MUTED,
                );
            }
        }
        if has_page_image {
            ui.add_space(4.0);
            let label = t(lang, "Quellbild", "Source image");
            let resp = if scan_open {
                widgets::accent_soft_button(ui, label)
            } else {
                widgets::secondary_button(ui, label)
            };
            if resp.clicked() {
                *toggle_open = true;
            }
        }
    };

    let mut toggle_scan = false;
    // On wide windows navigation stays left and page actions anchor to the
    // right; on narrow/zoomed windows everything wraps onto a second line.
    if ui.available_width() >= 680.0 {
        ui.horizontal(|ui| {
            draw_nav(ui, detail, &mut toggle_scan);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                if has_page_image
                    && widgets::secondary_button(
                        ui,
                        t(
                            lang,
                            "Seite per Vision reparieren",
                            "Repair page with vision",
                        ),
                    )
                    .clicked()
                {
                    detail.request_rescue = Some(page);
                }
                if widgets::secondary_button(ui, &copy_label).clicked() {
                    *copy = Some(text.clone());
                }
            });
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            draw_nav(ui, detail, &mut toggle_scan);
            if widgets::secondary_button(ui, &copy_label).clicked() {
                *copy = Some(text.clone());
            }
            if has_page_image
                && widgets::secondary_button(
                    ui,
                    t(
                        lang,
                        "Seite per Vision reparieren",
                        "Repair page with vision",
                    ),
                )
                .clicked()
            {
                detail.request_rescue = Some(page);
            }
        });
    }

    if toggle_scan {
        scan_state.toggle(ui);
        scan_open = has_page_image && scan_state.is_open();
    }
    scan_state.store(ui.ctx());

    ui.add_space(theme::SPACE_SM);
    let wide_scan = scan_open && ui.available_width() >= 900.0;

    let mut draw_scan_body = |ui: &mut Ui, fit_height: Option<f32>| {
        egui::Frame::new()
            .fill(theme::BG_APP)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .corner_radius(theme::RADIUS_MD)
            .inner_margin(egui::Margin::same(theme::SPACE_SM as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    if let Some(texture) = images.get(ctx, &image_path, 1600) {
                        let size = texture.size_vec2();
                        let max_w = ui.available_width().min(680.0);
                        let scale = match fit_height {
                            Some(max_h) => (max_w / size.x.max(1.0))
                                .min(max_h / size.y.max(1.0))
                                .max(0.05),
                            None => max_w / size.x.max(1.0),
                        };
                        ui.add(
                            egui::Image::new(&texture)
                                .max_size(Vec2::new(size.x * scale, size.y * scale))
                                .corner_radius(4),
                        );
                    } else if images.failed(&image_path, 1600) {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(t(
                                lang,
                                "Seitenbild konnte nicht gelesen werden",
                                "Page image could not be read",
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                        );
                        ui.add_space(24.0);
                    } else {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(t(lang, "Vorschau lädt…", "Loading preview…"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_SOFT),
                        );
                        ui.add_space(24.0);
                    }
                });
            });
    };

    let draw_text = |ui: &mut Ui| {
        if text.trim().is_empty() {
            widgets::empty_state_icon(
                ui,
                Icon::Text,
                t(
                    lang,
                    "Kein OCR-Text auf dieser Seite",
                    "No OCR text on this page",
                ),
                t(
                    lang,
                    "Das Seitenbild enthält keinen erkannten Text – vermutlich ein Foto, ein Deckblatt oder eine Leerseite.",
                    "The page image is the source; this may be a photo, a blank page or a cover.",
                ),
            );
        } else {
            render_preview(ui, &text, lang);
        }
    };

    let scan_title = match lang {
        i18n::UiLanguage::De => format!(
            "Quellbild (Scan · {} {page})",
            i18n::position_name(lang, detail.source_format)
        ),
        i18n::UiLanguage::En => format!(
            "Source image (Scan · {} {page})",
            i18n::position_name(lang, detail.source_format)
        ),
    };
    let ocr_title = match lang {
        i18n::UiLanguage::De => format!(
            "Lesetext / OCR ({} {page})",
            i18n::position_name(lang, detail.source_format)
        ),
        i18n::UiLanguage::En => format!(
            "Readable text / OCR ({} {page})",
            i18n::position_name(lang, detail.source_format)
        ),
    };

    if wide_scan {
        let body_h = (ui.available_height() - 4.0).max(300.0);
        let gap = theme::SPACE_MD;
        let total_w = ui.available_width();
        let left_w = ((total_w - gap) * 0.45).floor().max(260.0);
        let right_w = (total_w - gap - left_w).max(280.0);
        let header_h = 38.0;
        let footer_h = 46.0;

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left framed pane: Source scan image + pinned bottom action bar.
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .corner_radius(theme::RADIUS_LG)
                        .inner_margin(egui::Margin::ZERO)
                        .show(ui, |ui| {
                            ui.set_width(left_w - 2.0);
                            ui.set_height(body_h - 2.0);
                            ui.spacing_mut().item_spacing.y = 0.0;

                            // Pane header
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(16, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        theme::semibold_text(&scan_title, theme::FONT_SMALL)
                                            .color(theme::TEXT),
                                    );
                                });
                            let (r, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 1.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(r, 0, theme::BORDER);

                            // Image well fills remaining height minus footer.
                            let img_area_h = (body_h - header_h - footer_h - 4.0).max(120.0);
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(14, 12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.set_height((img_area_h - 24.0).max(96.0));
                                    draw_scan_body(ui, Some((img_area_h - 44.0).max(100.0)));
                                });

                            // Pinned footer divider + full-size button.
                            let (rf, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 1.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(rf, 0, theme::BORDER);
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(14, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.vertical_centered(|ui| {
                                        if widgets::secondary_button(
                                            ui,
                                            t(lang, "In Originalgröße öffnen", "Open full size"),
                                        )
                                        .clicked()
                                        {
                                            crate::app::reveal(&image_path);
                                        }
                                    });
                                });
                        });
                },
            );

            // Right framed pane: Lesetext / OCR with independent vertical scrolling.
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .corner_radius(theme::RADIUS_LG)
                        .inner_margin(egui::Margin::ZERO)
                        .show(ui, |ui| {
                            ui.set_width(right_w - 2.0);
                            ui.set_height(body_h - 2.0);
                            ui.spacing_mut().item_spacing.y = 0.0;

                            // Pane header (same 16 px inset as the source pane so
                            // both titles share one baseline).
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(16, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        theme::semibold_text(&ocr_title, theme::FONT_SMALL)
                                            .color(theme::TEXT),
                                    );
                                });
                            let (r, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 1.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(r, 0, theme::BORDER);

                            let text_inner_h = (body_h - header_h - 4.0).max(140.0);
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(18, 14))
                                .show(ui, |ui| {
                                    ScrollArea::vertical()
                                        .id_salt("book-text-scroll")
                                        .auto_shrink([false, false])
                                        .max_height((text_inner_h - 28.0).max(100.0))
                                        .show(ui, |ui| {
                                            ui.set_max_width(
                                                ui.available_width().min(theme::MEASURE),
                                            );
                                            draw_text(ui);
                                        });
                                });
                        });
                },
            );
        });
    } else {
        if scan_open {
            let max_h = (ui.available_height() * 0.42).clamp(160.0, 380.0);
            egui::Frame::new()
                .fill(theme::PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(theme::RADIUS_LG)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    draw_scan_body(ui, Some(max_h));
                    ui.add_space(theme::SPACE_SM);
                    ui.vertical_centered(|ui| {
                        if widgets::secondary_button(
                            ui,
                            t(lang, "In Originalgröße öffnen", "Open full size"),
                        )
                        .clicked()
                        {
                            crate::app::reveal(&image_path);
                        }
                    });
                });
            ui.add_space(theme::SPACE_SM);
        }

        egui::Frame::new()
            .fill(theme::PANEL)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .corner_radius(theme::RADIUS_LG)
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(20, 10))
                    .show(ui, |ui| {
                        ui.label(
                            theme::semibold_text(&ocr_title, theme::FONT_SMALL).color(theme::TEXT),
                        );
                    });
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(r, 0, theme::BORDER);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(20, 16))
                    .show(ui, |ui| {
                        let max_height = (ui.available_height() - 12.0).max(180.0);
                        ScrollArea::vertical()
                            .id_salt("book-text")
                            .auto_shrink([false, false])
                            .max_height(max_height)
                            .show(ui, |ui| {
                                ui.set_max_width(theme::MEASURE);
                                draw_text(ui);
                            });
                    });
            });
    }
}

fn render_preview(ui: &mut Ui, text: &str, lang: i18n::UiLanguage) {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.trim_start().starts_with('|') {
            let start = index;
            while index < lines.len() && lines[index].trim_start().starts_with('|') {
                index += 1;
            }
            let markdown = lines[start..index].join("\n");
            if !widgets::markdown_table(ui, &markdown, &[]) {
                ui.label(
                    RichText::new(markdown)
                        .size(theme::FONT_BODY)
                        .color(theme::TEXT),
                );
            }
            ui.add_space(6.0);
            continue;
        }
        index += 1;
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
                RichText::new(format!("{} {}", t(lang, "Seite", "Page"), page.trim()))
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
            // Match Markdown levels: `#` book title, `##` chapter from the PDF
            // outline, `###` section, deeper levels quiet sub-points.
            let (size, color, space_before) = match hashes {
                1 => (theme::FONT_TITLE, theme::TEXT, 10.0),
                2 => (theme::FONT_H2, theme::TEXT, 8.0),
                3 => (theme::FONT_BODY, theme::TEXT, 6.0),
                _ => (theme::FONT_BODY, theme::TEXT_MUTED, 4.0),
            };
            ui.add_space(space_before);
            ui.label(theme::semibold_text(title, size).color(color));
            ui.add_space(3.0);
            continue;
        }

        if let Some(bullet) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("•")
                        .size(theme::FONT_BODY)
                        .color(theme::TEXT_SOFT),
                );
                ui.label(
                    RichText::new(bullet.trim())
                        .size(theme::FONT_BODY)
                        .line_height(Some(theme::FONT_BODY * 1.5))
                        .color(theme::TEXT),
                );
            });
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

fn structure_tab(
    ui: &mut Ui,
    detail: &mut crate::app::Detail,
    page_count: u32,
    detected: &[DetectedChapter],
    lang: i18n::UiLanguage,
) {
    let dirty_id = egui::Id::new(("lore-structure-baseline", detail.book_id));
    let baseline: Vec<(u32, String)> = ui.ctx().data(|d| {
        d.get_temp::<Vec<(u32, String)>>(dirty_id)
            .unwrap_or_else(|| {
                detail
                    .structure
                    .chapters
                    .iter()
                    .map(|c| (c.start_page, c.title.clone()))
                    .collect()
            })
    });
    if ui
        .ctx()
        .data(|d| d.get_temp::<Vec<(u32, String)>>(dirty_id))
        .is_none()
    {
        ui.ctx()
            .data_mut(|d| d.insert_temp(dirty_id, baseline.clone()));
    }
    let current: Vec<(u32, String)> = detail
        .structure
        .chapters
        .iter()
        .map(|c| (c.start_page, c.title.clone()))
        .collect();
    let is_dirty = current != baseline;

    // Compact toolbar row: title + 1-line hint on left, bordered actions + dirty-aware Save on right.
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                theme::semibold_text(
                    t(lang, "Kapitelstruktur", "Chapter structure"),
                    theme::FONT_BODY,
                )
                .color(theme::TEXT),
            );
            ui.label(
                RichText::new(if detail.source_format == lore_core::SourceFormat::Pdf {
                    t(
                        lang,
                        "Scan-Positionen · Speichern baut Passagen neu auf.",
                        "Scan positions · Saving rebuilds passages.",
                    )
                } else {
                    t(
                        lang,
                        "Quell-Abschnitte · Speichern baut Passagen neu auf.",
                        "Source sections · Saving rebuilds passages.",
                    )
                })
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let save_clicked = if is_dirty {
                widgets::primary_button(ui, t(lang, "Struktur speichern", "Save structure"))
                    .clicked()
            } else {
                ui.add_enabled_ui(false, |ui| {
                    widgets::primary_button(ui, t(lang, "Struktur speichern", "Save structure"))
                })
                .inner
                .clicked()
            };
            if save_clicked && is_dirty {
                detail.structure_save = true;
                ui.ctx()
                    .data_mut(|d| d.remove::<Vec<(u32, String)>>(dirty_id));
            }
            if is_dirty {
                widgets::status_pill(
                    ui,
                    t(lang, "Ungespeichert", "Unsaved"),
                    theme::AMBER,
                    theme::tint(theme::AMBER, 0x24),
                );
            }
            if widgets::secondary_button(ui, t(lang, "+ Kapitel hinzufügen", "+ Add chapter"))
                .clicked()
            {
                detail.structure.chapters.push(lore_core::ChapterBoundary {
                    start_page: 1,
                    title: String::new(),
                    role: None,
                });
            }
        });
    });
    ui.add_space(10.0);

    // Recessed framed container with pinned header so the scrollable area boundary is unmistakable.
    let well_h = ui.available_height().max(160.0);
    egui::Frame::NONE
        .fill(theme::BG_APP)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(well_h);

            // Pinned header bar inside the recessed well
            egui::Frame::NONE
                .fill(theme::PANEL)
                .inner_margin(egui::Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let manual_n = detail.structure.chapters.len();
                        let det_n = detected.len();
                        ui.label(
                            theme::semibold_text(
                                if manual_n > 0 {
                                    t(lang, "Manuelle & erkannte Kapitel", "Manual & detected chapters")
                                } else {
                                    t(lang, "Automatisch erkannte Kapitel", "Detected chapters")
                                },
                                theme::FONT_SMALL,
                            )
                            .color(theme::TEXT),
                        );
                        let status_txt = if manual_n > 0 {
                            match lang {
                                i18n::UiLanguage::De => format!("{manual_n} manuell · {det_n} erkannt"),
                                i18n::UiLanguage::En => format!("{manual_n} manual · {det_n} detected"),
                            }
                        } else {
                            match lang {
                                i18n::UiLanguage::De => format!("{det_n} erkannt · keine manuellen Grenzen"),
                                i18n::UiLanguage::En => format!("{det_n} detected · no manual boundaries"),
                            }
                        };
                        widgets::status_pill(ui, &status_txt, theme::TEXT_MUTED, theme::BUTTON_BG);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !detected.is_empty()
                                && widgets::secondary_button(
                                    ui,
                                    t(lang, "Alle übernehmen", "Adopt all"),
                                )
                                .on_hover_text(t(
                                    lang,
                                    "Kopiert alle erkannten Kapitel in die manuellen Grenzen; du kannst sie vor dem Speichern anpassen.",
                                    "Copies all detected chapters into manual boundaries so you can adjust them before saving.",
                                ))
                                .clicked()
                            {
                                detail.structure.chapters = detected
                                    .iter()
                                    .filter(|chapter| chapter.start_page > 0)
                                    .map(|chapter| lore_core::ChapterBoundary {
                                        start_page: chapter.start_page,
                                        title: chapter.title.clone(),
                                        role: None,
                                    })
                                    .collect();
                            }
                        });
                    });
                });

            let sep_rect = ui.available_rect_before_wrap();
            ui.painter().hline(
                sep_rect.x_range(),
                sep_rect.top(),
                Stroke::new(1.0_f32, theme::BORDER),
            );

            // Inner scroll viewport with explicit padding & clear framed edges
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(10, 10))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("book-structure")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if !detail.structure.chapters.is_empty() {
                                ui.label(
                                    theme::medium_text(
                                        t(lang, "Manuelle Kapitelgrenzen", "Manual boundaries"),
                                        theme::FONT_CAPTION,
                                    )
                                    .color(theme::TEXT_MUTED),
                                );
                                ui.add_space(6.0);
                                let mut remove = None;
                                for (index, chapter) in detail.structure.chapters.iter_mut().enumerate() {
                                    egui::Frame::new()
                                        .fill(theme::PANEL)
                                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                                        .corner_radius(theme::RADIUS_SM)
                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 8.0;
                                                ui.label(
                                                    RichText::new(format!("{:>2}", index + 1))
                                                        .size(theme::FONT_MICRO)
                                                        .color(theme::TEXT_SOFT),
                                                );
                                                widgets::numeric_field(
                                                    ui,
                                                    &mut chapter.start_page,
                                                    1..=page_count.max(1),
                                                );
                                                let title_width = (ui.available_width() - 96.0).clamp(140.0, 560.0);
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut chapter.title)
                                                        .hint_text(t(lang, "Kapitel 1 · Beispiel", "Unit 1 · Australia"))
                                                        .desired_width(title_width),
                                                );
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if widgets::secondary_button(ui, t(lang, "Entfernen", "Remove")).clicked() {
                                                        remove = Some(index);
                                                    }
                                                });
                                            });
                                        });
                                    ui.add_space(5.0);
                                }
                                if let Some(index) = remove {
                                    detail.structure.chapters.remove(index);
                                }
                                ui.add_space(10.0);
                                ui.label(
                                    theme::medium_text(
                                        t(lang, "Automatisch erkannt (Vorschau)", "Detected automatically (preview)"),
                                        theme::FONT_CAPTION,
                                    )
                                    .color(theme::TEXT_MUTED),
                                );
                                ui.add_space(6.0);
                            }

                            if detected.is_empty() {
                                ui.label(
                                    RichText::new(t(
                                        lang,
                                        "Noch keine Kapitel in den Passagen erkannt.",
                                        "No chapters detected in the passages yet.",
                                    ))
                                    .size(theme::FONT_SMALL)
                                    .color(theme::TEXT_MUTED),
                                );
                                return;
                            }
                            for chapter in detected {
                                egui::Frame::new()
                                    .fill(theme::PANEL)
                                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                                    .corner_radius(theme::RADIUS_SM)
                                    .inner_margin(egui::Margin::symmetric(12, 9))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 7.0;
                                                    widgets::status_pill(
                                                        ui,
                                                        &format!("{} {}", t(lang, "S.", "p."), chapter.start_page),
                                                        theme::ACCENT_HOVER,
                                                        theme::ACCENT_FAINT,
                                                    );
                                                    ui.label(
                                                        theme::semibold_text(&chapter.title, theme::FONT_SMALL)
                                                            .color(theme::TEXT),
                                                    );
                                                    ui.label(
                                                        RichText::new(if lang == i18n::UiLanguage::De {
                                                            format!("{} Einheiten", chapter.units)
                                                        } else {
                                                            format!("{} units", chapter.units)
                                                        })
                                                        .size(theme::FONT_MICRO)
                                                        .color(theme::TEXT_SOFT),
                                                    );
                                                });
                                                if !chapter.sections.is_empty() {
                                                    let mut preview = chapter
                                                        .sections
                                                        .iter()
                                                        .take(4)
                                                        .cloned()
                                                        .collect::<Vec<_>>()
                                                        .join(" · ");
                                                    if chapter.sections.len() > 4 {
                                                        preview.push_str(&format!(" · +{}", chapter.sections.len() - 4));
                                                    }
                                                    ui.label(
                                                        RichText::new(widgets::truncate(&preview, 110))
                                                            .size(theme::FONT_CAPTION)
                                                            .color(theme::TEXT_SOFT),
                                                    );
                                                }
                                            });
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                let exists = detail.structure.chapters.iter().any(|c| c.start_page == chapter.start_page);
                                                if exists {
                                                    widgets::status_pill(
                                                        ui,
                                                        t(lang, "Übernommen", "Adopted"),
                                                        theme::GREEN,
                                                        theme::tint(theme::GREEN, 0x24),
                                                    );
                                                } else if widgets::secondary_button(
                                                    ui,
                                                    t(lang, "Übernehmen", "Adopt"),
                                                )
                                                .clicked()
                                                {
                                                    detail.structure.chapters.push(lore_core::ChapterBoundary {
                                                        start_page: chapter.start_page,
                                                        title: chapter.title.clone(),
                                                        role: None,
                                                    });
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(5.0);
                            }
                        });
                });
        });
}

fn summaries_tab(ui: &mut Ui, detail: &mut crate::app::Detail, lang: i18n::UiLanguage) {
    let has_summaries = !detail.summaries.is_empty();
    ui.horizontal(|ui| {
        let label = if has_summaries {
            t(
                lang,
                "Zusammenfassungen neu erzeugen",
                "Regenerate summaries",
            )
        } else {
            t(lang, "Zusammenfassungen erstellen", "Write summaries")
        };
        if widgets::secondary_button(ui, label).clicked() {
            detail.request_summaries = Some(has_summaries);
        }
        ui.label(
            RichText::new(t(
                lang,
                "Startet die lokale Zusammenfassung im Hintergrund.",
                "Runs the local summarizer in the background.",
            ))
            .size(theme::FONT_CAPTION)
            .color(theme::TEXT_SOFT),
        );
    });
    ui.add_space(8.0);

    if detail.summaries.is_empty() {
        widgets::empty_state_icon(
            ui,
            widgets::Icon::Library,
            t(lang, "Noch keine Zusammenfassungen", "No summaries yet"),
            t(
                lang,
                "Erstelle Kapitel- und Abschnittszusammenfassungen über den Button oben.",
                "Write chapter and section summaries with the button above.",
            ),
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
                summary_card(ui, detail, chapter, lang);
                let children: Vec<&lore_core::SummaryRow> = sections
                    .iter()
                    .filter(|row| row.parent.as_deref() == Some(chapter.id.as_str()))
                    .collect();
                let duplicate =
                    children.len() == 1 && children[0].text.trim() == chapter.text.trim();
                if !duplicate {
                    for section in children {
                        summary_card(ui, detail, section, lang);
                    }
                }
                ui.add_space(10.0);
            }

            for section in sections.iter().filter(|row| row.parent.is_none()) {
                summary_card(ui, detail, section, lang);
            }
        });
}

fn summary_card(
    ui: &mut Ui,
    detail: &mut crate::app::Detail,
    row: &lore_core::SummaryRow,
    lang: i18n::UiLanguage,
) {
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
                    RichText::new(if chapter {
                        t(lang, "KAPITEL", "CHAPTER")
                    } else {
                        t(lang, "ABSCHNITT", "SECTION")
                    })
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
                                t(lang, "KI · geprüft", "AI · reviewed")
                            } else {
                                t(lang, "KI · offen", "AI · review")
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
                            RichText::new(format!("{} {}", t(lang, "S.", "p."), row.pages))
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
                    if widgets::accent_soft_button(ui, t(lang, "Speichern", "Save")).clicked() {
                        detail.summary_save = Some(row.id.clone());
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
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
                        RichText::new(format!("{}: {draft}", t(lang, "KI-Entwurf", "AI draft")))
                            .size(theme::FONT_CAPTION)
                            .line_height(Some(theme::FONT_CAPTION * 1.4))
                            .color(theme::TEXT_SOFT),
                    );
                }
                ui.add_space(theme::SPACE_XS);
                ui.horizontal(|ui| {
                    if !row.reviewed
                        && widgets::accent_soft_button(ui, t(lang, "Freigeben", "Approve"))
                            .clicked()
                    {
                        detail.summary_approve = Some(row.id.clone());
                    }
                    if widgets::secondary_button(ui, t(lang, "Bearbeiten", "Edit")).clicked() {
                        detail.summary_editing = Some(row.id.clone());
                        detail.summary_draft = row.text.clone();
                    }
                    if row.ai_draft.is_some()
                        && widgets::ghost_button(
                            ui,
                            t(lang, "KI-Entwurf wiederherstellen", "Restore AI draft"),
                        )
                        .clicked()
                    {
                        detail.summary_restore = Some(row.id.clone());
                    }
                });
                if !row.revisions.is_empty() {
                    egui::CollapsingHeader::new(format!(
                        "{} ({})",
                        t(lang, "Verlauf", "History"),
                        row.revisions.len()
                    ))
                    .id_salt(("summary-history", &row.id))
                    .show(ui, |ui| {
                        for (index, revision) in row.revisions.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        revision.at.chars().take(16).collect::<String>(),
                                        if revision.ai_generated {
                                            t(lang, "KI", "AI")
                                        } else {
                                            t(lang, "bearbeitet", "edit")
                                        }
                                    ))
                                    .size(theme::FONT_MICRO)
                                    .color(theme::TEXT_SOFT),
                                );
                                if widgets::ghost_button(ui, t(lang, "Wiederherstellen", "Restore"))
                                    .clicked()
                                {
                                    detail.summary_restore_revision = Some((row.id.clone(), index));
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
    lang: i18n::UiLanguage,
) {
    if detail.figures.is_empty() {
        widgets::empty_state_icon(
            ui,
            widgets::Icon::Library,
            t(lang, "Keine Abbildungen gefunden", "No figures found"),
            t(
                lang,
                "Abbildungen stammen aus eingebetteten Rasterbildern. Vektorgrafiken werden noch nicht erfasst.",
                "Figures are cropped from embedded raster images. Vector diagrams are not captured yet.",
            ),
        );
        return;
    }

    let base = vault.book_dir(&book.slug);
    let mut open: Option<String> = None;

    let any_missing = detail.figures.iter().any(|figure| figure.caption.is_none());
    ui.horizontal_wrapped(|ui| {
        let label = if any_missing {
            t(lang, "Abbildungen beschreiben", "Describe figures")
        } else {
            t(lang, "Beschreibungen neu erzeugen", "Regenerate descriptions")
        };
        if widgets::secondary_button(ui, label).clicked() {
            detail.request_caption = Some(!any_missing);
        }
        ui.label(
            RichText::new(t(
                lang,
                "Optional: erzeugt kurze, durchsuchbare Bildbeschreibungen für Suche und Prüfung.",
                "Optional: generates a short, searchable description of each image. Run this if you want figures included in search and review.",
            ))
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
                        if figure_card(ui, ctx, images, &path, figure, detail.source_format, lang) {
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
    lang: i18n::UiLanguage,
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
                        t(lang, "Bilddatei fehlt", "crop not on disk")
                    } else if images.failed(path, 420) {
                        t(lang, "Vorschau nicht verfügbar", "preview unavailable")
                    } else {
                        t(lang, "Vorschau lädt…", "loading preview…")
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
                            t(lang, "KI · geprüft · ", "AI · reviewed · ")
                        } else {
                            t(lang, "KI · ", "AI · ")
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
                        i18n::position_name(lang, format),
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
    let hover_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered(),
        theme::T_HOVER,
        theme::ease_out_css,
    );
    if hover_t > 0.01 {
        let hover_stroke = theme::lerp_color(theme::BORDER, theme::ACCENT, hover_t * 0.75);
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0_f32, hover_stroke),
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

#[allow(dead_code)]
fn extractor_selector(ui: &mut Ui, extractor: &mut Option<lore_core::Extractor>) {
    extractor_selector_localized(ui, extractor, i18n::UiLanguage::En);
}

fn extractor_selector_localized(
    ui: &mut Ui,
    extractor: &mut Option<lore_core::Extractor>,
    lang: i18n::UiLanguage,
) {
    let vault_default = t(lang, "Tresorvorgabe nutzen", "Use vault default");
    widgets::suite_combo("book-extractor")
        .selected_text(
            extractor
                .map(|ext| i18n::extractor_choice_label(lang, ext))
                .unwrap_or(vault_default),
        )
        .show_ui(ui, |ui| {
            if widgets::combo_option(ui, extractor.is_none(), vault_default).clicked() {
                *extractor = None;
            }
            for value in lore_core::Extractor::ALL {
                if widgets::combo_option(
                    ui,
                    *extractor == Some(value),
                    i18n::extractor_choice_label(lang, value),
                )
                .clicked()
                {
                    *extractor = Some(value);
                }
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
    let lang = app.ui_language;

    let mut open = true;
    let mut save = false;
    let mut cancel = false;

    widgets::dialog(
        ctx,
        "metadata-modal",
        t(lang, "Material-Metadaten", "Material metadata"),
        theme::DIALOG_FORM,
        false,
        &mut open,
        |ui| {
            let label_w = 104.0;
            ui.spacing_mut().item_spacing.y = 10.0;

            widgets::form_row(ui, label_w, t(lang, "Titel", "Title"), |ui| {
                let w = ui.available_width();
                widgets::input_field(ui, &mut detail.title, "", w);
            });
            widgets::form_row(ui, label_w, t(lang, "Fach", "Subject"), |ui| {
                let w = ui.available_width();
                widgets::input_field(ui, &mut detail.subject, "", w);
            });
            widgets::form_row(ui, label_w, t(lang, "Klassenstufe", "Grade"), |ui| {
                widgets::input_field(ui, &mut detail.grade, "9, 9/10 or 5-7", 210.0);
            });
            widgets::form_row(ui, label_w, t(lang, "Materialart", "Material type"), |ui| {
                let w = ui.available_width();
                widgets::input_field(
                    ui,
                    &mut detail.material_type,
                    t(lang, "book, worksheet, guide…", "book, worksheet, guide…"),
                    w,
                );
            });
            widgets::form_row(ui, label_w, t(lang, "Sprache", "Language"), |ui| {
                widgets::language_input_localized(ui, &mut detail.language, lang);
            });
            widgets::form_row(ui, label_w, t(lang, "Extraktor", "Extractor"), |ui| {
                if detail.source_format == lore_core::SourceFormat::Pdf {
                    extractor_selector_localized(ui, &mut detail.extractor, lang);
                } else {
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Docling (für Office- und Bildmaterial erforderlich)",
                            "Docling (required for Office/image materials)",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                    );
                }
            });

            ui.add_space(theme::SPACE_SM);
            ui.label(
                RichText::new(match lang {
                    i18n::UiLanguage::De => format!(
                        "Tresorvorgabe: {}. Gilt bei der nächsten Neuextraktion; Speichern startet keine OCR.",
                        app.vault_config.extractor,
                    ),
                    i18n::UiLanguage::En => format!(
                        "Vault default: {}. Applies on the next re-extract; saving does not run OCR.",
                        app.vault_config.extractor,
                    ),
                })
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
            );
            if !detail.tags.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(t(lang, "Automatische Tags", "Auto tags"))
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
                if widgets::primary_button(ui, t(lang, "Speichern", "Save")).clicked() {
                    save = true;
                }
                if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                    cancel = true;
                }
            });
        },
    );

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
                lore_core::write_book_file_preserving(&app.vault.book_dir(&book.slug), &updated)
            });
        match result {
            Ok(()) => {
                app.set_toast(t(lang, "Metadaten gespeichert", "Metadata saved"), false);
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
    let lang = app.ui_language;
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
    let preview_width = (screen.width() * 0.78).clamp(520.0, 860.0);
    let modal_title = match lang {
        i18n::UiLanguage::De => format!("Abbildung · Seite {}", figure.page),
        i18n::UiLanguage::En => format!("Figure · page {}", figure.page),
    };
    widgets::dialog(
        ctx,
        ("figure-preview", &figure.figure_id),
        &modal_title,
        preview_width,
        true,
        &mut open,
        |ui| {
            widgets::media_frame(ui, |ui| {
                if let Some(texture) = texture {
                    let size = texture.size_vec2();
                    let max_height = (screen.height() * 0.52).max(200.0);
                    let scale = (ui.available_width() / size.x)
                        .min(max_height / size.y)
                        .clamp(0.05, 1.0);
                    ui.add(
                        egui::Image::new(egui::load::SizedTexture::new(texture.id(), size * scale))
                            .corner_radius(4),
                    );
                } else if !path.is_file() {
                    widgets::empty_state_icon(
                        ui,
                        Icon::Figures,
                        t(lang, "Bilddatei fehlt", "Crop not on disk"),
                        t(
                            lang,
                            "Diese Abbildung wurde verzeichnet, aber die Datei fehlt. Extrahiere das Material neu, um Ausschnitte wiederherzustellen.",
                            "The extraction recorded this figure, but its image file is missing. Re-extract the material to rebuild the crops.",
                        ),
                    );
                } else if app.images.failed(&path, 1400) {
                    widgets::empty_state_icon(
                        ui,
                        Icon::Figures,
                        t(lang, "Vorschau nicht verfügbar", "Preview unavailable"),
                        t(
                            lang,
                            "Die Bilddatei ist vorhanden, konnte aber nicht dekodiert werden.",
                            "The crop exists but could not be decoded. The file may be corrupt; re-extract the material to rebuild it.",
                        ),
                    );
                } else {
                    widgets::empty_state_icon(
                        ui,
                        Icon::Figures,
                        t(lang, "Vorschau lädt…", "Loading preview…"),
                        t(
                            lang,
                            "Der Bildausschnitt wird dekodiert.",
                            "The crop is being decoded.",
                        ),
                    );
                }
            });

            ui.add_space(theme::SPACE_SM);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {} · {}×{} px",
                            t(lang, "Seite", "page"),
                            figure.page,
                            figure.width,
                            figure.height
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
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if path.is_file()
                        && widgets::ghost_button(ui, t(lang, "Bild öffnen", "Open image")).clicked()
                    {
                        crate::app::reveal(&path);
                    }
                });
            });

            ui.add_space(theme::SPACE_SM);
            match &figure.caption {
                Some(caption) => {
                    if figure.ai_generated {
                        ui.label(
                            RichText::new(if figure.reviewed {
                                t(
                                    lang,
                                    "KI-Beschreibung · geprüft",
                                    "AI description · reviewed",
                                )
                            } else {
                                t(
                                    lang,
                                    "KI-Beschreibung · Prüfung offen",
                                    "AI description · needs review",
                                )
                            })
                            .size(theme::FONT_MICRO)
                            .color(if figure.reviewed {
                                theme::GREEN
                            } else {
                                theme::TEXT_SOFT
                            }),
                        );
                        ui.add_space(theme::SPACE_XS);
                    }

                    if detail.figure_editing {
                        ui.add(
                            egui::TextEdit::multiline(&mut detail.figure_draft)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY),
                        );
                        widgets::modal_actions(ui, |ui| {
                            if widgets::primary_button(ui, t(lang, "Speichern", "Save")).clicked() {
                                save = true;
                            }
                            if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel"))
                                .clicked()
                            {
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
                            ui.add_space(theme::SPACE_XS);
                            ui.label(
                                RichText::new(format!(
                                    "{}: {draft}",
                                    t(lang, "KI-Entwurf", "AI draft")
                                ))
                                .size(theme::FONT_CAPTION)
                                .line_height(Some(theme::FONT_CAPTION * 1.4))
                                .color(theme::TEXT_SOFT),
                            );
                        }
                        if !figure.revisions.is_empty() {
                            ui.add_space(theme::SPACE_XS);
                            egui::CollapsingHeader::new(format!(
                                "{} ({})",
                                t(lang, "Verlauf", "History"),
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
                                                if revision.ai_generated {
                                                    t(lang, "KI", "AI")
                                                } else {
                                                    t(lang, "bearbeitet", "edit")
                                                }
                                            ))
                                            .size(theme::FONT_MICRO)
                                            .color(theme::TEXT_SOFT),
                                        );
                                        if widgets::ghost_button(
                                            ui,
                                            t(lang, "Wiederherstellen", "Restore"),
                                        )
                                        .clicked()
                                        {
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
                        widgets::modal_actions(ui, |ui| {
                            if !figure.reviewed
                                && widgets::primary_button(ui, t(lang, "Freigeben", "Approve"))
                                    .clicked()
                            {
                                approve = true;
                            }
                            if widgets::secondary_button(ui, t(lang, "Bearbeiten", "Edit"))
                                .clicked()
                            {
                                start_edit = true;
                            }
                            if figure.ai_draft.is_some()
                                && widgets::ghost_button(
                                    ui,
                                    t(lang, "KI-Entwurf wiederherstellen", "Restore AI draft"),
                                )
                                .clicked()
                            {
                                restore = true;
                            }
                        });
                    }
                }
                None => {
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Noch keine Beschreibung – nutze „Abbildungen beschreiben“ im Tab Abbildungen.",
                            "No description yet — use Describe figures in the Figures tab.",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                    );
                }
            }
        },
    );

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
            app.set_toast(
                t(
                    lang,
                    "Beschreibung darf nicht leer sein",
                    "Description cannot be empty",
                ),
                true,
            );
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

#[cfg(test)]
mod page_nav_tests {
    use super::text_tab;
    use crate::app::{Detail, DetailTab};
    use crate::i18n::UiLanguage;
    use egui_kittest::{Harness, kittest::Queryable};
    use lore_core::{Book, SourceFormat, StructureFile};

    fn detail_for(book: &Book) -> Detail {
        Detail {
            book_id: book.id,
            source_format: SourceFormat::Pdf,
            tab: DetailTab::Text,
            pages: Vec::new(),
            page: 1,
            printed_pages: Default::default(),
            structure: StructureFile::default(),
            detected_chapters: Vec::new(),
            structure_save: false,
            stages: Vec::new(),
            figures: Vec::new(),
            summaries: Vec::new(),
            request_caption: None,
            request_summaries: None,
            request_rescue: None,
            figure_editing: false,
            figure_draft: String::new(),
            summary_editing: None,
            summary_draft: String::new(),
            summary_approve: None,
            summary_save: None,
            summary_restore: None,
            summary_restore_revision: None,
            title: book.title.clone(),
            subject: book.subject.clone(),
            grade: "10".to_string(),
            language: book.language.clone(),
            material_type: String::new(),
            tags: Vec::new(),
            extractor: None,
            open_figure: None,
            editing: false,
        }
    }

    #[test]
    fn page_navigation_row_stays_still_across_digit_widths() {
        let dir = tempfile::tempdir().unwrap();
        let vault = lore_core::Vault::open(dir.path().join("vault")).unwrap();
        let mut images = crate::images::ImageCache::default();
        let mut book = Book::new("demo", "Demo Book", None, "Math", Some(10), "en", "abc");
        book.source_file = "source.pdf".to_string();
        book.page_count = 260;
        let mut detail = detail_for(&book);
        detail.pages = (1..=260)
            .map(|p| (p, format!("Page {p} body text")))
            .collect();
        detail.printed_pages = (1..=260).map(|p| (p, (p + 12).to_string())).collect();
        detail.page = 9;

        let pages_dir = vault.book_dir(&book.slug).join("pages");
        std::fs::create_dir_all(&pages_dir).unwrap();
        let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 255, 255, 255]));
        for page in [9_u32, 10, 100, 260] {
            image
                .save(pages_dir.join(format!("page-{page:04}.png")))
                .unwrap();
        }

        let book_ref = &book;
        let vault_ref = &vault;
        let images_ref = &mut images;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(820.0, 600.0))
            .build_ui_state(
                move |ui, state: &mut (Detail, Option<String>)| {
                    let ctx = ui.ctx().clone();
                    text_tab(
                        ui,
                        &ctx,
                        book_ref,
                        (vault_ref, images_ref, UiLanguage::En),
                        &mut state.0,
                        &mut state.1,
                    );
                },
                (detail, None),
            );
        harness.run_steps(4);

        let mut snapshots = Vec::new();
        for page in [9_u32, 10, 100, 260] {
            harness.state_mut().0.page = page;
            harness.run_steps(3);
            snapshots.push((
                harness.get_by_label("‹ Prev").rect(),
                harness.get_by_label("Next ›").rect(),
                harness.get_by_label("/ 260").rect(),
                harness.get_by_label("Source image").rect(),
            ));
        }
        for (page, snapshot) in [9_u32, 10, 100, 260].iter().zip(snapshots.iter().skip(1)) {
            let (prev, next, total, chip) = *snapshot;
            let (first_prev, first_next, first_total, first_chip) = snapshots[0];
            assert_eq!(prev, first_prev, "Prev moved at page {page}");
            assert_eq!(next, first_next, "Next moved at page {page}");
            assert_eq!(total, first_total, "/ 260 label moved at page {page}");
            assert_eq!(chip, first_chip, "Source image chip moved at page {page}");
        }
    }
}

#[cfg(test)]
mod header_open_source_tests {
    use super::header;
    use crate::app::{Detail, DetailAction, DetailTab};
    use crate::i18n::{self, UiLanguage};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use lore_core::{Book, SourceFormat, StructureFile};

    fn sample_book_and_detail(format: SourceFormat) -> (Book, Detail) {
        let mut book = Book::new("demo", "Demo Book", None, "Math", Some(10), "en", "abc");
        book.source_file = match format {
            SourceFormat::Pdf => "source.pdf".to_string(),
            SourceFormat::Docx => "source.docx".to_string(),
            SourceFormat::Pptx => "source.pptx".to_string(),
            SourceFormat::Image => "source.png".to_string(),
        };
        let detail = Detail {
            book_id: book.id,
            source_format: format,
            tab: DetailTab::Text,
            pages: Vec::new(),
            page: 1,
            printed_pages: Default::default(),
            structure: StructureFile::default(),
            detected_chapters: Vec::new(),
            structure_save: false,
            stages: Vec::new(),
            figures: Vec::new(),
            summaries: Vec::new(),
            request_caption: None,
            request_summaries: None,
            request_rescue: None,
            figure_editing: false,
            figure_draft: String::new(),
            summary_editing: None,
            summary_draft: String::new(),
            summary_approve: None,
            summary_save: None,
            summary_restore: None,
            summary_restore_revision: None,
            title: book.title.clone(),
            subject: book.subject.clone(),
            grade: "10".to_string(),
            language: book.language.clone(),
            material_type: String::new(),
            tags: Vec::new(),
            extractor: None,
            open_figure: None,
            editing: false,
        };
        (book, detail)
    }

    #[test]
    fn open_source_labels_match_formats_and_languages() {
        let cases = [
            (SourceFormat::Pdf, "PDF öffnen", "Open PDF"),
            (SourceFormat::Docx, "DOCX öffnen", "Open DOCX"),
            (SourceFormat::Pptx, "PPTX öffnen", "Open PPTX"),
            (SourceFormat::Image, "Bild öffnen", "Open image"),
        ];
        for (format, de, en) in cases {
            assert_eq!(i18n::open_source_label(UiLanguage::De, format), de);
            assert_eq!(i18n::open_source_label(UiLanguage::En, format), en);
        }
    }

    #[test]
    fn header_open_source_emits_action_when_present_and_disables_when_missing() {
        let (book, detail) = sample_book_and_detail(SourceFormat::Pdf);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1000.0, 200.0))
            .build_ui_state(
                |ui, (detail, action): &mut (Detail, DetailAction)| {
                    header(ui, &book, detail, true, action, UiLanguage::En);
                },
                (detail, DetailAction::None),
            );
        harness.run();
        let open_btn = harness.get_by_label("Open PDF");
        assert!(!open_btn.accesskit_node().is_disabled());
        open_btn.click();
        harness.run();
        assert!(matches!(harness.state().1, DetailAction::OpenSource));

        let (book_missing, detail_missing) = sample_book_and_detail(SourceFormat::Pptx);
        let mut harness_missing = Harness::builder()
            .with_size(egui::vec2(1000.0, 200.0))
            .build_ui_state(
                |ui, (detail, action): &mut (Detail, DetailAction)| {
                    header(ui, &book_missing, detail, false, action, UiLanguage::De);
                },
                (detail_missing, DetailAction::None),
            );
        harness_missing.run();
        let node = harness_missing.get_by_label("PPTX öffnen");
        assert!(node.accesskit_node().is_disabled());
    }
}
