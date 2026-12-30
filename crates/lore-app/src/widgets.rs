use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Icon {
    Library,
    Jobs,
    Search,
    Catalog,
    Review,
    Health,
    Models,
    Settings,
    Text,
    Figures,
    Summaries,
    Structure,
    BookOpen,
    Folder,
    Copy,
    Sparkle,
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
    paint_button_weighted(
        ui,
        label,
        fg,
        hover_fg,
        fill,
        hover_fill,
        stroke,
        height,
        width,
        theme::medium_family(),
    )
}

#[allow(clippy::too_many_arguments)]
/// Records the starting shape index so Silk Press can transform the entire widget uniformly on GPU.
fn silk_press_start(ui: &Ui) -> egui::layers::ShapeIdx {
    ui.ctx().graphics(|gx| {
        gx.get(ui.layer_id())
            .map_or(egui::layers::ShapeIdx(0), |l| l.next_idx())
    })
}

/// Scales fill, border, icon, and text glyph meshes together around `center` (zero font-atlas churn),
/// matching CSS `transform: scale(0.982)` identically to TeacherPro & Textbook-Scanner.
fn apply_silk_press_transform(
    ui: &Ui,
    start_idx: egui::layers::ShapeIdx,
    center: Pos2,
    scale: f32,
) {
    if (scale - 1.0).abs() < 0.0005 {
        return;
    }
    let c = center.to_vec2();
    let transform = egui::emath::TSTransform::from_translation(c)
        * egui::emath::TSTransform::from_scaling(scale)
        * egui::emath::TSTransform::from_translation(-c);
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        let end_idx = list.next_idx();
        list.transform_range(start_idx, end_idx, transform);
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_button_weighted(
    ui: &mut Ui,
    label: &str,
    fg: Color32,
    hover_fg: Color32,
    fill: Color32,
    hover_fill: Color32,
    stroke: Stroke,
    height: f32,
    width: Option<f32>,
    family: egui::FontFamily,
) -> Response {
    let font = FontId::new(theme::FONT_SMALL, family);
    let probe = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), fg);
    let is_fixed_icon = width.is_some();
    let width = width.unwrap_or(probe.size().x + 24.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let enabled = response.enabled();
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    // Silk Press: smooth 200ms calm hover, 110ms gentle press scale + dim (no 0ms snap/flash).
    let hov_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        hovered,
        0.20,
    ));
    let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        pressed,
        0.11,
    ));
    let press_scale = 1.0 - 0.020 * prs_t;
    let mut bg = theme::lerp_color(fill, hover_fill, hov_t);
    let mut text_color = theme::lerp_color(fg, hover_fg, hov_t);
    let mut stroke = stroke;
    if !enabled {
        bg = if bg == Color32::TRANSPARENT {
            bg
        } else {
            bg.gamma_multiply(0.50)
        };
        text_color = text_color.gamma_multiply(0.50);
        stroke.color = stroke.color.gamma_multiply(0.45);
    }
    let start_idx = silk_press_start(ui);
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

    let has_vector_glyph = matches!(label, "✕" | "×" | "«" | "»" | "+" | "−" | "‹" | "›" | "•••");
    if has_vector_glyph && is_fixed_icon {
        paint_control_glyph(ui.painter(), rect.center(), label, text_color);
    } else {
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font, text_color);
        ui.painter()
            .galley(rect.center() - galley.size() * 0.5, galley, text_color);
    }
    apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);

    if response.has_focus() {
        let focus_color = if fg == theme::RED {
            theme::RED
        } else {
            theme::ACCENT
        };
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(theme::RADIUS_SM + 2),
            Stroke::new(2.0_f32, focus_color),
            StrokeKind::Inside,
        );
    }

    let accessible_label = if matches!(label, "✕" | "×") {
        let lang = ui
            .ctx()
            .data(|d| d.get_temp::<crate::i18n::UiLanguage>(egui::Id::new("lore-ui-lang")))
            .unwrap_or(crate::i18n::UiLanguage::En);
        crate::i18n::t(lang, "Schließen", "Close")
    } else {
        label
    };

    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            response.enabled(),
            accessible_label,
        )
    });
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn paint_control_glyph(painter: &egui::Painter, center: Pos2, glyph: &str, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    match glyph {
        "✕" | "×" => {
            let r = 4.5_f32;
            painter.line_segment(
                [
                    Pos2::new(center.x - r, center.y - r),
                    Pos2::new(center.x + r, center.y + r),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + r, center.y - r),
                    Pos2::new(center.x - r, center.y + r),
                ],
                stroke,
            );
        }
        "+" => {
            let r = 5.0_f32;
            painter.line_segment(
                [
                    Pos2::new(center.x - r, center.y),
                    Pos2::new(center.x + r, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x, center.y - r),
                    Pos2::new(center.x, center.y + r),
                ],
                stroke,
            );
        }
        "−" => {
            let r = 5.0_f32;
            painter.line_segment(
                [
                    Pos2::new(center.x - r, center.y),
                    Pos2::new(center.x + r, center.y),
                ],
                stroke,
            );
        }
        "«" | "»" => {
            let dir = if glyph == "«" { -1.0_f32 } else { 1.0_f32 };
            for offset in [-2.6_f32, 2.6_f32] {
                let x = center.x + offset;
                let tip = x + dir * 3.0;
                let base = x - dir * 2.0;
                painter.line_segment(
                    [Pos2::new(base, center.y - 4.0), Pos2::new(tip, center.y)],
                    stroke,
                );
                painter.line_segment(
                    [Pos2::new(tip, center.y), Pos2::new(base, center.y + 4.0)],
                    stroke,
                );
            }
        }
        "‹" | "›" => {
            let dir = if glyph == "‹" { -1.0_f32 } else { 1.0_f32 };
            let tip = center.x + dir * 2.5;
            let base = center.x - dir * 2.0;
            painter.line_segment(
                [Pos2::new(base, center.y - 4.5), Pos2::new(tip, center.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(tip, center.y), Pos2::new(base, center.y + 4.5)],
                stroke,
            );
        }
        "•••" => {
            for dx in [-5.5_f32, 0.0, 5.5] {
                painter.circle_filled(Pos2::new(center.x + dx, center.y), 1.75, color);
            }
        }
        _ => {}
    }
}

/// Pixel-matched overflow menu (`•••`) sharing the exact height and hover motion
/// of `secondary_button`, opening an `egui::Popup` menu on click.
pub fn overflow_menu(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    tooltip: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    let response = paint_button(
        ui,
        "•••",
        theme::TEXT_MUTED,
        theme::TEXT,
        theme::BUTTON_BG,
        theme::BUTTON_BG_HOVER,
        Stroke::NONE,
        32.0,
        Some(32.0),
    )
    .on_hover_text(tooltip);

    let popup_id = ui.make_persistent_id(id);
    egui::Popup::menu(&response).id(popup_id).show(|ui| {
        ui.set_min_width(196.0);
        add_contents(ui);
    });
}

/// The one primary action on a screen (top bar CTA, modal confirm, empty-state onboarding).
pub fn primary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button_weighted(
        ui,
        &label.into(),
        theme::ON_ACCENT,
        theme::ON_ACCENT,
        theme::ACCENT,
        theme::ACCENT_HOVER,
        Stroke::NONE,
        32.0,
        None,
        theme::semibold_family(),
    )
}

/// High-emphasis screen-level action that stays visually subordinate to the single
/// solid sky-blue primary CTA (`+ Material`) in the top bar.
pub fn accent_soft_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::ACCENT_HOVER,
        theme::TEXT,
        theme::ACCENT_FAINT,
        theme::ACCENT_SOFT,
        Stroke::new(1.0_f32, theme::tint(theme::ACCENT, 0x88)),
        32.0,
        None,
    )
}

/// 28 px tall primary button aligned with `pillar_tab` and `icon_tab` in the top bar.
pub fn topbar_primary_button(ui: &mut Ui, label: &str) -> Response {
    let font_id = FontId::new(theme::FONT_SMALL, theme::semibold_family());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, theme::ON_ACCENT);
    let min_w = if label.len() <= 2 {
        28.0
    } else {
        galley.size().x + 20.0
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(min_w, 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let response = response.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        // Silk Press: zero 0ms dark-teal/white-ink strobe flash!
        let hov_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered(),
            0.20,
        ));
        let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
            response.id.with("prs"),
            response.is_pointer_button_down_on(),
            0.11,
        ));
        let press_scale = 1.0 - 0.020 * prs_t;
        let bg = theme::lerp_color(theme::ACCENT, theme::ACCENT_HOVER, hov_t);
        let fg = theme::ON_ACCENT;
        let start_idx = silk_press_start(ui);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        let text_pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter()
            .galley_with_override_text_color(text_pos, galley, fg);
        apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(theme::RADIUS_SM + 2),
                Stroke::new(2.0_f32, theme::ACCENT),
                StrokeKind::Inside,
            );
        }
    }

    response
}

/// A normal action beside a primary one. Elevated dark-slate with a crisp hairline.
pub fn secondary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::TEXT,
        theme::TEXT,
        theme::PANEL_ELEVATED,
        theme::BUTTON_BG_HOVER,
        Stroke::new(1.0_f32, theme::BORDER_SOFT),
        32.0,
        None,
    )
}

/// Fixed-width numeric input for page numbers and similar bounds.
///
/// `egui::DragValue` measures its button from the text it currently shows, so
/// crossing from 9 to 10 digits widens the field and pushes every following
/// control to the right. Reserving room for the largest value in `range`
/// (at least two digits) keeps the field — and the rest of the row — still.
pub fn numeric_field(
    ui: &mut Ui,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
) -> Response {
    let digits = range.end().to_string().len().max(2);
    let text_width = ui
        .painter()
        .layout_no_wrap(
            "0".repeat(digits),
            FontId::proportional(theme::FONT_BODY),
            theme::TEXT,
        )
        .size()
        .x;
    // A few spare pixels keep the widest value inside the reserved min width so
    // every value in range renders at exactly the same outer size.
    let width = (text_width + 2.0 * ui.spacing().button_padding.x + 4.0).ceil();
    ui.scope(|ui| {
        ui.spacing_mut().interact_size = Vec2::new(width, 32.0);
        ui.add(egui::DragValue::new(value).range(range).speed(1.0))
    })
    .inner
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
        32.0,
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

/// Vector-rendered close button used consistently across all modals and previews.
pub fn close_button(ui: &mut Ui) -> Response {
    let lang = ui
        .ctx()
        .data(|d| d.get_temp::<crate::i18n::UiLanguage>(egui::Id::new("lore-ui-lang")))
        .unwrap_or(crate::i18n::UiLanguage::En);
    icon_button(ui, "×").on_hover_text(crate::i18n::t(lang, "Schließen (Esc)", "Close (Esc)"))
}

/// Destructive actions only, and only behind a confirmation.
pub fn danger_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    paint_button(
        ui,
        &label.into(),
        theme::RED,
        theme::RED,
        theme::tint(theme::RED, 0x1f),
        theme::tint(theme::RED, 0x38),
        Stroke::new(1.0_f32, theme::tint(theme::RED, 0x66)),
        32.0,
        None,
    )
}

/// Painted segmented pillar button with animated hover, focus ring, and accesskit state.
#[allow(dead_code)]
pub fn pillar_tab(ui: &mut Ui, label: &str, active: bool, slot_width: f32) -> Response {
    pillar_tab_inner(ui, None, label, active, slot_width)
}

/// Painted segmented pillar button with a crisp inline vector icon.
pub fn pillar_tab_icon(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    active: bool,
    slot_width: f32,
) -> Response {
    pillar_tab_inner(ui, Some(icon), label, active, slot_width)
}

fn pillar_tab_inner(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    active: bool,
    slot_width: f32,
) -> Response {
    // Keep weight constant (Medium 500) so switching tabs never shifts width.
    let font_id = FontId::new(theme::FONT_SMALL, theme::medium_family());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, Color32::WHITE);
    let icon_gap = if icon.is_some() { 19.0 } else { 0.0 };
    let content_w = galley.size().x + icon_gap;
    let size = Vec2::new((content_w + 24.0).max(slot_width), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, label));
    let response = response.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered() && !active,
            0.20,
        ));
        let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
            response.id.with("prs"),
            response.is_pointer_button_down_on(),
            0.11,
        ));
        let press_scale = 1.0 - 0.020 * prs_t;
        let bg = if active {
            theme::BUTTON_BG
        } else {
            Color32::TRANSPARENT
        };
        let fg = if active {
            theme::ACCENT
        } else {
            theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, hover_t)
        };
        let icon_color = if active {
            theme::ACCENT
        } else {
            theme::lerp_color(theme::TEXT_SOFT, theme::TEXT_MUTED, hover_t)
        };

        let start_idx = silk_press_start(ui);
        if active {
            ui.painter().rect_filled(
                rect.translate(Vec2::new(0.0, 1.0)),
                CornerRadius::same(5),
                Color32::from_black_alpha(105),
            );
        }
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
        }
        let start_x = rect.center().x - content_w * 0.5;
        if let Some(icon) = icon {
            paint_icon_sized(
                ui.painter(),
                Pos2::new(start_x + 6.5, rect.center().y),
                icon,
                icon_color,
                0.72,
            );
        }
        let text_pos = egui::pos2(start_x + icon_gap, rect.center().y - galley.size().y * 0.5);
        ui.painter()
            .galley_with_override_text_color(text_pos, galley, fg);
        apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS_SM),
                Stroke::new(1.0_f32, theme::ACCENT),
                StrokeKind::Inside,
            );
        }
    }

    response
}

/// Top-bar jobs status pill with a subtle live indicator ring/dot.
pub fn jobs_chip(ui: &mut Ui, active: bool, running: bool, failed: bool, label: &str) -> Response {
    let font = FontId::new(theme::FONT_CAPTION, theme::medium_family());
    let fg = if failed {
        theme::RED
    } else if active {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let dot_space = if running || failed { 16.0 } else { 0.0 };
    let size = Vec2::new(galley.size().x + dot_space + 20.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("hov"),
        response.hovered(),
        0.20,
    ));
    let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("prs"),
        response.is_pointer_button_down_on(),
        0.11,
    ));
    let press_scale = 1.0 - 0.020 * prs_t;
    let base_bg = if failed {
        theme::tint(theme::RED, 0x20)
    } else if active {
        theme::ACCENT_FAINT
    } else {
        theme::PANEL_ELEVATED
    };
    let hover_bg = if failed {
        theme::tint(theme::RED, 0x36)
    } else if active {
        theme::ACCENT_SOFT
    } else {
        theme::BUTTON_BG_HOVER
    };
    let bg = theme::lerp_color(base_bg, hover_bg, hover_t);
    let border = if failed {
        theme::tint(theme::RED, 0x80)
    } else if active {
        theme::ACCENT
    } else {
        theme::lerp_color(theme::BORDER, theme::BORDER_SOFT, hover_t)
    };
    let start_idx = silk_press_start(ui);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let start_x = rect.center().x - (galley.size().x + dot_space) * 0.5;
    if running {
        let center = Pos2::new(start_x + 5.5, rect.center().y);
        ui.painter()
            .circle_stroke(center, 5.0, Stroke::new(1.5_f32, theme::BORDER_SOFT));
        let t = (ui.input(|i| i.time) * 3.2) as f32;
        let pts: Vec<Pos2> = (0..=10)
            .map(|k| {
                let a = t + (k as f32 / 10.0) * std::f32::consts::PI * 1.1;
                Pos2::new(center.x + a.cos() * 5.0, center.y + a.sin() * 5.0)
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(pts, Stroke::new(1.7_f32, theme::ACCENT)));
    } else if failed {
        ui.painter()
            .circle_filled(Pos2::new(start_x + 5.0, rect.center().y), 3.2, theme::RED);
    }

    let text_color = theme::lerp_color(fg, theme::TEXT, hover_t * 0.8);
    ui.painter().galley(
        Pos2::new(start_x + dot_space, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, label));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Crisp custom checkbox matching the cool-slate sky-blue palette.
pub fn custom_checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let font = FontId::new(theme::FONT_SMALL, theme::medium_family());
    let enabled = ui.is_enabled();
    let fg = if enabled {
        if *checked {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        }
    } else {
        theme::TEXT_SOFT.gamma_multiply(0.6)
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let box_sz = 15.0_f32;
    let gap = 7.0_f32;
    let size = Vec2::new(box_sz + gap + galley.size().x, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() && enabled {
        *checked = !*checked;
        response.mark_changed();
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let check_rect = egui::Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - box_sz * 0.5),
        Vec2::splat(box_sz),
    );
    let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("hov"),
        enabled && response.hovered(),
        0.20,
    ));
    if *checked {
        let fill = if enabled {
            theme::lerp_color(theme::ACCENT, theme::ACCENT_HOVER, hover_t)
        } else {
            theme::ACCENT.gamma_multiply(0.45)
        };
        ui.painter()
            .rect_filled(check_rect, CornerRadius::same(4), fill);
        let c = check_rect.center();
        ui.painter().add(egui::Shape::line(
            vec![
                Pos2::new(c.x - 3.6, c.y + 0.1),
                Pos2::new(c.x - 1.0, c.y + 2.7),
                Pos2::new(c.x + 3.8, c.y - 2.6),
            ],
            Stroke::new(1.8_f32, theme::ON_ACCENT),
        ));
    } else {
        let border = if enabled {
            theme::lerp_color(theme::BORDER_SOFT, theme::TEXT_MUTED, hover_t)
        } else {
            theme::BORDER.gamma_multiply(0.6)
        };
        ui.painter()
            .rect_filled(check_rect, CornerRadius::same(4), theme::PANEL);
        ui.painter().rect_stroke(
            check_rect,
            CornerRadius::same(4),
            Stroke::new(1.2_f32, border),
            StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        Pos2::new(
            rect.left() + box_sz + gap,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, *checked, label));
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Compact 28×28 painted icon button with active state (reuses private 4-arg `paint_icon` + `Icon`).
pub fn icon_tab(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, label));
    let response = response.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered() && !active,
            0.20,
        ));
        let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
            response.id.with("prs"),
            response.is_pointer_button_down_on(),
            0.11,
        ));
        let press_scale = 1.0 - 0.020 * prs_t;
        let bg = if active {
            theme::ACCENT_SOFT
        } else {
            theme::lerp_color(Color32::TRANSPARENT, theme::BUTTON_BG_HOVER, hover_t)
        };
        let fg = if active {
            theme::ACCENT
        } else {
            theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, hover_t)
        };

        let start_idx = silk_press_start(ui);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        paint_icon(ui.painter(), rect.center(), icon, fg);
        apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS_SM),
                Stroke::new(1.0_f32, theme::ACCENT),
                StrokeKind::Inside,
            );
        }
    }

    response
}

/// Toggleable filter/option chip with animated selection and focus ring.
pub fn chip(ui: &mut Ui, selected: bool, label: impl Into<String>) -> Response {
    let label = label.into();
    let font = FontId::new(theme::FONT_CAPTION, theme::medium_family());
    let probe = ui
        .painter()
        .layout_no_wrap(label.clone(), font.clone(), theme::TEXT);
    let size = Vec2::new(probe.size().x + 20.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let enabled = response.enabled();
    let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered() && !selected,
        0.20,
    ));
    let select_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("select"),
        selected,
        0.20,
    ));
    let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        0.11,
    ));
    let press_scale = 1.0 - 0.020 * prs_t;

    let hover_bg = theme::lerp_color(theme::PANEL, theme::PANEL_ELEVATED, hover_t);
    let bg = theme::lerp_color(hover_bg, theme::ACCENT_FAINT, select_t);
    let hover_border = theme::lerp_color(theme::BORDER, theme::BORDER_SOFT, hover_t);
    let border = theme::lerp_color(hover_border, theme::ACCENT, select_t);
    let text_color = theme::lerp_color(
        theme::TEXT_MUTED,
        if selected {
            theme::ACCENT_HOVER
        } else {
            theme::TEXT
        },
        select_t.max(hover_t * 0.8),
    );

    let start_idx = silk_press_start(ui);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let galley = ui.painter().layout_no_wrap(label.clone(), font, text_color);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, text_color);
    apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, theme::ACCENT),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            label.as_str(),
        )
    });
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

// --------------------------------------------------------------- structure

/// Shared outer panel frame for every screen: background, 24 px side gutters
/// and a 16 px top inset. Keeping this in one place guarantees the first row of
/// content sits at the same height on every screen.
pub fn screen_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::BG)
        .inner_margin(egui::Margin::symmetric(
            theme::SPACE_XL as i8,
            theme::SPACE_LG as i8,
        ))
}

/// A small uppercase label that opens a group of controls.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(theme::SPACE_XS);
    ui.label(
        RichText::new(text.to_uppercase())
            .font(FontId::new(12.0, theme::semibold_family()))
            .color(theme::TEXT_MUTED)
            .extra_letter_spacing(theme::TRACKING),
    );
    ui.add_space(theme::SPACE_XS);
}

/// Centres a bounded column so text never runs the width of the window.
pub fn content(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    content_bounded(ui, theme::CONTENT_MAX, add);
}

/// Centres a wider workspace column for grids and side-by-side split views.
pub fn content_wide(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    content_bounded(ui, theme::CONTENT_WIDE, add);
}

fn content_bounded(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui)) {
    let width = ui.available_width().min(max_width);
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

/// Screen title, optional subtitle on its own line, actions on the right of the
/// title row. The subtitle gets the full width below the actions, so a long
/// description can never slide under the buttons.
pub fn page_header(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    actions: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.label(theme::semibold_text(title, theme::FONT_DISPLAY).color(theme::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            actions(ui)
        });
    });
    if let Some(subtitle) = subtitle {
        ui.add_space(2.0);
        ui.label(
            RichText::new(subtitle)
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
    }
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

/// Framed image/preview container so light scan crops sit cleanly on dark panels.
pub fn media_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::BG)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(theme::RADIUS_MD)
        .inner_margin(egui::Margin::same(theme::SPACE_MD as i8))
        .show(ui, |ui| {
            ui.vertical_centered(add);
        });
}

/// Unified modal shell used across every dialog and preview window: dimmed
/// scrim backdrop, matching border/padding, uniform header with vector close button.
pub fn dialog(
    ctx: &egui::Context,
    id: impl std::hash::Hash,
    title: &str,
    width: f32,
    close_on_scrim: bool,
    open: &mut bool,
    add_body: impl FnOnce(&mut Ui),
) {
    let dialog_id = egui::Id::new(id);
    let screen = ctx.content_rect();
    egui::Area::new(dialog_id.with("scrim"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, 0, theme::SCRIM);
            if close_on_scrim && response.clicked() {
                *open = false;
            }
        });

    let clamped_width = width.min((screen.width() - 32.0).max(320.0));
    let mut header_close = false;
    egui::Window::new(title)
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(theme::PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SOFT))
                .corner_radius(theme::RADIUS_LG)
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(clamped_width);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .size(theme::FONT_H2)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        header_close = true;
                    }
                });
            });
            ui.add_space(theme::SPACE_SM);
            let (rule, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(rule, 0, theme::BORDER);
            ui.add_space(theme::SPACE_MD);

            add_body(ui);
        });

    if header_close {
        *open = false;
    }
}

/// Consistent right-aligned modal footer with a hairline separator above.
/// Callers supply actions in right-to-left order (primary/destructive first,
/// `Cancel` second).
pub fn modal_actions(ui: &mut Ui, add_right_to_left: impl FnOnce(&mut Ui)) {
    ui.add_space(theme::SPACE_SM);
    let (rule, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rule, 0, theme::BORDER);
    ui.add_space(theme::SPACE_SM);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 32.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
            add_right_to_left(ui);
        },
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
    let font = FontId::new(theme::FONT_MICRO, theme::medium_family());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 14.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, theme::tint(fg, 0x38)),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

/// Status pill with a crisp leading dot and 1px tinted border (Option A).
pub fn status_pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::new(theme::FONT_MICRO, theme::medium_family());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 28.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(99), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(99),
        Stroke::new(1.0_f32, theme::tint(fg, 0x4d)),
        StrokeKind::Inside,
    );
    ui.painter()
        .circle_filled(Pos2::new(rect.left() + 10.0, rect.center().y), 3.0, fg);
    ui.painter().galley(
        Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::new(theme::FONT_MICRO, theme::medium_family());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 14.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, theme::tint(fg, 0x2c)),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

#[allow(dead_code)]
pub fn empty_state(ui: &mut Ui, title: &str, body: &str) {
    empty_state_inner(ui, None, title, body);
}

/// Empty state card with a quiet circular icon badge above the title.
pub fn empty_state_icon(ui: &mut Ui, icon: Icon, title: &str, body: &str) {
    empty_state_inner(ui, Some(icon), title, body);
}

fn empty_state_inner(ui: &mut Ui, icon: Option<Icon>, title: &str, body: &str) {
    ui.add_space(theme::SPACE_XL);
    ui.vertical_centered(|ui| {
        let card_w = ui.available_width().min(440.0);
        ui.allocate_ui(Vec2::new(card_w, 0.0), |ui| {
            egui::Frame::NONE
                .fill(theme::PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                .inner_margin(egui::Margin::symmetric(24, 22))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        if let Some(icon) = icon {
                            let (badge_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                            let center = badge_rect.center();
                            ui.painter()
                                .circle_filled(center, 18.0, theme::PANEL_ELEVATED);
                            ui.painter().circle_stroke(
                                center,
                                18.0,
                                Stroke::new(1.0_f32, theme::BORDER),
                            );
                            paint_icon(ui.painter(), center, icon, theme::TEXT_MUTED);
                            ui.add_space(theme::SPACE_SM);
                        }
                        ui.label(theme::semibold_text(title, theme::FONT_BODY).color(theme::TEXT));
                        ui.add_space(theme::SPACE_XS);
                        ui.label(
                            RichText::new(body)
                                .size(theme::FONT_SMALL)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });
        });
    });
}

/// Status-toned chip with animated hover and focus ring (e.g. failed jobs).
#[allow(dead_code)]
pub fn tinted_chip(
    ui: &mut Ui,
    label: impl Into<String>,
    fg: Color32,
    fill: Color32,
    hover_fill: Color32,
) -> Response {
    let label = label.into();
    let font = FontId::proportional(theme::FONT_CAPTION);
    let probe = ui.painter().layout_no_wrap(label.clone(), font.clone(), fg);
    let size = Vec2::new(probe.size().x + 20.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let enabled = response.enabled();
    let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        0.20,
    ));
    let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        0.11,
    ));
    let press_scale = 1.0 - 0.020 * prs_t;
    let bg = theme::lerp_color(fill, hover_fill, hover_t);
    let fg_dim = fg;
    let start_idx = silk_press_start(ui);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0_f32, fg_dim),
        StrokeKind::Inside,
    );
    let galley = ui.painter().layout_no_wrap(label.clone(), font, fg_dim);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg_dim);
    apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, theme::ACCENT),
            StrokeKind::Inside,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label.as_str())
    });
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Underline tabs. One row, no counts in bubbles, selected state is a rule.
pub fn tab(ui: &mut Ui, label: &str, selected: bool) -> Response {
    tab_inner(ui, None, label, selected)
}

/// Underline tab with a crisp inline vector icon.
pub fn tab_icon(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    tab_inner(ui, Some(icon), label, selected)
}

fn tab_inner(ui: &mut Ui, icon: Option<Icon>, label: &str, selected: bool) -> Response {
    // Keep weight constant (Medium 500) so switching tabs never shifts the bar width.
    let font = FontId::new(theme::FONT_SMALL, theme::medium_family());
    let probe = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), theme::TEXT);
    let icon_gap = if icon.is_some() { 19.0 } else { 0.0 };
    let content_w = probe.size().x + icon_gap;
    let size = Vec2::new(content_w + 24.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let hover_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() && !selected,
        0.20,
    ));
    let select_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("select"),
        selected,
        0.20,
    ));
    let prs_t = theme::ease_out_calm(ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.11,
    ));
    let press_scale = 1.0 - 0.020 * prs_t;

    let start_idx = silk_press_start(ui);
    if select_t > 0.01 {
        ui.painter().rect_filled(
            rect.translate(Vec2::new(0.0, 1.0)),
            CornerRadius::same(5),
            Color32::from_black_alpha((105.0 * select_t).round() as u8),
        );
        let pill_bg = theme::lerp_color(Color32::TRANSPARENT, theme::BUTTON_BG, select_t);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pill_bg);
    }

    let text_color = theme::lerp_color(
        theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, hover_t),
        theme::ACCENT,
        select_t,
    );
    let icon_color = theme::lerp_color(
        theme::lerp_color(theme::TEXT_SOFT, theme::TEXT_MUTED, hover_t),
        theme::ACCENT,
        select_t,
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    let start_x = rect.center().x - content_w * 0.5;
    if let Some(icon) = icon {
        paint_icon_sized(
            ui.painter(),
            Pos2::new(start_x + 6.5, rect.center().y),
            icon,
            icon_color,
            0.72,
        );
    }
    ui.painter().galley(
        Pos2::new(start_x + icon_gap, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, theme::ACCENT),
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
#[allow(dead_code)]
pub fn book_card(ui: &mut Ui, book: &lore_core::Book, selected: bool) -> Response {
    book_card_localized(ui, book, selected, lore_core::UiLanguage::En)
}

/// Localized vertical cover card for the Library grid. Returns the click response.
#[allow(dead_code)]
pub fn book_card_localized(
    ui: &mut Ui,
    book: &lore_core::Book,
    selected: bool,
    lang: lore_core::UiLanguage,
) -> Response {
    book_card_with_progress(ui, book, selected, lang, None)
}

/// Quick actions exposed from a Library card's footer overflow (`•••`) menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookCardAction {
    None,
    Open,
    OpenFolder,
    Reextract,
    Export,
    Delete,
}

/// Cover card for the 3-column Library grid with optional active-job progress bar.
pub fn book_card_with_progress(
    ui: &mut Ui,
    book: &lore_core::Book,
    selected: bool,
    lang: lore_core::UiLanguage,
    active_progress: Option<f32>,
) -> Response {
    let (response, _, _) =
        book_card_inner(ui, book, selected, lang, active_progress, false);
    response
}

/// Cover card for the 3-column Library grid with status pill top-right and a
/// quiet ghost overflow (`•••`) menu anchored in the bottom-right footer slot.
/// Returns `(card_clicked, action)` so clicking the menu never opens the book.
pub fn book_card_with_menu(
    ui: &mut Ui,
    book: &lore_core::Book,
    selected: bool,
    lang: lore_core::UiLanguage,
    active_progress: Option<f32>,
) -> (bool, BookCardAction) {
    let (response, action, blocked_click) =
        book_card_inner(ui, book, selected, lang, active_progress, true);
    let card_clicked = response.clicked() && !blocked_click;
    (card_clicked, action)
}

fn book_card_inner(
    ui: &mut Ui,
    book: &lore_core::Book,
    selected: bool,
    lang: lore_core::UiLanguage,
    active_progress: Option<f32>,
    show_menu: bool,
) -> (Response, BookCardAction, bool) {
    let width = ui.available_width();
    let card_h = 160.0_f32;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, card_h), Sense::click());
    if !ui.is_rect_visible(rect) {
        return (response, BookCardAction::None, false);
    }

    // Crisp color/border feedback on big cards (no squishy mesh scaling on text/borders).
    // Reset stale animation state immediately on click so backing out of a book
    // never replays a frozen hover/press animation.
    let (hover_t, prs_t) = if response.clicked() {
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), false, 0.0);
        ui.ctx()
            .animate_bool_with_time(response.id.with("press"), false, 0.0);
        (0.0, 0.0)
    } else {
        (
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12),
            ui.ctx().animate_bool_with_time(
                response.id.with("press"),
                response.is_pointer_button_down_on(),
                0.06,
            ),
        )
    };
    let select_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("select"), selected, 0.14);

    let hover_bg = theme::lerp_color(theme::PANEL, theme::PANEL_ELEVATED, hover_t);
    let pressed_bg = theme::lerp_color(hover_bg, theme::BUTTON_BG, prs_t);
    let bg = theme::lerp_color(pressed_bg, theme::ACCENT_FAINT, select_t);
    let hover_border = theme::lerp_color(theme::BORDER, theme::BORDER_HOVER, hover_t);
    // Keep press feedback neutral (#474747) — no blue outline flash on click.
    let pressed_border = theme::lerp_color(hover_border, theme::BORDER_HOVER, prs_t);
    let border = theme::lerp_color(pressed_border, theme::ACCENT, select_t);
    // Subtle, snappy Silk Press (0.7% max, no double-easing; resets cleanly on click).
    let press_scale = 1.0 - 0.007 * prs_t;

    let card_start_idx = silk_press_start(ui);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_MD),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let pad_x = 16.0;
    let left = rect.left() + pad_x;
    let top = rect.top() + 14.0;

    // Top row: format badge on the left, tinted dot status pill on the right.
    let format_label = format_badge_label(&book.source_file);
    let badge_galley = ui.painter().layout_no_wrap(
        format_label,
        FontId::new(theme::FONT_MICRO, theme::medium_family()),
        theme::TEXT_MUTED,
    );
    let badge_rect = egui::Rect::from_min_size(
        Pos2::new(left, top),
        Vec2::new(badge_galley.size().x + 14.0, 21.0),
    );
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(5), theme::PANEL_ELEVATED);
    ui.painter().rect_stroke(
        badge_rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, theme::BORDER),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(
            badge_rect.left() + 7.0,
            badge_rect.center().y - badge_galley.size().y * 0.5,
        ),
        badge_galley,
        theme::TEXT_MUTED,
    );

    let (status_fg, status_bg, status_text) = if let Some(progress) = active_progress {
        let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let lbl = match lang {
            crate::i18n::UiLanguage::De => format!("Extraktion ({pct}%)"),
            crate::i18n::UiLanguage::En => format!("Extracting ({pct}%)"),
        };
        (theme::ACCENT, theme::ACCENT_SOFT, lbl)
    } else {
        let (fg, bg) = status_colors(book.status);
        (
            fg,
            bg,
            crate::i18n::status_label(lang, book.status).to_string(),
        )
    };
    let status_galley = ui.painter().layout_no_wrap(
        status_text,
        FontId::new(theme::FONT_MICRO, theme::medium_family()),
        status_fg,
    );
    let pill_w = status_galley.size().x + 26.0;
    let pill_rect = egui::Rect::from_min_size(
        Pos2::new(rect.right() - pad_x - pill_w, top),
        Vec2::new(pill_w, 21.0),
    );
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(99), status_bg);
    ui.painter().circle_filled(
        Pos2::new(pill_rect.left() + 9.5, pill_rect.center().y),
        3.0,
        status_fg,
    );
    ui.painter().galley(
        Pos2::new(
            pill_rect.left() + 17.5,
            pill_rect.center().y - status_galley.size().y * 0.5,
        ),
        status_galley,
        status_fg,
    );

    // Body: SemiBold 1-2 line title + quiet full-word stats directly underneath.
    let body_width = (rect.width() - pad_x * 2.0).max(60.0);
    let title_font = FontId::new(theme::FONT_H2, theme::semibold_family());
    let line_h = ui
        .painter()
        .layout(
            "Ag".to_string(),
            title_font.clone(),
            theme::TEXT,
            f32::INFINITY,
        )
        .size()
        .y;
    let max_title_h = line_h * 2.0 + 1.0;
    let mut title_galley = ui.painter().layout(
        book.title.clone(),
        title_font.clone(),
        theme::TEXT,
        body_width,
    );
    if title_galley.size().y > max_title_h {
        let chars: Vec<char> = book.title.chars().collect();
        let mut cut = chars.len();
        while cut > 0 {
            cut -= 1;
            let candidate = format!("{}…", chars[..cut].iter().collect::<String>());
            let galley =
                ui.painter()
                    .layout(candidate, title_font.clone(), theme::TEXT, body_width);
            if galley.size().y <= max_title_h {
                title_galley = galley;
                break;
            }
        }
    }
    let title_top = rect.top() + 48.0;
    let title_h = title_galley.size().y;
    ui.painter()
        .galley(Pos2::new(left, title_top), title_galley, theme::TEXT);

    let stats = match lang {
        crate::i18n::UiLanguage::De => {
            if book.figure_count > 0 {
                format!(
                    "{} Seiten · {} Passagen · {} Abb.",
                    book.page_count, book.chunk_count, book.figure_count
                )
            } else {
                format!("{} Seiten · {} Passagen", book.page_count, book.chunk_count)
            }
        }
        crate::i18n::UiLanguage::En => {
            if book.figure_count > 0 {
                format!(
                    "{} pages · {} passages · {} fig.",
                    book.page_count, book.chunk_count, book.figure_count
                )
            } else {
                format!("{} pages · {} passages", book.page_count, book.chunk_count)
            }
        }
    };
    let stats_galley = ui.painter().layout_no_wrap(
        truncate_to_width(&stats, body_width, theme::FONT_CAPTION),
        FontId::proportional(theme::FONT_CAPTION),
        theme::TEXT_MUTED,
    );
    let stats_y = title_top + title_h + 6.0;
    ui.painter()
        .galley(Pos2::new(left, stats_y), stats_galley, theme::TEXT_MUTED);

    // Footer: subject/grade/language micro-pills anchored cleanly near the bottom.
    let mut tags: Vec<String> = Vec::new();
    let subject = book.subject.trim();
    if !subject.is_empty() {
        tags.push(subject.to_string());
    }
    let grades = book.effective_grades();
    if !grades.is_empty() {
        tags.push(crate::i18n::grades_display(lang, &grades));
    }
    let language = book.language.trim();
    if !language.is_empty() {
        tags.push(language.to_uppercase());
    }

    let tag_font = FontId::new(theme::FONT_MICRO, theme::medium_family());
    let mut tag_x = left;
    let footer_bottom = if active_progress.is_some() {
        rect.bottom() - 22.0
    } else {
        rect.bottom() - 12.0
    };
    let tag_y = footer_bottom - 20.0;
    let divider_y = tag_y - 9.0;
    ui.painter().hline(
        (rect.left() + 1.0)..=(rect.right() - 1.0),
        divider_y,
        Stroke::new(1.0_f32, theme::BORDER),
    );
    let tag_limit = if show_menu {
        rect.right() - pad_x - 34.0
    } else {
        rect.right() - pad_x
    };
    for tag in tags {
        let tag = truncate(&tag, 18);
        let galley = ui
            .painter()
            .layout_no_wrap(tag, tag_font.clone(), theme::TEXT_MUTED);
        let pill_w = galley.size().x + 14.0;
        if tag_x + pill_w > tag_limit {
            break;
        }
        let pill_rect = egui::Rect::from_min_size(Pos2::new(tag_x, tag_y), Vec2::new(pill_w, 20.0));
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(5), theme::PANEL_ELEVATED);
        ui.painter().rect_stroke(
            pill_rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, theme::BORDER),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            Pos2::new(
                pill_rect.left() + 7.0,
                pill_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            theme::TEXT_MUTED,
        );
        tag_x = pill_rect.right() + 6.0;
    }

    if let Some(progress) = active_progress {
        let track = egui::Rect::from_min_size(
            Pos2::new(left, rect.bottom() - 12.0),
            Vec2::new(body_width, 4.0),
        );
        ui.painter()
            .rect_filled(track, CornerRadius::same(2), theme::PANEL_ELEVATED);
        let clamped = progress.clamp(0.0, 1.0);
        if clamped > 0.002 {
            let filled =
                egui::Rect::from_min_size(track.min, Vec2::new(track.width() * clamped, 4.0));
            ui.painter()
                .rect_filled(filled, CornerRadius::same(2), theme::ACCENT);
        }
    }

    apply_silk_press_transform(ui, card_start_idx, rect.center(), press_scale);

    let mut action = BookCardAction::None;
    let mut blocked_click = false;
    if show_menu {
        let dots_size = Vec2::new(26.0, 26.0);
        let dots_rect = egui::Rect::from_min_size(
            Pos2::new(
                rect.right() - pad_x + 4.0 - dots_size.x,
                tag_y + 10.0 - dots_size.y * 0.5,
            ),
            dots_size,
        );
        let dots_id = ui.make_persistent_id(("book-card-dots", book.id));
        let popup_id = ui.make_persistent_id(("book-card-menu", book.id));
        let popup_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let dots_resp = ui
            .interact(dots_rect, dots_id, Sense::click())
            .on_hover_text(crate::i18n::t(lang, "Weitere Aktionen", "More actions"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let dots_active = dots_resp.hovered() || popup_open;
        if dots_active {
            ui.painter().rect_filled(
                dots_rect,
                CornerRadius::same(theme::RADIUS_SM),
                theme::BUTTON_BG_HOVER,
            );
            ui.painter().rect_stroke(
                dots_rect,
                CornerRadius::same(theme::RADIUS_SM),
                Stroke::new(1.0_f32, theme::BORDER_HOVER),
                StrokeKind::Inside,
            );
        }
        let dot_color = if dots_active {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        let cy = dots_rect.center().y;
        let cx = dots_rect.center().x;
        for dx in [-5.0_f32, 0.0, 5.0] {
            ui.painter().circle_filled(Pos2::new(cx + dx, cy), 1.4, dot_color);
        }
        egui::Popup::menu(&dots_resp).id(popup_id).show(|ui| {
            ui.set_min_width(184.0);
            if ui
                .button(crate::i18n::t(lang, "Öffnen", "Open"))
                .clicked()
            {
                action = BookCardAction::Open;
                ui.close();
            }
            if ui
                .button(crate::i18n::t(lang, "Ordner öffnen", "Open folder"))
                .clicked()
            {
                action = BookCardAction::OpenFolder;
                ui.close();
            }
            if ui
                .button(crate::i18n::t(lang, "Neu extrahieren", "Re-extract"))
                .clicked()
            {
                action = BookCardAction::Reextract;
                ui.close();
            }
            if ui
                .button(crate::i18n::t(lang, "Für KI exportieren", "Export for AI"))
                .clicked()
            {
                action = BookCardAction::Export;
                ui.close();
            }
            ui.separator();
            if ui
                .button(
                    RichText::new(crate::i18n::t(lang, "Löschen…", "Delete…")).color(theme::RED),
                )
                .clicked()
            {
                action = BookCardAction::Delete;
                ui.close();
            }
        });
        blocked_click =
            dots_resp.hovered() || dots_resp.clicked() || popup_open || action != BookCardAction::None;
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            book.title.as_str(),
        )
    });
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    (response, action, blocked_click)
}

fn format_badge_label(source_file: &str) -> String {
    let ext = std::path::Path::new(source_file)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_uppercase());
    match ext.as_deref() {
        Some("PDF") => "PDF".to_string(),
        Some("DOCX") => "DOCX".to_string(),
        Some("PPTX") => "PPTX".to_string(),
        _ => "DOC".to_string(),
    }
}
#[allow(dead_code)]
pub fn book_meta_line(book: &lore_core::Book) -> String {
    crate::i18n::book_meta_line(lore_core::UiLanguage::En, book)
}

/// Language field with the common choices as one-click pills. The free-text
/// field stays available for other languages and for OCR-style hints.
#[allow(dead_code)]
pub fn language_input(ui: &mut Ui, language: &mut String) {
    language_input_localized(ui, language, lore_core::UiLanguage::En);
}

/// Comfortable Precision Dark single-line text input with recessed slate well,
/// muted placeholder text (avoiding global `override_text_color`), and crisp
/// sky-blue focus ring painted after layout for zero-flicker transitions.
pub fn input_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let outer_w = if width.is_finite() {
        width.max(60.0)
    } else {
        ui.available_width().max(60.0)
    };
    let mut inner_resp = None;
    let frame = egui::Frame::NONE
        .fill(theme::BG_APP)
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let inner_w = (outer_w - 24.0).max(36.0);
            ui.set_width(inner_w);
            let resp = ui.add(
                egui::TextEdit::singleline(text)
                    .frame(false)
                    .font(FontId::proportional(theme::FONT_SMALL))
                    .text_color(theme::TEXT)
                    .hint_text(
                        RichText::new(hint)
                            .color(theme::TEXT_SOFT)
                            .size(theme::FONT_SMALL),
                    )
                    .desired_width(inner_w),
            );
            inner_resp = Some(resp);
        });
    let resp = inner_resp.expect("input_field always builds a TextEdit");
    let border_stroke = if resp.has_focus() {
        Stroke::new(1.25_f32, theme::ACCENT)
    } else if resp.hovered() || frame.response.hovered() {
        Stroke::new(1.0_f32, theme::BORDER_SOFT)
    } else {
        Stroke::new(1.0_f32, theme::BORDER)
    };
    ui.painter().rect_stroke(
        frame.response.rect,
        CornerRadius::same(theme::RADIUS_SM),
        border_stroke,
        StrokeKind::Inside,
    );
    resp
}

/// Consistent aligned form row (fixed label column, vertically centered control).
pub fn form_row<R>(
    ui: &mut Ui,
    label_w: f32,
    label: &str,
    add_control: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_MD;
        ui.allocate_ui_with_layout(
            Vec2::new(label_w, 34.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(label)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
            },
        );
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width().max(80.0), 34.0),
            egui::Layout::left_to_right(egui::Align::Center),
            add_control,
        )
        .inner
    })
    .inner
}

/// Localized language field with one-click pills for auto/de/en.
pub fn language_input_localized(ui: &mut Ui, language: &mut String, lang: lore_core::UiLanguage) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let is_auto = language.trim().is_empty() || language.trim().eq_ignore_ascii_case("auto");
        if chip(ui, is_auto, crate::i18n::t(lang, "Auto", "Auto")).clicked() {
            language.clear();
        }
        for code in ["de", "en"] {
            if chip(ui, language.eq_ignore_ascii_case(code), code).clicked() {
                *language = code.to_string();
            }
        }
        input_field(ui, language, "auto", 92.0);
    });
}

#[allow(dead_code)]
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

/// Public wrapper so view code can paint the same vector icons used by chrome controls.
pub fn paint_inline_icon(painter: &egui::Painter, center: Pos2, icon: Icon, color: Color32) {
    paint_icon_sized(painter, center, icon, color, 0.72);
}

fn paint_icon(painter: &egui::Painter, center: Pos2, icon: Icon, color: Color32) {
    paint_icon_sized(painter, center, icon, color, 0.92);
}

fn paint_icon_sized(painter: &egui::Painter, center: Pos2, icon: Icon, color: Color32, s: f32) {
    let p = |dx: f32, dy: f32| Pos2::new(center.x + dx * s, center.y + dy * s);
    let sw = (1.65_f32 * s).max(1.25);
    let stroke = Stroke::new(sw, color);
    match icon {
        Icon::Library => {
            // Clean 3-spine shelf icon matching the precision target chrome.
            for (dx, top, rot) in [(-6.5, -7.0, 0.0), (-2.0, -7.5, 0.0), (2.2, -6.2, 1.8)] {
                painter.add(egui::Shape::line(
                    vec![
                        p(dx, top),
                        p(dx + 3.2, top),
                        p(dx + 3.2 + rot, 6.2),
                        p(dx + rot, 6.2),
                        p(dx, top),
                    ],
                    stroke,
                ));
            }
            painter.line_segment([p(-8.8, 8.2), p(8.8, 8.2)], stroke);
        }
        Icon::Jobs => {
            let body = egui::Rect::from_center_size(center, Vec2::new(16.0 * s, 11.5 * s));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let handle = egui::Rect::from_center_size(p(0.0, -7.2), Vec2::new(7.0 * s, 3.6 * s));
            painter.rect_stroke(handle, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.line_segment([p(-8.0, -0.8), p(8.0, -0.8)], Stroke::new(sw * 0.85, color));
        }
        Icon::Search => {
            painter.circle_stroke(p(-1.4, -1.4), 6.2 * s, stroke);
            painter.line_segment([p(3.2, 3.2), p(7.6, 7.6)], stroke);
        }
        Icon::Catalog => {
            for (dx, h) in [(-5.5, 13.0), (0.0, 9.5), (5.5, 11.5)] {
                let rect = egui::Rect::from_center_size(p(dx, 0.0), Vec2::new(3.6 * s, h * s));
                painter.rect_stroke(rect, CornerRadius::same(1), stroke, StrokeKind::Inside);
            }
        }
        Icon::Review => {
            // Clipboard-check icon matching the target navigation bar.
            let body = egui::Rect::from_min_max(p(-6.2, -6.5), p(6.2, 8.0));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let clip = egui::Rect::from_center_size(p(0.0, -7.0), Vec2::new(6.0 * s, 3.0 * s));
            painter.rect_filled(clip, CornerRadius::same(1), color);
            painter.add(egui::Shape::line(
                vec![p(-3.0, 1.2), p(-0.8, 3.6), p(3.4, -1.2)],
                stroke,
            ));
        }
        Icon::Health => {
            painter.circle_stroke(center, 7.8 * s, stroke);
            painter.add(egui::Shape::line(
                vec![
                    p(-4.5, 0.0),
                    p(-1.4, 0.0),
                    p(-0.2, -3.6),
                    p(1.4, 3.2),
                    p(2.6, 0.0),
                    p(4.8, 0.0),
                ],
                stroke,
            ));
        }
        Icon::Models => {
            let rect = egui::Rect::from_center_size(center, Vec2::splat(15.0 * s));
            painter.rect_stroke(rect, CornerRadius::same(3), stroke, StrokeKind::Inside);
            for dy in [-3.8, 0.0, 3.8] {
                painter.line_segment([p(-4.5, dy), p(4.5, dy)], Stroke::new(sw * 0.85, color));
            }
            painter.circle_filled(p(4.8, -4.8), 1.6 * s, color);
        }
        Icon::Settings => {
            // Sculpted 6-tooth Lucide-style gear cog (matches TeacherPro & Textbook Scanner).
            let mut pts = Vec::with_capacity(24);
            let outer_r = 7.9;
            let inner_r = 5.6;
            for i in 0..6 {
                let base = (i as f32) * (std::f32::consts::TAU / 6.0) - std::f32::consts::FRAC_PI_2;
                let offsets = [
                    (-0.22_f32, inner_r),
                    (-0.14_f32, outer_r),
                    (0.14_f32, outer_r),
                    (0.22_f32, inner_r),
                ];
                for (da, r) in offsets {
                    let a = base + da;
                    pts.push(p(a.cos() * r, a.sin() * r));
                }
            }
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.circle_stroke(center, 2.35 * s, Stroke::new(sw * 0.95, color));
        }
        Icon::Text => {
            let page = egui::Rect::from_min_max(p(-6.0, -7.6), p(6.0, 7.6));
            painter.rect_stroke(page, CornerRadius::same(2), stroke, StrokeKind::Inside);
            for dy in [-3.2, 0.0, 3.2] {
                let end = if dy > 2.0 { 1.8 } else { 3.2 };
                painter.line_segment([p(-3.2, dy), p(end, dy)], Stroke::new(sw * 0.85, color));
            }
        }
        Icon::Figures => {
            let frame = egui::Rect::from_min_max(p(-7.2, -5.8), p(7.2, 5.8));
            painter.rect_stroke(frame, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.circle_filled(p(-3.2, -2.0), 1.3 * s, color);
            painter.add(egui::Shape::line(
                vec![
                    p(-6.0, 4.4),
                    p(-1.5, 0.2),
                    p(1.6, 3.0),
                    p(3.8, 0.8),
                    p(6.2, 4.4),
                ],
                Stroke::new(sw * 0.85, color),
            ));
        }
        Icon::Summaries => {
            let sheet = egui::Rect::from_min_max(p(-6.2, -7.0), p(6.2, 7.0));
            painter.rect_stroke(sheet, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment([p(-3.2, -2.6), p(3.2, -2.6)], Stroke::new(sw * 0.85, color));
            painter.line_segment([p(-3.2, 0.8), p(3.2, 0.8)], Stroke::new(sw * 0.85, color));
            painter.line_segment([p(-3.2, 4.0), p(1.0, 4.0)], Stroke::new(sw * 0.85, color));
        }
        Icon::Structure => {
            let top = egui::Rect::from_center_size(p(0.0, -5.0), Vec2::new(5.5 * s, 3.6 * s));
            let bl = egui::Rect::from_center_size(p(-4.6, 4.8), Vec2::new(4.8 * s, 3.6 * s));
            let br = egui::Rect::from_center_size(p(4.6, 4.8), Vec2::new(4.8 * s, 3.6 * s));
            for r in [top, bl, br] {
                painter.rect_stroke(r, CornerRadius::same(1), stroke, StrokeKind::Inside);
            }
            painter.line_segment([p(0.0, -3.2), p(0.0, 0.2)], stroke);
            painter.line_segment([p(-4.6, 0.2), p(4.6, 0.2)], stroke);
            painter.line_segment([p(-4.6, 0.2), p(-4.6, 3.0)], stroke);
            painter.line_segment([p(4.6, 0.2), p(4.6, 3.0)], stroke);
        }
        Icon::BookOpen => {
            painter.add(egui::Shape::line(
                vec![
                    p(0.0, -4.5),
                    p(-7.2, -5.8),
                    p(-7.2, 5.2),
                    p(0.0, 6.4),
                    p(0.0, -4.5),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![p(0.0, -4.5), p(7.2, -5.8), p(7.2, 5.2), p(0.0, 6.4)],
                stroke,
            ));
        }
        Icon::Folder => {
            painter.add(egui::Shape::line(
                vec![
                    p(-7.2, -5.6),
                    p(-1.8, -5.6),
                    p(0.0, -3.4),
                    p(7.2, -3.4),
                    p(7.2, 5.8),
                    p(-7.2, 5.8),
                    p(-7.2, -5.6),
                ],
                stroke,
            ));
        }
        Icon::Copy => {
            let back = egui::Rect::from_min_max(p(-6.2, -6.2), p(2.4, 2.6));
            let front = egui::Rect::from_min_max(p(-2.2, -2.4), p(6.4, 6.4));
            painter.rect_stroke(back, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.rect_filled(front, CornerRadius::same(1), theme::PANEL_ELEVATED);
            painter.rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        Icon::Sparkle => {
            painter.add(egui::Shape::line(
                vec![
                    p(0.0, -7.2),
                    p(1.9, -1.9),
                    p(7.2, 0.0),
                    p(1.9, 1.9),
                    p(0.0, 7.2),
                    p(-1.9, 1.9),
                    p(-7.2, 0.0),
                    p(-1.9, -1.9),
                    p(0.0, -7.2),
                ],
                stroke,
            ));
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

/// Case- and diacritic-insensitive folding so a query for "Zoll" also marks
/// "Zölle" and "Brück" marks "Brücke", matching SQLite's FTS tokenizer.
pub fn fold_for_match(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        match ch {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'ß' | 'ẞ' => out.push_str("ss"),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ý' | 'ÿ' => out.push('y'),
            other => out.push(other),
        }
    }
    out
}

/// Highlight terms derived from the same meaningful query words keyword search
/// uses (function words such as "die" are not painted across the whole text).
pub fn highlight_terms(query: &str) -> Vec<String> {
    lore_core::query_terms(query)
        .into_iter()
        .map(|term| fold_for_match(&term))
        .filter(|term| !term.is_empty())
        .collect()
}

/// Byte ranges of word tokens that match a query term by prefix.
pub fn match_ranges(text: &str, terms: &[String]) -> Vec<(usize, usize)> {
    if terms.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut token_start: Option<usize> = None;
    let mut token = String::new();
    let mut token_end = 0usize;
    for (index, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if token_start.is_none() {
                token_start = Some(index);
                token.clear();
            }
            token.push(ch);
            token_end = index + ch.len_utf8();
        } else if let Some(start) = token_start.take() {
            let folded = fold_for_match(&token);
            if terms.iter().any(|term| folded.starts_with(term)) {
                ranges.push((start, token_end));
            }
        }
    }
    if let Some(start) = token_start {
        let folded = fold_for_match(&token);
        if terms.iter().any(|term| folded.starts_with(term)) {
            ranges.push((start, token_end));
        }
    }
    ranges
}

/// Layout job that paints matching terms with the accent selection wash.
pub fn highlighted_job(
    text: &str,
    terms: &[String],
    size: f32,
    color: Color32,
) -> egui::text::LayoutJob {
    let font = FontId::proportional(size);
    let base = egui::TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    let ranges = match_ranges(text, terms);
    if ranges.is_empty() {
        job.append(text, 0.0, base);
        return job;
    }
    let highlight = egui::TextFormat {
        font_id: FontId::new(size, theme::medium_family()),
        color: theme::TEXT,
        background: theme::tint(theme::ACCENT, 0x46),
        ..Default::default()
    };
    let mut cursor = 0usize;
    for (start, end) in ranges {
        if start > cursor {
            job.append(&text[cursor..start], 0.0, base.clone());
        }
        job.append(&text[start..end], 0.0, highlight.clone());
        cursor = end;
    }
    if cursor < text.len() {
        job.append(&text[cursor..], 0.0, base);
    }
    job
}

fn markdown_table_rows(markdown: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for line in markdown.lines() {
        let line = line.trim();
        if !line.starts_with('|') {
            continue;
        }
        // Ignore degenerate lone OCR pipes like "|" that carry no table cells.
        if line.matches('|').count() < 2 {
            continue;
        }
        let inner = line.trim_matches('|');
        let cells: Vec<String> = inner
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect();
        if cells.iter().all(String::is_empty) {
            continue;
        }
        let is_separator = !cells.is_empty()
            && cells.iter().all(|cell| {
                !cell.is_empty() && cell.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
            })
            && cells.iter().any(|cell| cell.contains('-'));
        if is_separator {
            continue;
        }
        rows.push(cells);
    }
    rows
}

/// Render a Markdown pipe table as a real striped grid, optionally highlighting
/// search terms in its cells. Returns false when `markdown` has no table rows.
pub fn markdown_table(ui: &mut Ui, markdown: &str, terms: &[String]) -> bool {
    let rows = markdown_table_rows(markdown);
    if rows.is_empty() {
        return false;
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let id = egui::Id::new((
        "lore-md-table",
        markdown.len(),
        rows.len(),
        rows[0].join("|"),
    ));
    egui::Frame::new()
        .fill(theme::PANEL_ELEVATED)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            egui::ScrollArea::horizontal()
                .id_salt(id.with("scroll"))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new(id.with("grid"))
                        .striped(true)
                        .spacing([16.0, 6.0])
                        .show(ui, |ui| {
                            for (row_index, row) in rows.iter().enumerate() {
                                for column in 0..columns {
                                    let cell = row.get(column).map(String::as_str).unwrap_or("");
                                    let color = if row_index == 0 {
                                        theme::TEXT
                                    } else {
                                        theme::TEXT_MUTED
                                    };
                                    ui.add(egui::Label::new(highlighted_job(
                                        cell,
                                        terms,
                                        if row_index == 0 {
                                            theme::FONT_CAPTION
                                        } else {
                                            theme::FONT_SMALL
                                        },
                                        color,
                                    )));
                                }
                                ui.end_row();
                            }
                        });
                });
        });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    #[test]
    fn highlight_ranges_fold_umlauts_and_use_prefix_matching() {
        let text = "Die Zölle und Zollsenkungen belasten Brücken, nicht Brüche.";
        let terms = highlight_terms("Wie wirken Zoll und Brück?");
        let matched: Vec<&str> = match_ranges(text, &terms)
            .into_iter()
            .map(|(start, end)| &text[start..end])
            .collect();
        assert_eq!(matched, ["Zölle", "Zollsenkungen", "Brücken"]);
        let natural = highlight_terms("Wie wirken die Zölle?");
        assert!(!natural.contains(&"die".to_string()));
        assert!(!natural.contains(&"wie".to_string()));
        assert!(match_ranges("Brüche", &highlight_terms("brüche")).len() == 1);
    }

    #[test]
    fn markdown_tables_parse_rows_and_skip_separator() {
        let rows = markdown_table_rows(
            "| Land | 1998 | 2015 |\n| --- | --- | --- |\n| China | 64,7 | 137,2 |\n| USA | 124,6 | 114,6 |",
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ["Land", "1998", "2015"]);
        assert_eq!(rows[2], ["USA", "124,6", "114,6"]);
        assert!(markdown_table_rows("kein Tabellenformat").is_empty());
    }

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
    fn numeric_field_keeps_following_controls_still_across_digit_boundaries() {
        let mut measured = Vec::new();
        for page in [9_u32, 10, 260, 999] {
            let mut harness = Harness::new_ui_state(
                |ui, state: &mut (u32, egui::Rect)| {
                    ui.horizontal(|ui| {
                        let field = numeric_field(ui, &mut state.0, 1..=999);
                        state.1 = field.rect;
                        secondary_button(ui, "Next");
                    });
                },
                (page, egui::Rect::NOTHING),
            );
            harness.run();
            let next = harness.get_by_label("Next").rect();
            let field = harness.state().1;
            measured.push((field.width(), field.height(), next.min.x, next.min.y));
        }
        for entry in &measured[1..] {
            assert_eq!(*entry, measured[0], "row shifted between page values");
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
                    *clicked |= pillar_tab(ui, "navigation", selected, 84.0).clicked();
                    icon_tab(ui, Icon::Search, "rail", selected);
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
