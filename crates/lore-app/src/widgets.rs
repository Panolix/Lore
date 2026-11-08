use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Library,
    Jobs,
    Search,
    Catalog,
    Review,
    Health,
    Models,
    Settings,
}

pub fn status_colors(status: lore_core::BookStatus) -> (Color32, Color32) {
    use lore_core::BookStatus::*;
    match status {
        Pending => (
            theme::TEXT_MUTED,
            Color32::from_rgba_unmultiplied(0x9c, 0xa3, 0xaf, 0x1f),
        ),
        Working => (theme::ACCENT, theme::ACCENT_SOFT),
        Extracted => (
            theme::PURPLE,
            Color32::from_rgba_unmultiplied(0x8b, 0x5c, 0xf6, 0x26),
        ),
        Ready => (
            theme::GREEN,
            Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x20),
        ),
        Failed => (
            theme::RED,
            Color32::from_rgba_unmultiplied(0xef, 0x44, 0x44, 0x26),
        ),
    }
}

pub fn stage_colors(status: lore_core::StageStatus) -> (Color32, Color32) {
    use lore_core::StageStatus::*;
    match status {
        Pending => (theme::TEXT_SOFT, theme::PANEL_ELEVATED),
        Running => (theme::ACCENT, theme::ACCENT_SOFT),
        Done => (
            theme::GREEN,
            Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x20),
        ),
        Failed => (
            theme::RED,
            Color32::from_rgba_unmultiplied(0xef, 0x44, 0x44, 0x26),
        ),
        Skipped => (theme::TEXT_MUTED, theme::PANEL_ELEVATED),
    }
}

/// Passage-kind chips are neutral: colour is reserved for status and errors.
pub fn kind_style(_kind: &str) -> (Color32, Color32) {
    (theme::TEXT_MUTED, theme::PANEL_ELEVATED)
}

fn button_style(
    ui: &mut Ui,
    label: impl Into<String>,
    fg: Color32,
    fill: Option<Color32>,
    stroke: Option<Stroke>,
) -> Response {
    let mut button = egui::Button::new(
        egui::RichText::new(label.into())
            .size(theme::FONT_SMALL)
            .color(fg),
    )
    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
    .min_size(Vec2::new(0.0, 34.0));
    if let Some(fill) = fill {
        button = button.fill(fill);
    }
    if let Some(stroke) = stroke {
        button = button.stroke(stroke);
    }
    ui.add(button)
}

/// The one primary action on a screen.
pub fn primary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    button_style(
        ui,
        label,
        theme::ON_ACCENT,
        Some(theme::ACCENT),
        Some(Stroke::new(1.0, theme::ACCENT)),
    )
}

/// A normal action beside a primary one.
pub fn secondary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    button_style(
        ui,
        label,
        theme::TEXT,
        Some(theme::PANEL),
        Some(Stroke::new(1.0, theme::BORDER)),
    )
}

/// A low-emphasis action in a toolbar or row.
pub fn ghost_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    button_style(ui, label, theme::TEXT_MUTED, None, None)
}

/// Destructive actions only.
pub fn danger_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    button_style(
        ui,
        label,
        theme::RED,
        Some(theme::PANEL),
        Some(Stroke::new(1.0, theme::tint(theme::RED, 0x60))),
    )
}

/// A square icon-sized button, for example the Library "+" action.
#[allow(dead_code)]
pub fn icon_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    let mut button = egui::Button::new(
        egui::RichText::new(label.into())
            .size(theme::FONT_SMALL)
            .color(theme::TEXT),
    )
    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
    .min_size(Vec2::new(32.0, 28.0));
    if ui.visuals().dark_mode {
        button = button.fill(theme::PANEL);
    }
    ui.add(button)
}

pub fn pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(theme::FONT_MICRO);
    let galley = ui.painter().layout_no_wrap(label.to_uppercase(), font, fg);
    let size = Vec2::new(galley.size().x + 18.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(theme::FONT_MICRO);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 14.0, 21.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

pub fn rail_button(ui: &mut Ui, icon: Icon, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());

    let bg = if selected {
        theme::ACCENT_SOFT
    } else if response.hovered() {
        theme::PANEL_ELEVATED
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    }

    let color = if selected {
        theme::ACCENT
    } else if response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };

    paint_icon(ui.painter(), rect.center(), icon, color);

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn paint_icon(painter: &egui::Painter, center: Pos2, icon: Icon, color: Color32) {
    match icon {
        Icon::Library => {
            for (index, width) in [18.0, 18.0, 11.0].into_iter().enumerate() {
                let y = center.y - 7.0 + index as f32 * 7.0;
                let rect =
                    egui::Rect::from_center_size(Pos2::new(center.x, y), Vec2::new(width, 2.8));
                painter.rect_filled(rect, CornerRadius::same(2), color);
            }
        }
        Icon::Jobs => {
            painter.circle_stroke(center, 8.0, Stroke::new(1.8_f32, color));
            painter.line_segment(
                [center, center + Vec2::new(0.0, -4.8)],
                Stroke::new(1.8_f32, color),
            );
            painter.line_segment(
                [center, center + Vec2::new(3.8, 1.9)],
                Stroke::new(1.8_f32, color),
            );
        }
        Icon::Search => {
            painter.circle_stroke(
                center + Vec2::new(-1.5, -1.5),
                6.5,
                Stroke::new(1.9_f32, color),
            );
            painter.line_segment(
                [center + Vec2::new(3.0, 3.0), center + Vec2::new(7.4, 7.4)],
                Stroke::new(1.9_f32, color),
            );
        }
        Icon::Catalog => {
            for (index, height) in [14.0, 10.0, 12.0].into_iter().enumerate() {
                let x = center.x - 6.0 + index as f32 * 6.0;
                let rect =
                    egui::Rect::from_center_size(Pos2::new(x, center.y), Vec2::new(4.0, height));
                painter.rect_filled(rect, CornerRadius::same(1), color);
            }
        }
        Icon::Review => {
            painter.circle_stroke(center, 8.0, Stroke::new(1.8_f32, color));
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-4.2, 0.0),
                    center + Vec2::new(-1.2, 3.2),
                    center + Vec2::new(4.6, -3.4),
                ],
                Stroke::new(1.8_f32, color),
            ));
        }
        Icon::Health => {
            painter.circle_stroke(center, 8.0, Stroke::new(1.7_f32, color));
            painter.line_segment(
                [center + Vec2::new(-4.5, 0.0), center + Vec2::new(-1.0, 0.0)],
                Stroke::new(1.7_f32, color),
            );
            painter.line_segment(
                [center + Vec2::new(-1.0, 0.0), center + Vec2::new(0.0, -3.8)],
                Stroke::new(1.7_f32, color),
            );
            painter.line_segment(
                [center + Vec2::new(0.0, -3.8), center + Vec2::new(1.5, 3.0)],
                Stroke::new(1.7_f32, color),
            );
            painter.line_segment(
                [center + Vec2::new(1.5, 3.0), center + Vec2::new(2.5, 0.0)],
                Stroke::new(1.7_f32, color),
            );
            painter.line_segment(
                [center + Vec2::new(2.5, 0.0), center + Vec2::new(5.0, 0.0)],
                Stroke::new(1.7_f32, color),
            );
        }
        Icon::Models => {
            let rect = egui::Rect::from_center_size(center, Vec2::new(16.0, 16.0));
            painter.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.4_f32, color),
                StrokeKind::Inside,
            );
            for index in 0..3 {
                let y = center.y - 4.0 + index as f32 * 4.0;
                painter.line_segment(
                    [Pos2::new(center.x - 5.0, y), Pos2::new(center.x + 5.0, y)],
                    Stroke::new(1.2_f32, color),
                );
            }
            painter.circle_filled(Pos2::new(center.x + 5.0, center.y - 5.0), 1.6, color);
        }
        Icon::Settings => {
            for (index, knob) in [0.0_f32, 8.0, -4.0].into_iter().enumerate() {
                let y = center.y - 6.5 + index as f32 * 6.5;
                painter.line_segment(
                    [Pos2::new(center.x - 8.5, y), Pos2::new(center.x + 8.5, y)],
                    Stroke::new(1.6_f32, color),
                );
                painter.circle_filled(Pos2::new(center.x + knob, y), 2.3, color);
            }
        }
    }
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(theme::FONT_MICRO)
            .color(theme::TEXT_SOFT),
    );
    ui.add_space(3.0);
}

pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> egui::Response {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(theme::RADIUS_LG)
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.vertical(|ui| add(ui));
        })
        .response
}

pub fn progress_bar(ui: &mut Ui, fraction: f32, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 5.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), theme::PANEL_ELEVATED);

    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.0 {
        let filled =
            egui::Rect::from_min_size(rect.min, Vec2::new(rect.width() * clamped, rect.height()));
        ui.painter()
            .rect_filled(filled, CornerRadius::same(3), color);
    }
}

pub fn stat_card(ui: &mut Ui, label: &str, value: &str, hint: &str, accent: Color32) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(13)
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_min_width(164.0);
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(value)
                        .size(theme::FONT_DISPLAY)
                        .strong()
                        .color(accent),
                );
                ui.add_space(1.0);
                ui.label(
                    egui::RichText::new(label)
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
                ui.label(
                    egui::RichText::new(hint)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                );
            });
        });
}

pub fn tab(ui: &mut Ui, label: &str, count: Option<usize>, selected: bool) -> Response {
    let text = match count {
        Some(count) => format!("{label}   {count}"),
        None => label.to_string(),
    };
    let font = FontId::proportional(theme::FONT_BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), font.clone(), theme::TEXT_MUTED);
    let size = Vec2::new(galley.size().x + 26.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(9), theme::ACCENT_SOFT);
        let underline = egui::Rect::from_min_size(
            Pos2::new(rect.left() + 9.0, rect.bottom() - 3.0),
            Vec2::new(rect.width() - 18.0, 2.0),
        );
        ui.painter()
            .rect_filled(underline, CornerRadius::same(1), theme::ACCENT);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(9), theme::PANEL);
    }

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    let color = if selected {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    ui.painter().text(
        rect.center() - Vec2::new(0.0, 1.0),
        Align2::CENTER_CENTER,
        text,
        font,
        color,
    );

    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn empty_state(ui: &mut Ui, title: &str, body: &str) {
    ui.add_space(44.0);
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new(title)
                .size(theme::FONT_H2)
                .color(theme::TEXT),
        );
        ui.add_space(5.0);
        ui.label(
            egui::RichText::new(body)
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
    });
}

/// Compact row for the library sidebar.
pub fn book_row(ui: &mut Ui, book: &lore_core::Book, selected: bool) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 66.0), Sense::click());

    if !ui.is_rect_visible(rect) {
        return response;
    }

    let bg = if selected {
        theme::ACCENT_FAINT
    } else if response.hovered() {
        theme::PANEL
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    }

    if selected {
        let bar = egui::Rect::from_min_size(
            Pos2::new(rect.left() + 1.0, rect.center().y - 12.0),
            Vec2::new(2.0, 24.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), theme::ACCENT);
    }

    let cover = egui::Rect::from_min_size(
        Pos2::new(rect.left() + 12.0, rect.center().y - 19.0),
        Vec2::splat(38.0),
    );
    ui.painter()
        .rect_filled(cover, CornerRadius::same(8), theme::PANEL_ELEVATED);
    ui.painter().rect_stroke(
        cover,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, theme::BORDER),
        StrokeKind::Inside,
    );

    ui.painter().text(
        cover.center(),
        Align2::CENTER_CENTER,
        book.title
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string(),
        FontId::proportional(16.0),
        if selected {
            theme::ACCENT
        } else {
            theme::TEXT_MUTED
        },
    );

    ui.painter().text(
        Pos2::new(rect.left() + 62.0, rect.center().y - 10.0),
        Align2::LEFT_CENTER,
        truncate(&book.title, 30),
        FontId::proportional(13.5),
        theme::TEXT,
    );
    let meta = match (book.subject.is_empty(), book.grade) {
        (false, Some(grade)) => format!("{} · Grade {}", book.subject, grade),
        (false, None) => book.subject.clone(),
        (true, Some(grade)) => format!("Grade {}", grade),
        (true, None) => book.language.to_uppercase(),
    };
    let meta = if book.material_type != "book" {
        format!("{} · {}", book.material_type, meta)
    } else {
        meta
    };

    ui.painter().text(
        Pos2::new(rect.left() + 62.0, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        truncate(&meta, 30),
        FontId::proportional(theme::FONT_CAPTION),
        theme::TEXT_MUTED,
    );

    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, book.title.as_str())
    });

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Full-width library row with counts. The dashboard table uses this.
pub fn library_row(ui: &mut Ui, book: &lore_core::Book, selected: bool) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 58.0), Sense::click());

    if !ui.is_rect_visible(rect) {
        return response;
    }

    let bg = if selected {
        theme::ACCENT_FAINT
    } else if response.hovered() {
        theme::PANEL
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(9), bg);
    }

    if selected {
        let bar = egui::Rect::from_min_size(
            Pos2::new(rect.left() + 1.0, rect.center().y - 13.0),
            Vec2::new(2.0, 26.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), theme::ACCENT);
    }

    let (fg, bg) = status_colors(book.status);
    let status_label = book.status.label().to_uppercase();
    let status_galley =
        ui.painter()
            .layout_no_wrap(status_label, FontId::proportional(theme::FONT_CAPTION), fg);
    let status_width = status_galley.size().x + 18.0;

    let status_x = rect.right() - 14.0;
    let figures_x = status_x - 110.0;
    let chunks_x = figures_x - 78.0;
    let pages_x = chunks_x - 78.0;
    let title_right = pages_x - 26.0;

    let max_chars = (((title_right - rect.left() - 16.0) / 7.4).max(12.0)) as usize;
    ui.painter().text(
        Pos2::new(rect.left() + 14.0, rect.center().y - 9.0),
        Align2::LEFT_CENTER,
        truncate(&book.title, max_chars),
        FontId::proportional(14.0),
        theme::TEXT,
    );

    let subject = if book.subject.is_empty() {
        "—".to_string()
    } else {
        book.subject.clone()
    };
    let grade = book
        .grade
        .map(|grade| format!("  ·  Grade {grade}"))
        .unwrap_or_default();
    let meta = format!("{subject}{grade}  ·  {}", book.language.to_uppercase());
    let meta = if book.material_type != "book" {
        format!("{}  ·  {meta}", book.material_type)
    } else {
        meta
    };

    ui.painter().text(
        Pos2::new(rect.left() + 14.0, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        truncate(&meta, max_chars + 8),
        FontId::proportional(theme::FONT_CAPTION),
        theme::TEXT_MUTED,
    );

    let number = |ui: &egui::Ui, x: f32, value: String| {
        ui.painter().text(
            Pos2::new(x, rect.center().y),
            Align2::RIGHT_CENTER,
            value,
            FontId::monospace(theme::FONT_SMALL),
            theme::TEXT_MUTED,
        );
    };

    number(
        ui,
        pages_x,
        if book.page_count > 0 {
            book.page_count.to_string()
        } else {
            "—".to_string()
        },
    );
    number(ui, chunks_x, book.chunk_count.to_string());
    number(ui, figures_x, book.figure_count.to_string());

    let pill_rect = egui::Rect::from_min_size(
        Pos2::new(
            status_x - status_width,
            rect.center().y - status_galley.size().y * 0.5 - 5.0,
        ),
        Vec2::new(status_width, 21.0),
    );
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(11), bg);
    ui.painter().galley(
        pill_rect.center() - status_galley.size() * 0.5,
        status_galley,
        fg,
    );

    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{} · {}", book.title, book.meta_line()),
        )
    });

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn table_header(ui: &mut Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::hover());
    let font = FontId::monospace(theme::FONT_CAPTION);
    let color = theme::TEXT_SOFT;

    ui.painter().text(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        "MATERIAL",
        font.clone(),
        color,
    );

    let status_x = rect.right() - 14.0;
    let figures_x = status_x - 110.0;
    let chunks_x = figures_x - 78.0;
    let pages_x = chunks_x - 78.0;

    for (x, label) in [
        (pages_x, "PAGES"),
        (chunks_x, "PASSAGES"),
        (figures_x, "FIGURES"),
    ] {
        ui.painter().text(
            Pos2::new(x, rect.center().y),
            Align2::RIGHT_CENTER,
            label,
            font.clone(),
            color,
        );
    }
    ui.painter().text(
        Pos2::new(status_x, rect.center().y),
        Align2::RIGHT_CENTER,
        "STATUS",
        font,
        color,
    );
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
