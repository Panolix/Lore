use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Library,
    Jobs,
    Settings,
}

pub fn status_colors(status: folio_core::BookStatus) -> (Color32, Color32) {
    use folio_core::BookStatus::*;
    match status {
        Pending => (
            theme::TEXT_MUTED,
            Color32::from_rgba_unmultiplied(0x9c, 0xa3, 0xaf, 0x1f),
        ),
        Working => (theme::ACCENT, theme::ACCENT_SOFT),
        Extracted => (
            theme::PURPLE,
            Color32::from_rgba_unmultiplied(0x8b, 0x5c, 0xf6, 0x24),
        ),
        Ready => (
            theme::GREEN,
            Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x1f),
        ),
        Failed => (
            theme::RED,
            Color32::from_rgba_unmultiplied(0xef, 0x44, 0x44, 0x24),
        ),
    }
}

pub fn stage_colors(status: folio_core::StageStatus) -> (Color32, Color32) {
    use folio_core::StageStatus::*;
    match status {
        Pending => (theme::TEXT_SOFT, theme::PANEL_ELEVATED),
        Running => (theme::ACCENT, theme::ACCENT_SOFT),
        Done => (
            theme::GREEN,
            Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x1f),
        ),
        Failed => (
            theme::RED,
            Color32::from_rgba_unmultiplied(0xef, 0x44, 0x44, 0x24),
        ),
        Skipped => (theme::TEXT_MUTED, theme::PANEL_ELEVATED),
    }
}

/// Small uppercase status chip.
pub fn pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(10.0);
    let galley = ui.painter().layout_no_wrap(label.to_uppercase(), font, fg);
    let size = Vec2::new(galley.size().x + 16.0, 19.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::from(10), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

pub fn rail_button(ui: &mut Ui, icon: Icon, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());

    let bg = if selected {
        theme::ACCENT_SOFT
    } else if response.hovered() {
        theme::PANEL_ELEVATED
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(9), bg);
    }

    let color = if selected {
        theme::ACCENT
    } else if response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };

    paint_icon(ui.painter(), rect.center(), icon, color);
    response
}

fn paint_icon(painter: &egui::Painter, center: Pos2, icon: Icon, color: Color32) {
    match icon {
        Icon::Library => {
            for (index, width) in [17.0, 17.0, 11.0].into_iter().enumerate() {
                let y = center.y - 6.5 + index as f32 * 6.5;
                let rect =
                    egui::Rect::from_center_size(Pos2::new(center.x, y), Vec2::new(width, 2.6));
                painter.rect_filled(rect, CornerRadius::same(2), color);
            }
        }
        Icon::Jobs => {
            painter.circle_stroke(center, 7.5, Stroke::new(1.6, color));
            painter.line_segment(
                [center, center + Vec2::new(0.0, -4.5)],
                Stroke::new(1.6, color),
            );
            painter.line_segment(
                [center, center + Vec2::new(3.6, 1.8)],
                Stroke::new(1.6, color),
            );
        }
        Icon::Settings => {
            for (index, knob) in [0.0_f32, 8.0, -4.0].into_iter().enumerate() {
                let y = center.y - 6.0 + index as f32 * 6.0;
                painter.line_segment(
                    [Pos2::new(center.x - 8.0, y), Pos2::new(center.x + 8.0, y)],
                    Stroke::new(1.5, color),
                );
                painter.circle_filled(Pos2::new(center.x + knob, y), 2.1, color);
            }
        }
    }
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(10.0)
            .color(theme::TEXT_SOFT),
    );
    ui.add_space(2.0);
}

pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(12)
        .inner_margin(egui::Margin::same(16))
        .show(ui, add);
}

pub fn progress_bar(ui: &mut Ui, fraction: f32, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 4.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), theme::PANEL_ELEVATED);

    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.0 {
        let filled =
            egui::Rect::from_min_size(rect.min, Vec2::new(rect.width() * clamped, rect.height()));
        ui.painter()
            .rect_filled(filled, CornerRadius::same(2), color);
    }
}

/// A book row painted as a single widget: cheaper and sharper than nested layouts.
pub fn book_row(ui: &mut Ui, book: &folio_core::Book, selected: bool) -> Response {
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
            Pos2::new(rect.left() + 1.0, rect.center().y - 11.0),
            Vec2::new(2.0, 22.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), theme::ACCENT);
    }

    // Cover placeholder.
    let cover = egui::Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, rect.center().y - 19.0),
        Vec2::splat(38.0),
    );
    ui.painter()
        .rect_filled(cover, CornerRadius::same(7), theme::PANEL_ELEVATED);
    ui.painter().rect_stroke(
        cover,
        CornerRadius::same(7),
        Stroke::new(1.0, theme::BORDER),
        StrokeKind::Inside,
    );

    let initial = book
        .title
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    ui.painter().text(
        cover.center(),
        Align2::CENTER_CENTER,
        initial,
        FontId::proportional(16.0),
        if selected {
            theme::ACCENT
        } else {
            theme::TEXT_MUTED
        },
    );

    let text_left = rect.left() + 64.0;
    ui.painter().text(
        Pos2::new(text_left, rect.center().y - 9.0),
        Align2::LEFT_CENTER,
        truncate(&book.title, 58),
        FontId::proportional(13.5),
        theme::TEXT,
    );
    ui.painter().text(
        Pos2::new(text_left, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        truncate(&book.meta_line(), 64),
        FontId::proportional(11.0),
        theme::TEXT_MUTED,
    );

    // Status pill, right aligned.
    let (fg, bg) = status_colors(book.status);
    let label = book.status.label().to_uppercase();
    let galley = ui
        .painter()
        .layout_no_wrap(label, FontId::proportional(9.5), fg);
    let pill_size = Vec2::new(galley.size().x + 14.0, 18.0);
    let pill_rect = egui::Rect::from_min_size(
        Pos2::new(
            rect.right() - pill_size.x - 14.0,
            rect.center().y - pill_size.y * 0.5,
        ),
        pill_size,
    );
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::from(9), bg);
    ui.painter()
        .galley(pill_rect.center() - galley.size() * 0.5, galley, fg);

    response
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
