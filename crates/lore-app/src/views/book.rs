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
use crate::widgets::{self, badge, stage_colors, status_colors};

impl LoreApp {
    pub(crate) fn book_detail(&mut self, ui: &mut Ui, ctx: &egui::Context, book_id: i64) {
        let lang = self.ui_language;
        let Some(book) = self.books.iter().find(|book| book.id == book_id).cloned() else {
            return;
        };
        let Some(mut detail) = self.detail.take() else {
            if widgets::ghost_button(ui, t(lang, "Zurück zur Bibliothek", "Back to library"))
                .clicked()
            {
                self.selected = None;
            }
            if self.detail_pending.is_some() {
                ui.spinner();
                ui.label(t(lang, "Lade Material…", "Loading material…"));
            }
            if let Some(error) = &self.detail_error {
                ui.colored_label(theme::RED, error);
                if widgets::secondary_button(ui, t(lang, "Erneut versuchen", "Retry")).clicked() {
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

        header(ui, &book, &mut detail, &mut action, lang);
        ui.add_space(theme::SPACE_MD);
        stage_strip(ui, &detail, lang);
        ui.add_space(theme::SPACE_MD);

        ui.horizontal(|ui| {
            let reader_label = i18n::reader_tab_label(lang, detail.source_format);
            if widgets::tab(ui, reader_label, detail.tab == DetailTab::Text).clicked() {
                detail.tab = DetailTab::Text;
            }
            if widgets::tab(
                ui,
                &format!(
                    "{}  {}",
                    t(lang, "Abbildungen", "Figures"),
                    detail.figures.len()
                ),
                detail.tab == DetailTab::Figures,
            )
            .clicked()
            {
                detail.tab = DetailTab::Figures;
            }
            if widgets::tab(
                ui,
                &format!(
                    "{}  {}",
                    t(lang, "Zusammenfassungen", "Summaries"),
                    detail.summaries.len()
                ),
                detail.tab == DetailTab::Summaries,
            )
            .clicked()
            {
                detail.tab = DetailTab::Summaries;
            }
            if widgets::tab(
                ui,
                t(lang, "Struktur", "Structure"),
                detail.tab == DetailTab::Structure,
            )
            .clicked()
            {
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
            let path = lore_core::structure_path(&self.vault.book_dir(&book.slug));
            let result = lore_core::write_structure(&path, &detail.structure)
                .and_then(|_| lore_extract::rechunk(&self.vault, &self.store, book.id));
            match result {
                Ok(count) => {
                    detail.tab = DetailTab::Structure;
                    self.detail = Some(detail);
                    self.reload();
                    self.select(book.id);
                    self.set_toast(
                        format!(
                            "{} · {}",
                            t(lang, "Struktur gespeichert", "Structure saved"),
                            i18n::count_units(lang, count)
                        ),
                        false,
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
    action: &mut DetailAction,
    lang: i18n::UiLanguage,
) {
    // Row 1: Breadcrumb on the left, primary secondary + overflow actions on the right.
    ui.horizontal(|ui| {
        if widgets::ghost_button(ui, t(lang, "← Bibliothek", "← Library"))
            .on_hover_text(t(lang, "Zurück zur Bibliothek (Esc)", "Back to Library (Esc)"))
            .clicked()
        {
            *action = DetailAction::Back;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            widgets::overflow_menu(
                ui,
                ("book-actions", book.id),
                t(lang, "Weitere Aktionen", "More actions"),
                |ui| {
                    if ui.button(t(lang, "Ordner öffnen", "Open folder")).clicked() {
                        *action = DetailAction::OpenFolder;
                        ui.close();
                    }
                    if ui
                        .button(t(lang, "Paket exportieren…", "Export bundle…"))
                        .clicked()
                    {
                        *action = DetailAction::Export;
                        ui.close();
                    }
                    if ui
                        .button(t(
                            lang,
                            "Mit aktuellen Einstellungen neu extrahieren",
                            "Re-extract with current settings",
                        ))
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
                    ui.label(
                        RichText::new(t(lang, "Vorschläge", "Suggestions"))
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                    if ui
                        .button(t(lang, "Metadaten vorschlagen", "Suggest metadata"))
                        .clicked()
                    {
                        *action = DetailAction::AssistMetadata;
                        ui.close();
                    }
                    if ui
                        .button(t(lang, "Tags aus Überschriften", "Tags from headings"))
                        .clicked()
                    {
                        *action = DetailAction::SuggestTags;
                        ui.close();
                    }
                    if ui
                        .button(t(lang, "Lehrplan-Tags (Modell)", "Curriculum tags (model)"))
                        .clicked()
                    {
                        *action = DetailAction::SuggestSemanticTags;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(
                            RichText::new(t(lang, "Material löschen", "Delete material"))
                                .color(theme::RED),
                        )
                        .clicked()
                    {
                        *action = DetailAction::Delete;
                        ui.close();
                    }
                },
            );
            if widgets::secondary_button(ui, t(lang, "Details bearbeiten", "Edit details")).clicked()
            {
                detail.extractor = book.extractor;
                detail.editing = true;
            }
        });
    });

    ui.add_space(theme::SPACE_SM);

    // Row 2: Flush-left display title + clean status/metadata strip.
    ui.label(
        RichText::new(&book.title)
            .size(theme::FONT_DISPLAY)
            .strong(),
    );
    ui.add_space(theme::SPACE_XS);
    ui.horizontal_wrapped(|ui| {
        let (fg, bg) = status_colors(book.status);
        widgets::pill(ui, i18n::status_label(lang, book.status), fg, bg);

        let mut meta_parts: Vec<String> = Vec::new();
        let meta = i18n::book_meta_line(lang, book);
        if !meta.is_empty() {
            meta_parts.push(meta);
        }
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
        let added: String = book.added_at.chars().take(10).collect();
        if !added.is_empty() {
            meta_parts.push(format!("{} {added}", t(lang, "hinzugefügt", "added")));
        }
        ui.label(
            RichText::new(meta_parts.join("  ·  "))
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
    });

    // Skip tags that merely repeat title, subject, or already-shown grades.
    let title_lower = book.title.trim().to_lowercase();
    let subject_lower = book.subject.trim().to_lowercase();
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
                && !grade_tags.iter().any(|g| g == &t)
        })
        .collect();

    if !visible_tags.is_empty() {
        ui.add_space(theme::SPACE_SM);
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

fn stage_strip(ui: &mut Ui, detail: &crate::app::Detail, lang: i18n::UiLanguage) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(theme::RADIUS_SM)
        .inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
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
                        RichText::new(i18n::stage_label(lang, *stage))
                            .size(theme::FONT_CAPTION)
                            .color(if status == StageStatus::Pending {
                                theme::TEXT_SOFT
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
                    ui.add_space(theme::SPACE_MD);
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
        widgets::empty_state(
            ui,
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

    let draw_nav = |ui: &mut Ui, detail: &mut crate::app::Detail| {
        ui.label(i18n::position_name(lang, detail.source_format));
        if widgets::ghost_button(ui, t(lang, "‹ Zurück", "‹ Prev")).clicked() && index > 0 {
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
        if widgets::ghost_button(ui, t(lang, "Weiter ›", "Next ›")).clicked()
            && index + 1 < detail.pages.len()
        {
            detail.page = detail.pages[index + 1].0;
        }
        if let Some(printed) = &printed {
            ui.label(
                RichText::new(format!(
                    "· {} {printed}",
                    t(lang, "gedruckte Seite", "printed page")
                ))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
            );
        }
    };

    // On wide windows navigation stays left and page actions anchor to the
    // right; on narrow/zoomed windows everything wraps onto a second line.
    if ui.available_width() >= 680.0 {
        ui.horizontal(|ui| {
            draw_nav(ui, detail);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::secondary_button(ui, &copy_label).clicked() {
                    *copy = Some(text.clone());
                }
                if has_page_image
                    && widgets::ghost_button(
                        ui,
                        t(lang, "Seite per Vision reparieren", "Repair page with vision"),
                    )
                    .clicked()
                {
                    detail.request_rescue = Some(page);
                }
            });
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            draw_nav(ui, detail);
            if widgets::secondary_button(ui, &copy_label).clicked() {
                *copy = Some(text.clone());
            }
            if has_page_image
                && widgets::ghost_button(
                    ui,
                    t(lang, "Seite per Vision reparieren", "Repair page with vision"),
                )
                .clicked()
            {
                detail.request_rescue = Some(page);
            }
        });
    }

    ui.add_space(theme::SPACE_SM);

    let scan_id = ui.make_persistent_id(egui::Id::new("book-page-image"));
    let mut scan_state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), scan_id, false);
    if has_page_image {
        ui.horizontal(|ui| {
            scan_state.show_toggle_button(ui, |ui, openness, response| {
                let color = if response.hovered() {
                    theme::TEXT
                } else {
                    theme::TEXT_SOFT
                };
                let stroke = Stroke::new(1.6_f32, color);
                let center = response.rect.center();
                let angle = std::f32::consts::FRAC_PI_2 * openness;
                let (sin, cos) = angle.sin_cos();
                let rotate = |p: Vec2| Vec2::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos);
                let tip = center + rotate(Vec2::new(3.0, 0.0));
                let upper = center + rotate(Vec2::new(-2.5, -4.0));
                let lower = center + rotate(Vec2::new(-2.5, 4.0));
                ui.painter().line_segment([upper, tip], stroke);
                ui.painter().line_segment([tip, lower], stroke);
            });
            let label = ui
                .add(
                    egui::Label::new(
                        RichText::new(t(lang, "Quellbild", "Source image"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if label.clicked() {
                scan_state.toggle(ui);
            }
        });
        scan_state.store(ui.ctx());
    }
    let scan_open = has_page_image && scan_state.is_open();
    let wide_scan = scan_open && ui.available_width() >= 900.0;

    let mut draw_scan = |ui: &mut Ui, fit_height: Option<f32>| {
        widgets::media_frame(ui, |ui| {
            if let Some(texture) = images.get(ctx, &image_path, 1600) {
                let size = texture.size_vec2();
                let max_w = ui.available_width().min(720.0);
                let scale = match fit_height {
                    Some(max_h) => (max_w / size.x.max(1.0)).min(max_h / size.y.max(1.0)),
                    None => max_w / size.x.max(1.0),
                };
                ui.add(
                    egui::Image::new(&texture)
                        .max_size(Vec2::new(size.x * scale, size.y * scale))
                        .corner_radius(6),
                );
            } else if images.failed(&image_path, 1600) {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Seitenbild konnte nicht gelesen werden",
                        "Page image could not be read",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
                );
            } else {
                ui.label(
                    RichText::new(t(lang, "Vorschau lädt…", "Loading preview…"))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                );
            }
        });
        ui.add_space(theme::SPACE_XS);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, t(lang, "In Originalgröße öffnen", "Open full size"))
                .clicked()
            {
                crate::app::reveal(&image_path);
            }
        });
    };

    let draw_text = |ui: &mut Ui| {
        if text.trim().is_empty() {
            widgets::empty_state(
                ui,
                t(lang, "Kein OCR-Text auf dieser Seite", "No OCR text on this page"),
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

    if wide_scan {
        ui.add_space(theme::SPACE_SM);
        let body_h = ui.available_height().max(260.0);
        let gap = theme::SPACE_MD;
        let total_w = ui.available_width();
        let left_w = ((total_w - gap) * 0.45).floor().max(240.0);
        let right_w = (total_w - gap - left_w).max(240.0);
        let margin = theme::SPACE_MD;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::NONE)
                        .corner_radius(theme::RADIUS_LG)
                        .inner_margin(egui::Margin::same(margin as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let inner_h = (body_h - 2.0 * margin).max(120.0);
                            ui.set_min_height(inner_h);
                            ScrollArea::vertical()
                                .id_salt("book-scan-scroll")
                                .auto_shrink([false, false])
                                .max_height(inner_h)
                                .show(ui, |ui| {
                                    draw_scan(ui, None);
                                });
                        });
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::NONE)
                        .corner_radius(theme::RADIUS_LG)
                        .inner_margin(egui::Margin::same(margin as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let inner_h = (body_h - 2.0 * margin).max(120.0);
                            ui.set_min_height(inner_h);
                            ScrollArea::vertical()
                                .id_salt("book-text-scroll")
                                .auto_shrink([false, false])
                                .max_height(inner_h)
                                .show(ui, |ui| {
                                    ui.set_max_width(
                                        ui.available_width().min(theme::MEASURE),
                                    );
                                    draw_text(ui);
                                });
                        });
                },
            );
        });
    } else {
        if scan_open {
            ui.add_space(theme::SPACE_SM);
            let max_h = (ui.available_height() * 0.45).clamp(160.0, 420.0);
            draw_scan(ui, Some(max_h));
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
                        draw_text(ui);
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
            ui.label(RichText::new(title).size(size).strong().color(color));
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

fn structure_tab(
    ui: &mut Ui,
    detail: &mut crate::app::Detail,
    page_count: u32,
    detected: &[DetectedChapter],
    lang: i18n::UiLanguage,
) {
    ui.horizontal_wrapped(|ui| {
        if widgets::ghost_button(ui, t(lang, "Kapitel hinzufügen", "Add chapter")).clicked() {
            detail.structure.chapters.push(lore_core::ChapterBoundary {
                start_page: 1,
                title: String::new(),
            });
        }
        if widgets::primary_button(ui, t(lang, "Struktur speichern", "Save structure")).clicked() {
            detail.structure_save = true;
        }
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new(t(
            lang,
            "Lore erkennt Kapitel automatisch aus Überschriften und Seitenumbrüchen. Manuelle Grenzen hier überschreiben diese Erkennung: Jede Zeile legt fest, dass ab dieser Seite ein neues Kapitel beginnt. Speichern baut die Passagen neu auf, damit Zitate, Kapitelanzeige und Filter den Namen tragen.",
            "Lore detects chapters automatically from headings and page breaks. Manual boundaries here override that: each row says a new chapter starts on that page. Saving rebuilds the passages so citations, chapter labels and filters use the name.",
        ))
        .size(theme::FONT_SMALL)
        .color(theme::TEXT_MUTED),
    );
    ui.add_space(4.0);
    ui.label(
        RichText::new(if detail.source_format == lore_core::SourceFormat::Pdf {
            t(
                lang,
                "Seitenzahlen sind Scan-Positionen, nicht die gedruckte Buchseite.",
                "Page numbers are scan positions, not the printed book page.",
            )
        } else {
            t(
                lang,
                "Positionen beziehen sich auf Abschnitte, Folien oder Bilder der Quelldatei.",
                "Positions refer to source sections, slides or images, not printed PDF pages.",
            )
        })
        .size(theme::FONT_CAPTION)
        .color(theme::TEXT_SOFT),
    );
    ui.add_space(8.0);

    ScrollArea::vertical()
        .id_salt("book-structure")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            widgets::section_label(
                ui,
                t(lang, "Manuelle Kapitelgrenzen", "Manual chapter boundaries"),
            );
            if detail.structure.chapters.is_empty() {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Keine manuellen Grenzen festgelegt – aktuell gilt die automatisch erkannte Struktur darunter.",
                        "No manual boundaries set — the automatically detected structure below is currently in use.",
                    ))
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT_MUTED),
                );
            } else {
                let mut remove = None;
                for (index, chapter) in detail.structure.chapters.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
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
                        let title_width = (ui.available_width() - 110.0).clamp(150.0, 520.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut chapter.title)
                                .hint_text(t(lang, "Kapitel 1 · Beispiel", "Unit 1 · Australia"))
                                .desired_width(title_width),
                        );
                        if widgets::ghost_button(ui, t(lang, "Entfernen", "Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                    ui.add_space(4.0);
                }
                if let Some(index) = remove {
                    detail.structure.chapters.remove(index);
                }
            }

            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                widgets::section_label(
                    ui,
                    t(lang, "Automatisch erkannt", "Detected automatically"),
                );
                if !detected.is_empty()
                    && widgets::ghost_button(
                        ui,
                        t(
                            lang,
                            "Erkannte Kapitel übernehmen",
                            "Use detected chapters",
                        ),
                    )
                    .on_hover_text(t(
                        lang,
                        "Kopiert die erkannten Kapitel in die manuellen Grenzen; du kannst sie vor dem Speichern anpassen.",
                        "Copies the detected chapters into the manual boundaries so you can adjust them before saving.",
                    ))
                    .clicked()
                {
                    detail.structure.chapters = detected
                        .iter()
                        .filter(|chapter| chapter.start_page > 0)
                        .map(|chapter| lore_core::ChapterBoundary {
                            start_page: chapter.start_page,
                            title: chapter.title.clone(),
                        })
                        .collect();
                }
            });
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
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    t(lang, "Seite", "Page"),
                                    chapter.start_page
                                ))
                                .size(theme::FONT_MICRO)
                                .color(theme::ACCENT_HOVER),
                            );
                            ui.label(
                                RichText::new(&chapter.title)
                                    .size(theme::FONT_SMALL)
                                    .strong()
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
                ui.add_space(4.0);
            }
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
                    if widgets::primary_button(ui, t(lang, "Speichern", "Save")).clicked() {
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
                        && widgets::primary_button(ui, t(lang, "Freigeben", "Approve")).clicked()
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
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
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
    egui::ComboBox::from_id_salt("book-extractor")
        .selected_text(
            extractor
                .map(|ext| i18n::extractor_choice_label(lang, ext))
                .unwrap_or(vault_default),
        )
        .show_ui(ui, |ui| {
            ui.selectable_value(extractor, None, vault_default);
            for value in lore_core::Extractor::ALL {
                ui.selectable_value(
                    extractor,
                    Some(value),
                    i18n::extractor_choice_label(lang, value),
                );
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
            egui::Grid::new("meta-grid")
                .num_columns(2)
                .spacing([theme::SPACE_MD, 9.0])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(t(lang, "Titel", "Title"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.title).desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new(t(lang, "Fach", "Subject"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.subject)
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new(t(lang, "Klassenstufe", "Grade"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.grade)
                            .hint_text("9, 9/10 or 5-7")
                            .desired_width(140.0),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new(t(lang, "Materialart", "Material type"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut detail.material_type)
                            .hint_text(t(
                                lang,
                                "book, worksheet, guide…",
                                "book, worksheet, guide…",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();

                    ui.label(
                        RichText::new(t(lang, "Sprache", "Language"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                    widgets::language_input_localized(ui, &mut detail.language, lang);
                    ui.end_row();

                    ui.label(
                        RichText::new(t(lang, "Extraktor", "Extractor"))
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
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
                    ui.end_row();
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
                    widgets::empty_state(
                        ui,
                        t(lang, "Bilddatei fehlt", "Crop not on disk"),
                        t(
                            lang,
                            "Diese Abbildung wurde verzeichnet, aber die Datei fehlt. Extrahiere das Material neu, um Ausschnitte wiederherzustellen.",
                            "The extraction recorded this figure, but its image file is missing. Re-extract the material to rebuild the crops.",
                        ),
                    );
                } else if app.images.failed(&path, 1400) {
                    widgets::empty_state(
                        ui,
                        t(lang, "Vorschau nicht verfügbar", "Preview unavailable"),
                        t(
                            lang,
                            "Die Bilddatei ist vorhanden, konnte aber nicht dekodiert werden.",
                            "The crop exists but could not be decoded. The file may be corrupt; re-extract the material to rebuild it.",
                        ),
                    );
                } else {
                    widgets::empty_state(
                        ui,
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
