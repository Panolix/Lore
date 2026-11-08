use egui::{
    Align, Color32, CornerRadius, Layout, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use serde_json::json;

use crate::app::LoreApp;
use crate::theme;
use crate::widgets::{self, badge, kind_style, pill};

impl LoreApp {
    pub(crate) fn search_view(&mut self, ctx: &egui::Context) {
        let mut run = false;
        let mut copy: Option<String> = None;
        let mut selected = self.search.selected;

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
                widgets::page_header(
                    ui,
                    "Search",
                    Some("Every passage in the vault, with the exact context an agent receives."),
                    |ui| {
                        if !self.search.query.is_empty() {
                            ui.label(
                                RichText::new(format!("{} results", self.search.hits.len()))
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::TEXT_SOFT),
                            );
                        }
                    },
                );

                ui.add_space(theme::SPACE_LG);

                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 116.0).clamp(220.0, 780.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.search.query)
                            .hint_text("Brüche mit gemeinsamem Nenner…")
                            .desired_width(width)
                            .margin(Vec2::new(10.0, 8.0)),
                    );
                    if self.focus_search {
                        response.request_focus();
                        self.focus_search = false;
                    }
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        run = true;
                    }

                    if widgets::primary_button(ui, "Search").clicked() {
                        run = true;
                    }
                });

                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    let kinds: [(&str, Option<&str>); 6] = [
                        ("All", None),
                        ("Explanations", Some("explanation")),
                        ("Exercises", Some("exercise")),
                        ("Solutions", Some("solution")),
                        ("Summaries", Some("summary")),
                        ("Vocabulary", Some("vocabulary")),
                    ];

                    for (label, kind) in kinds {
                        let active = self.search.kind.as_deref() == kind;
                        if ui.selectable_label(active, label).clicked() {
                            self.search.kind = kind.map(str::to_string);
                            if !self.search.query.trim().is_empty() {
                                run = true;
                            }
                        }
                    }

                    ui.add_space(6.0);

                    let books: Vec<(i64, String)> = self
                        .books
                        .iter()
                        .map(|book| (book.id, book.title.clone()))
                        .collect();
                    let current = self
                        .search
                        .book_id
                        .and_then(|id| {
                            books
                                .iter()
                                .find(|(book_id, _)| *book_id == id)
                                .map(|(_, title)| title.clone())
                        })
                        .unwrap_or_else(|| "All materials".to_string());

                    egui::ComboBox::from_id_salt("search-book")
                        .selected_text(
                            RichText::new(widgets::truncate(&current, 28))
                                .size(theme::FONT_CAPTION),
                        )
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.search.book_id.is_none(), "All materials")
                                .clicked()
                            {
                                self.search.book_id = None;
                                run = true;
                            }
                            for (id, title) in &books {
                                if ui
                                    .selectable_label(
                                        self.search.book_id == Some(*id),
                                        widgets::truncate(title, 40),
                                    )
                                    .clicked()
                                {
                                    self.search.book_id = Some(*id);
                                    run = true;
                                }
                            }
                        });
                });

                ui.add_space(8.0);

                let has_embeddings = self
                    .store
                    .stats()
                    .map(|stats| stats.embeddings > 0)
                    .unwrap_or(false);

                let reranker_installed =
                    lore_core::models::by_id(&self.vault_config.reranker_model)
                        .map(|spec| spec.installed(&self.models_dir))
                        .unwrap_or(false);
                if !reranker_installed {
                    self.search.rerank = false;
                }

                ui.horizontal(|ui| {
                    let response = ui.add_enabled(
                        has_embeddings,
                        egui::Checkbox::new(
                            &mut self.search.hybrid,
                            RichText::new("Semantic").size(theme::FONT_SMALL),
                        ),
                    );
                    if response.changed() && !self.search.query.trim().is_empty() {
                        run = true;
                    }

                    let response = ui.add_enabled(
                        reranker_installed,
                        egui::Checkbox::new(
                            &mut self.search.rerank,
                            RichText::new("Rerank").size(theme::FONT_SMALL),
                        ),
                    );
                    if response.changed() && !self.search.query.trim().is_empty() {
                        run = true;
                    }

                    let detail = if !has_embeddings {
                        "Add an embedding model in Models to enable semantic search"
                    } else if self.search.rerank {
                        "Keyword + semantic search, then reranked"
                    } else {
                        "Keyword + semantic search"
                    };
                    ui.label(
                        RichText::new(detail)
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    );
                });

                ui.add_space(12.0);

                if run {
                    self.run_search();
                    selected = self.search.selected;
                }

                if self.search.query.trim().is_empty() {
                    widgets::empty_state(
                        ui,
                        "Search your library",
                        "Try “gemeinsamer Nenner”, “Photosynthese”, or an exercise number.",
                    );
                    return;
                }

                if self.search.hits.is_empty() {
                    widgets::empty_state(
                        ui,
                        "No matches",
                        "Try fewer words, or widen the type and material filters.",
                    );
                    return;
                }

                let height = (ui.available_height() - 8.0).max(280.0);

                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(430.0, height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ScrollArea::vertical()
                                .id_salt("search-hits")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for (index, hit) in self.search.hits.iter().enumerate() {
                                        if hit_row(ui, hit, selected == Some(index)) {
                                            selected = Some(index);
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
                            if let Some(index) = selected
                                && let Some(hit) = self.search.hits.get(index).cloned()
                            {
                                hit_context(
                                    ui,
                                    ctx,
                                    &hit,
                                    &mut copy,
                                    &mut self.images,
                                    &self.vault,
                                );
                            }
                        },
                    );
                });
            });

        self.search.selected = selected;

        if let Some(text) = copy {
            ctx.copy_text(text);
            self.set_toast("Copied to clipboard", false);
        }
    }
}

fn hit_row(ui: &mut Ui, hit: &lore_core::SearchHit, selected: bool) -> bool {
    let (fg, bg) = kind_style(&hit.kind);

    let response = egui::Frame::new()
        .fill(if selected {
            theme::ACCENT_FAINT
        } else {
            Color32::TRANSPARENT
        })
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(widgets::truncate(&hit.book_title, 30))
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT),
                );
                ui.label(
                    RichText::new(format!("p.{}", hit.pages))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    badge(ui, &kind_label(&hit.kind), fg, bg);
                });
            });

            ui.add_space(2.0);
            let breadcrumb = hit
                .section
                .clone()
                .or_else(|| hit.chapter.clone())
                .unwrap_or_default();
            if !breadcrumb.is_empty() {
                ui.label(
                    RichText::new(widgets::truncate(&breadcrumb, 48))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                );
            }

            ui.add_space(3.0);
            ui.label(
                RichText::new(widgets::truncate(&clean_snippet(&hit.snippet), 120))
                    .size(theme::FONT_SMALL)
                    .color(if selected {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_SOFT
                    }),
            );
        })
        .response;

    let response = response.interact(Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, theme::BORDER_SOFT),
            StrokeKind::Inside,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn hit_context(
    ui: &mut Ui,
    ctx: &egui::Context,
    hit: &lore_core::SearchHit,
    copy: &mut Option<String>,
    images: &mut crate::images::ImageCache,
    vault: &lore_core::Vault,
) {
    let (fg, bg) = kind_style(&hit.kind);

    ui.horizontal(|ui| {
        pill(ui, &hit.kind, fg, bg);
        ui.label(
            RichText::new(widgets::truncate(&hit.book_title, 30))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, "Copy text").clicked() {
                *copy = Some(hit.text.clone());
            }
        });
    });
    ui.label(
        RichText::new(format!(
            "scan p.{} · printed p.{}",
            hit.pages,
            hit.printed_pages.as_deref().unwrap_or("?")
        ))
        .size(theme::FONT_MICRO)
        .color(theme::TEXT_SOFT),
    );

    ui.add_space(4.0);

    if let Some(chapter) = &hit.chapter {
        ui.label(
            RichText::new(widgets::truncate(chapter, 70))
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
        );
    }
    if let Some(section) = &hit.section {
        ui.label(
            RichText::new(widgets::truncate(section, 70))
                .size(theme::FONT_SMALL)
                .strong(),
        );
    }

    ui.add_space(8.0);

    let start_page = hit
        .pages
        .split('-')
        .next()
        .and_then(|page| page.parse::<u32>().ok());
    if let Some(page) = start_page {
        let image_path = vault
            .book_dir(&hit.book_slug)
            .join("pages")
            .join(format!("page-{page:04}.png"));
        if image_path.is_file() {
            egui::CollapsingHeader::new(
                RichText::new(format!("Page image · scan {page}"))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
            )
            .id_salt("hit-page-image")
            .show(ui, |ui| {
                if let Some(texture) = images.get(ctx, &image_path, 1600) {
                    let width = ui.available_width().min(900.0);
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
                ui.add_space(4.0);
                if widgets::ghost_button(ui, "Open full size").clicked() {
                    crate::app::reveal(&image_path);
                }
            });
            ui.add_space(6.0);
        }
    }

    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let max_height = (ui.available_height() - 120.0).max(160.0);
            ScrollArea::vertical()
                .id_salt("hit-body")
                .auto_shrink([false, false])
                .max_height(max_height)
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(720.0));
                    ui.add(egui::Label::new(
                        RichText::new(&hit.text)
                            .size(theme::FONT_BODY)
                            .line_height(Some(theme::FONT_BODY * 1.5))
                            .color(theme::TEXT),
                    ));
                });
        });

    ui.add_space(4.0);

    let payload = json!({
        "book": hit.book_title,
        "chapter": hit.chapter,
        "section": hit.section,
        "pages": hit.pages,
        "kind": hit.kind,
        "chunk_id": hit.chunk_id,
        "text": hit.text,
    });
    let pretty = serde_json::to_string_pretty(&payload).unwrap_or_default();

    egui::CollapsingHeader::new(
        RichText::new("Agent context")
            .size(theme::FONT_CAPTION)
            .color(theme::TEXT_SOFT),
    )
    .id_salt("agent-context")
    .show(ui, |ui| {
        if ui.button("Copy JSON").clicked() {
            *copy = Some(pretty.clone());
        }
        ui.add(egui::Label::new(
            RichText::new(&pretty)
                .monospace()
                .size(theme::FONT_MICRO)
                .color(theme::TEXT_SOFT),
        ));
    });
}

fn kind_label(kind: &str) -> String {
    let mut chars = kind.chars();
    let mut out = String::new();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out
}

fn clean_snippet(snippet: &str) -> String {
    snippet
        .replace('«', "[")
        .replace('»', "]")
        .replace('\n', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
