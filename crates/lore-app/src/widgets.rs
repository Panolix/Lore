use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Response, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2,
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
        Pending => (theme::TEXT_MUTED, theme::tint(theme::TEXT_MUTED, 0x1f)),
        Working => (theme::ACCENT, theme::ACCENT_SOFT),
        Extracted => (theme::PURPLE, theme::tint(theme::PURPLE, 0x26)),
        Ready => (theme::GREEN, theme::tint(theme::GREEN, 0x20)),
        Failed => (theme::RED, theme::tint(theme::RED, 0x26)),
    }
}

pub fn stage_colors(status: lore_core::StageStatus) -> (Color32, Color32) {
    use lore_core::StageStatus::*;
    match status {
        Pending => (theme::TEXT_SOFT, theme::PANEL_ELEVATED),
        Running => (theme::ACCENT, theme::ACCENT_SOFT),
        Done => (theme::GREEN, theme::tint(theme::GREEN, 0x20)),
        Failed => (theme::RED, theme::tint(theme::RED, 0x26)),
        Skipped => (theme::TEXT_MUTED, theme::PANEL_ELEVATED),
    }
}

/// Passage-kind chips are neutral: colour is reserved for status and errors.
pub fn kind_style(_kind: &str) -> (Color32, Color32) {
    (theme::TEXT_MUTED, theme::PANEL_ELEVATED)
}

// ------------------------------------------------------------------ buttons

/// Buttons are painted here rather than delegated to `egui::Button`: passing
/// an explicit fill to egui disables its hover visual, which made ghost and
/// icon buttons feel dead next to the rest of the UI.
#[allow(clippy::too_many_arguments)]
fn paint_button(
    ui: &mut Ui,
    label: &str,
    fg: Color32,
    hover_fg: Color32,
    fill: Color32,
    hover_fill: Color32,
    stroke: Stroke,
    height: f32,
    width: Option<f32>,
) -> Response {
    let font = FontId::proportional(theme::FONT_SMALL);
    let probe = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), fg);
    let width = width.unwrap_or(probe.size().x + 24.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let enabled = response.enabled();
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let motion = if pressed {
        1.0
    } else {
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), hovered, 0.12)
    };
    let mut bg = theme::lerp_color(fill, hover_fill, motion);
    let mut text_color = theme::lerp_color(fg, hover_fg, motion);
    let mut stroke = stroke;
    if !enabled {
        bg = if bg == Color32::TRANSPARENT {
            bg
        } else {
            bg.gamma_multiply(0.55)
        };
        text_color = text_color.gamma_multiply(0.5);
        stroke.color = stroke.color.gamma_multiply(0.45);
    }
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    }
    if stroke != Stroke::NONE {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            stroke,
            StrokeKind::Inside,
        );
    }

    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, text_color);

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.5_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label)
    });
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// The one primary action on a screen.
pub fn primary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::ON_ACCENT,
        theme::ON_ACCENT,
        theme::ACCENT,
        theme::ACCENT_HOVER,
        Stroke::NONE,
        32.0,
        None,
    )
}

/// A normal action beside a primary one. Filled, not outlined.
pub fn secondary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::TEXT,
        theme::TEXT,
        theme::BUTTON_BG,
        theme::BUTTON_BG_HOVER,
        Stroke::NONE,
        30.0,
        None,
    )
}

/// A low-emphasis action in a toolbar or row. Flat until hovered.
pub fn ghost_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::TEXT_MUTED,
        theme::TEXT,
        Color32::TRANSPARENT,
        theme::BUTTON_BG,
        Stroke::NONE,
        30.0,
        None,
    )
}

/// A square, low-emphasis control for a glyph such as a chevron.
pub fn icon_button(ui: &mut Ui, glyph: &str) -> Response {
    paint_button(
        ui,
        glyph,
        theme::TEXT_MUTED,
        theme::TEXT,
        Color32::TRANSPARENT,
        theme::BUTTON_BG,
        Stroke::NONE,
        28.0,
        Some(28.0),
    )
}

/// Destructive actions only, and only behind a confirmation.
pub fn danger_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::RED,
        theme::RED,
        Color32::TRANSPARENT,
        theme::tint(theme::RED, 0x1e),
        Stroke::new(1.0_f32, theme::tint(theme::RED, 0x55)),
        30.0,
        None,
    )
}

// --------------------------------------------------------------- structure

/// A small uppercase label that opens a group of controls.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(theme::SPACE_XS);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(theme::FONT_MICRO)
            .color(theme::TEXT_SOFT)
            .extra_letter_spacing(theme::TRACKING),
    );
    ui.add_space(theme::SPACE_XS);
}

/// Centres a bounded column so text never runs the width of the window.
pub fn content(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let width = ui.available_width().min(theme::CONTENT_MAX);
    let pad = ((ui.available_width() - width) * 0.5).max(0.0);
    ui.horizontal_top(|ui| {
        if pad > 0.0 {
            ui.add_space(pad);
        }
        ui.vertical(|ui| {
            ui.set_width(width);
            add(ui);
        });
    });
}

/// Screen title, optional one-line subtitle, actions on the right.
pub fn page_header(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    actions: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(theme::FONT_DISPLAY).strong());
            if let Some(subtitle) = subtitle {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(subtitle)
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                );
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            actions(ui)
        });
    });
}

pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> egui::Response {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(theme::RADIUS_LG)
        .inner_margin(egui::Margin::same(theme::SPACE_LG as i8))
        .show(ui, |ui| {
            ui.vertical(|ui| add(ui));
        })
        .response
}

/// Consistent right-aligned modal footer with a hairline separator above.
/// Callers supply actions in right-to-left order (primary/destructive first,
/// `Cancel` second).
pub fn modal_actions(ui: &mut Ui, add_right_to_left: impl FnOnce(&mut Ui)) {
    ui.add_space(theme::SPACE_MD);
    let (rule, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rule, 0, theme::BORDER);
    ui.add_space(theme::SPACE_MD);
    ui.with_layout(
        egui::Layout::right_to_left(egui::Align::Center),
        add_right_to_left,
    );
}

pub fn progress_bar(ui: &mut Ui, fraction: f32, color: Color32) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 4.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), theme::PANEL_ELEVATED);

    let clamped =
        ui.ctx()
            .animate_value_with_time(response.id.with("bar"), fraction.clamp(0.0, 1.0), 0.16);
    if clamped > 0.002 {
        let filled =
            egui::Rect::from_min_size(rect.min, Vec2::new(rect.width() * clamped, rect.height()));
        ui.painter()
            .rect_filled(filled, CornerRadius::same(2), color);
    }
}

// ------------------------------------------------------------------ labels

pub fn pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(theme::FONT_MICRO);
    let galley = ui.painter().layout_no_wrap(label.to_uppercase(), font, fg);
    let size = Vec2::new(galley.size().x + 14.0, 19.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(theme::FONT_CAPTION);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 14.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

pub fn empty_state(ui: &mut Ui, title: &str, body: &str) {
    ui.add_space(theme::SPACE_XXL);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).size(theme::FONT_H2).color(theme::TEXT));
        ui.add_space(theme::SPACE_XS);
        ui.label(
            RichText::new(body)
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
    });
}

// ---------------------------------------------------------------- nav

/// A labelled navigation row in the app sidebar.
pub fn nav_item(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());

    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    let select_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("select"), selected, 0.14);

    let hover_bg = theme::lerp_color(Color32::TRANSPARENT, theme::PANEL, hover_t);
    let bg = theme::lerp_color(hover_bg, theme::ACCENT_SOFT, select_t);
    if bg.a() > 0 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    }

    let color = theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, hover_t.max(select_t));

    let icon_center = Pos2::new(rect.left() + 22.0, rect.center().y);
    paint_icon(ui.painter(), icon_center, icon, color);

    ui.painter().text(
        Pos2::new(rect.left() + 42.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(theme::FONT_BODY),
        color,
    );

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.5_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            label,
        )
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Icon-only navigation row for the collapsed rail. The tooltip carries the
/// label and the same selected state as the expanded row.
pub fn nav_icon(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());

    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    let select_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("select"), selected, 0.14);

    let hover_bg = theme::lerp_color(Color32::TRANSPARENT, theme::PANEL, hover_t);
    let bg = theme::lerp_color(hover_bg, theme::ACCENT_SOFT, select_t);
    if bg.a() > 0 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    }

    let color = theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, hover_t.max(select_t));
    paint_icon(ui.painter(), rect.center(), icon, color);

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.5_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            label,
        )
    });
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Underline tabs. One row, no counts in bubbles, selected state is a rule.
pub fn tab(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let font = FontId::proportional(theme::FONT_BODY);
    let probe = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), theme::TEXT);
    let size = Vec2::new(probe.size().x + 20.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() && !selected,
        0.12,
    );
    let select_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("select"), selected, 0.14);

    if hover_t > 0.01 {
        let bg = theme::lerp_color(Color32::TRANSPARENT, theme::PANEL, hover_t);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    }

    let text_color = theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, select_t.max(hover_t * 0.7));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );

    if select_t > 0.01 {
        let max_w = rect.width() - 20.0;
        let line_w = max_w * select_t;
        let underline = egui::Rect::from_center_size(
            Pos2::new(rect.center().x, rect.bottom() - 1.0),
            Vec2::new(line_w, 2.0),
        );
        ui.painter()
            .rect_filled(underline, CornerRadius::same(1), theme::ACCENT);
    }

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.5_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            label,
        )
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------------- cards

/// A material card for the Library grid. Returns the click response.
pub fn book_card(ui: &mut Ui, book: &lore_core::Book, selected: bool) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 76.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    let select_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("select"), selected, 0.14);

    let hover_bg = theme::lerp_color(theme::PANEL, theme::PANEL_ELEVATED, hover_t);
    let bg = theme::lerp_color(hover_bg, theme::ACCENT_SOFT, select_t);
    let hover_border = theme::lerp_color(theme::BORDER, theme::BORDER_SOFT, hover_t);
    let border = theme::lerp_color(hover_border, theme::ACCENT, select_t);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_LG), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_LG),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    // Monogram tile stands in for a cover until covers exist.
    let cover = egui::Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, rect.center().y - 24.0),
        Vec2::new(38.0, 48.0),
    );
    ui.painter()
        .rect_filled(cover, CornerRadius::same(6), theme::PANEL_ELEVATED);
    ui.painter().text(
        cover.center(),
        Align2::CENTER_CENTER,
        book.title
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string(),
        FontId::proportional(theme::FONT_TITLE),
        theme::ACCENT,
    );

    let text_left = rect.left() + 66.0;
    let text_right_pad = 108.0;
    let text_width = (rect.width() - text_left + rect.left() - text_right_pad).max(60.0);
    let title = truncate_to_width(&book.title, text_width, theme::FONT_H2);
    ui.painter().text(
        Pos2::new(text_left, rect.center().y - 11.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(theme::FONT_H2),
        theme::TEXT,
    );

    let meta = book_meta_line(book);
    ui.painter().text(
        Pos2::new(text_left, rect.center().y + 11.0),
        Align2::LEFT_CENTER,
        truncate_to_width(&meta, text_width, theme::FONT_CAPTION),
        FontId::proportional(theme::FONT_CAPTION),
        theme::TEXT_MUTED,
    );

    // Status lives at the right edge, dot plus word.
    let (fg, _) = status_colors(book.status);
    let label = book.status.label().to_uppercase();
    let galley = ui
        .painter()
        .layout_no_wrap(label, FontId::proportional(theme::FONT_MICRO), fg);
    let label_x = rect.right() - 16.0 - galley.size().x;
    ui.painter().galley(
        Pos2::new(label_x, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    ui.painter()
        .circle_filled(Pos2::new(label_x - 9.0, rect.center().y), 3.0, fg);

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_LG),
            Stroke::new(1.5_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            book.title.as_str(),
        )
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn book_meta_line(book: &lore_core::Book) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !book.material_type.is_empty() && book.material_type != "book" {
        parts.push(capitalize(&book.material_type));
    }
    if !book.subject.is_empty() {
        parts.push(capitalize(&book.subject));
    }
    let grades = book.effective_grades();
    if !grades.is_empty() {
        parts.push(lore_core::format_grades_label(&grades));
    }
    if parts.is_empty() {
        parts.push(book.language.to_uppercase());
    }
    parts.join(" · ")
}

/// Language field with the common choices as one-click pills. The free-text
/// field stays available for other languages and for OCR-style hints.
pub fn language_input(ui: &mut Ui, language: &mut String) {
    ui.horizontal(|ui| {
        let is_auto = language.trim().is_empty() || language.trim().eq_ignore_ascii_case("auto");
        if ui.selectable_label(is_auto, "Auto").clicked() {
            language.clear();
        }
        for code in ["de", "en"] {
            if ui
                .selectable_label(language.eq_ignore_ascii_case(code), code)
                .clicked()
            {
                *language = code.to_string();
            }
        }
        ui.add(
            egui::TextEdit::singleline(language)
                .hint_text("auto")
                .desired_width(72.0),
        );
    });
}

pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn truncate_to_width(text: &str, width: f32, size: f32) -> String {
    // Rough advance width for Inter at `size`; good enough to stop overflow.
    let max_chars = (width / (size * 0.52)).floor().max(4.0) as usize;
    truncate(text, max_chars)
}

// ---------------------------------------------------------------- icons

fn paint_icon(painter: &egui::Painter, center: Pos2, icon: Icon, color: Color32) {
    match icon {
        Icon::Library => {
            for index in 0..3 {
                let x = center.x - 7.0 + index as f32 * 5.0;
                let rect =
                    egui::Rect::from_min_size(Pos2::new(x, center.y - 7.0), Vec2::new(4.0, 14.0));
                painter.rect_filled(rect, CornerRadius::same(1), color);
            }
            let shelf = egui::Rect::from_min_size(
                Pos2::new(center.x - 10.0, center.y + 8.0),
                Vec2::new(20.0, 1.8),
            );
            painter.rect_filled(shelf, CornerRadius::same(1), color);
        }
        Icon::Jobs => {
            let body = egui::Rect::from_center_size(center, Vec2::new(17.0, 12.0));
            painter.rect_stroke(
                body,
                CornerRadius::same(2),
                Stroke::new(1.7_f32, color),
                StrokeKind::Inside,
            );
            let handle =
                egui::Rect::from_center_size(center + Vec2::new(0.0, -8.0), Vec2::new(8.0, 4.0));
            painter.rect_stroke(
                handle,
                CornerRadius::same(1),
                Stroke::new(1.7_f32, color),
                StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-8.5, -1.0),
                    center + Vec2::new(8.5, -1.0),
                ],
                Stroke::new(1.4_f32, color),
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

pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    #[test]
    fn shared_buttons_report_actual_enabled_state_to_accessibility() {
        let controls: [fn(&mut Ui) -> Response; 5] = [
            |ui| primary_button(ui, "action"),
            |ui| secondary_button(ui, "action"),
            |ui| ghost_button(ui, "action"),
            |ui| icon_button(ui, "+"),
            |ui| danger_button(ui, "action"),
        ];
        for draw in controls {
            let mut harness = Harness::new_ui_state(
                move |ui, enabled| {
                    ui.add_enabled_ui(*enabled, draw);
                },
                true,
            );
            assert!(
                !harness
                    .get_by_role(egui::accesskit::Role::Button)
                    .accesskit_node()
                    .is_disabled()
            );
            *harness.state_mut() = false;
            harness.run();
            assert!(
                harness
                    .get_by_role(egui::accesskit::Role::Button)
                    .accesskit_node()
                    .is_disabled()
            );
        }
    }

    #[test]
    fn unselected_navigation_tabs_and_books_are_enabled() {
        for selected in [false, true] {
            let book = lore_core::Book::new(
                "synthetic",
                "Synthetic book",
                None,
                "math",
                None,
                "en",
                "synthetic",
            );
            let mut harness = Harness::new_ui_state(
                move |ui, clicked| {
                    *clicked |= nav_item(ui, Icon::Search, "navigation", selected).clicked();
                    nav_icon(ui, Icon::Search, "rail", selected);
                    tab(ui, "tab", selected);
                    book_card(ui, &book, selected);
                },
                false,
            );
            for label in ["navigation", "rail", "tab", "Synthetic book"] {
                assert!(!harness.get_by_label(label).accesskit_node().is_disabled());
            }
            harness.get_by_label("navigation").click();
            harness.run();
            assert!(*harness.state());
        }
    }
}
