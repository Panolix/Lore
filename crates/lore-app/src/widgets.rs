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
/// Semantic Option C borderless tints for passage kinds (7 distinct hues).
pub fn kind_style(kind: &str) -> (Color32, Color32) {
    match kind.trim().to_ascii_lowercase().as_str() {
        "explanation" | "concept" | "definition" => {
            (theme::ACCENT, theme::tint(theme::ACCENT, 0x29))
        }
        "exercise" | "task" | "practice" => (theme::AMBER, theme::tint(theme::AMBER, 0x29)),
        "solution" | "answer" | "key" => (theme::GREEN, theme::tint(theme::GREEN, 0x29)),
        "summary" | "overview" => (theme::PURPLE, theme::tint(theme::PURPLE, 0x29)),
        "vocabulary" | "glossary" | "vocab" => {
            let fg = Color32::from_rgb(0xf4, 0x72, 0xb6); // #f472b6
            (fg, theme::tint(fg, 0x29))
        }
        "table" => {
            let fg = Color32::from_rgb(0x2d, 0xd4, 0xbf); // #2dd4bf
            (fg, theme::tint(fg, 0x29))
        }
        "figure" | "image" | "diagram" | "media" => {
            let fg = Color32::from_rgb(0xfb, 0x92, 0x3c); // #fb923c
            (fg, theme::tint(fg, 0x29))
        }
        _ => (theme::TEXT_MUTED, theme::PANEL_ELEVATED),
    }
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

/// Returns true only when focus came from keyboard navigation (matching CSS `:focus-visible`).
fn keyboard_focused(ui: &Ui, response: &Response) -> bool {
    response.has_focus()
        && ui.ctx().data(|d| {
            d.get_temp::<bool>(egui::Id::new("lore-kb-focus"))
                .unwrap_or(false)
        })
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
/// matching CSS `transform: scale(0.98)` identically to TeacherPro & FolioScan.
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
    // Match FolioScan's `.btn` transitions: 100ms ease-out hover, 90ms ease-out press,
    // restarting ease-out on both enter and leave so hover never feels sticky.
    let hov_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("hover"),
        hovered,
        theme::T_HOVER,
        theme::ease_out_css,
    );
    let prs_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("press"),
        pressed,
        theme::T_PRESS,
        theme::ease_out_css,
    );
    let press_scale = 1.0 - theme::PRESS_DELTA * prs_t;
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

    if keyboard_focused(ui, &response) {
        let focus_color = if fg == theme::RED {
            theme::RED
        } else {
            theme::ACCENT
        };
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(theme::RADIUS_SM + 1),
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
        theme::BTN_H,
        Some(theme::BTN_H),
    )
    .on_hover_text(tooltip);

    let popup_id = ui.make_persistent_id(id);
    egui::Popup::menu(&response)
        .id(popup_id)
        .gap(4.0)
        .frame(suite_popup_frame())
        .show(|ui| {
            ui.set_min_width(196.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            add_contents(ui);
        });
}

/// One row inside an [`overflow_menu`] popup with suite hover styling and an
/// explicit pointing-hand cursor (or `NotAllowed` when disabled).
pub fn menu_item(ui: &mut Ui, label: &str, danger: bool, enabled: bool) -> Response {
    let font = FontId::new(theme::FONT_SMALL, theme::medium_family());
    let base_fg = if danger { theme::RED } else { theme::TEXT };
    let fg = if enabled {
        base_fg
    } else {
        base_fg.gamma_multiply(0.45)
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let width = ui.available_width().max(galley.size().x + 20.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), sense);
    let response = response.on_hover_cursor(if enabled {
        CursorIcon::PointingHand
    } else {
        CursorIcon::NotAllowed
    });
    if ui.is_rect_visible(rect) {
        let hovered = enabled && (response.hovered() || keyboard_focused(ui, &response));
        let hover_t = theme::animate_directional(
            ui.ctx(),
            response.id.with("hov"),
            hovered,
            theme::T_HOVER,
            theme::ease_out_css,
        );
        let hover_bg = if danger {
            theme::tint(theme::RED, 0x24)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 20)
        };
        let fill = theme::lerp_color(Color32::TRANSPARENT, hover_bg, hover_t);
        if fill.a() > 0 {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), fill);
        }
        let text_color = if enabled && !danger {
            theme::lerp_color(theme::TEXT_SECONDARY, Color32::WHITE, hover_t)
        } else {
            fg
        };
        ui.painter().galley_with_override_text_color(
            Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_color,
        );
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    response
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
        theme::BTN_H,
        None,
        egui::FontFamily::Proportional, // egui dark-on-cyan gamma thickens ink by ~100-150 units; 400 stays crisp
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
        Stroke::new(1.0_f32, theme::tint(theme::ACCENT, 0x85)),
        theme::BTN_H,
        None,
    )
}

/// 28 px tall primary button aligned with `pillar_tab` and `icon_tab` in the top bar.
pub fn topbar_primary_button(ui: &mut Ui, label: &str) -> Response {
    // egui blends dark-on-cyan in sRGB gamma, thickening ink dramatically; 400 stays crisp and matches web apps.
    let font_id = FontId::new(theme::FONT_SMALL, egui::FontFamily::Proportional);
    let has_text = !label.is_empty();
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, theme::ON_ACCENT);
    let icon_w = 10.0_f32;
    let gap = if has_text { 6.0_f32 } else { 0.0_f32 };
    let content_w = icon_w + gap + if has_text { galley.size().x } else { 0.0 };
    let min_w = if !has_text { 28.0 } else { content_w + 24.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(min_w, 28.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            ui.is_enabled(),
            if has_text { label } else { "Add" },
        )
    });
    let response = response.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hovered = ui.is_enabled() && response.hovered();
        let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
        let hov_t = theme::animate_directional(
            ui.ctx(),
            response.id.with("hov"),
            hovered,
            theme::T_HOVER,
            theme::ease_out_css,
        );
        let prs_t = theme::animate_directional(
            ui.ctx(),
            response.id.with("prs"),
            pressed,
            theme::T_PRESS,
            theme::ease_out_css,
        );
        let press_scale = 1.0 - theme::PRESS_DELTA * prs_t;
        let bg = theme::lerp_color(theme::ACCENT, theme::ACCENT_HOVER, hov_t);
        let fg = theme::ON_ACCENT;
        let start_idx = silk_press_start(ui);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        let start_x = rect.center().x - content_w * 0.5;
        let cx = start_x + icon_w * 0.5;
        let cy = rect.center().y;
        let plus_stroke = Stroke::new(1.45_f32, fg);
        ui.painter().line_segment(
            [Pos2::new(cx - 4.5, cy), Pos2::new(cx + 4.5, cy)],
            plus_stroke,
        );
        ui.painter().line_segment(
            [Pos2::new(cx, cy - 4.5), Pos2::new(cx, cy + 4.5)],
            plus_stroke,
        );
        if has_text {
            let text_pos = egui::pos2(
                start_x + icon_w + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            ui.painter()
                .galley_with_override_text_color(text_pos, galley, fg);
        }
        apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
        if keyboard_focused(ui, &response) {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                CornerRadius::same(theme::RADIUS_SM + 1),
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
        theme::BTN_H,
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
        theme::BTN_H,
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
        theme::BTN_H,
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
        let hovered = ui.is_enabled() && response.hovered() && !active;
        let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
        let bg = if active {
            if pressed {
                theme::BUTTON_BG.gamma_multiply(0.90)
            } else {
                theme::BUTTON_BG
            }
        } else if pressed {
            Color32::from_rgb(28, 28, 32)
        } else {
            Color32::TRANSPARENT
        };
        let fg = if active {
            theme::ACCENT
        } else if hovered {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        let icon_color = fg;

        if active {
            ui.painter().rect_filled(
                rect.translate(Vec2::new(0.0, 1.0)),
                CornerRadius::same(theme::RADIUS_SM),
                Color32::from_black_alpha(105),
            );
        }
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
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
        if keyboard_focused(ui, &response) {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                CornerRadius::same(theme::RADIUS_SM + 1),
                Stroke::new(2.0_f32, theme::ACCENT),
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

    let hover_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("hov"),
        response.hovered(),
        theme::T_HOVER,
        theme::ease_out_css,
    );
    let prs_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("prs"),
        response.is_pointer_button_down_on(),
        theme::T_PRESS,
        theme::ease_out_css,
    );
    let press_scale = 1.0 - theme::PRESS_DELTA * prs_t;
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
    let hover_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("hov"),
        enabled && response.hovered(),
        theme::T_HOVER,
        theme::ease_out_css,
    );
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

/// Divided settings row matching TeacherPro's crisp Settings panel grammar.
pub fn setting_row(
    ui: &mut Ui,
    title: &str,
    desc: &str,
    show_divider: bool,
    control: impl FnOnce(&mut Ui),
) {
    let row_resp = ui.horizontal(|ui| {
        let max_text_w = (ui.available_width() - 250.0).clamp(180.0, 520.0);
        ui.allocate_ui_with_layout(
            Vec2::new(max_text_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(theme::medium_text(title, theme::FONT_SMALL).color(theme::TEXT));
                ui.add(
                    egui::Label::new(
                        RichText::new(desc)
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_SOFT),
                    )
                    .wrap(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
    if show_divider {
        ui.add_space(10.0);
        let y = row_resp.response.rect.bottom() + 10.0;
        ui.painter().hline(
            ui.max_rect().x_range(),
            y,
            Stroke::new(1.0_f32, theme::BORDER),
        );
        ui.add_space(11.0);
    }
}

/// 42x24 pill toggle switch matching the approved suite comparison spec.
pub fn toggle_switch(ui: &mut Ui, value: &mut bool, accessible_label: &str) -> Response {
    let size = Vec2::new(42.0, 24.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() && ui.is_enabled() {
        *value = !*value;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let on_t = theme::animate_directional(
            ui.ctx(),
            response.id.with("on"),
            *value,
            theme::T_CONTROL,
            theme::ease_out_smooth,
        );
        let off_bg = Color32::from_rgb(36, 36, 41); // #242429
        let off_border = if response.hovered() && ui.is_enabled() {
            Color32::from_rgb(113, 113, 122) // #71717a
        } else {
            Color32::from_rgb(82, 82, 91) // #52525b
        };
        let on_fill = if response.hovered() && ui.is_enabled() {
            theme::ACCENT_HOVER
        } else {
            theme::ACCENT
        };
        let bg = theme::lerp_color(off_bg, on_fill, on_t);
        let border = theme::lerp_color(off_border, on_fill, on_t);
        let radius = CornerRadius::same(12);
        ui.painter().rect_filled(rect, radius, bg);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        let knob_x = rect.left() + 12.0 + on_t * 18.0;
        let knob_center = Pos2::new(knob_x, rect.center().y);
        ui.painter().circle_filled(
            knob_center + Vec2::new(0.0, 1.0),
            9.0,
            Color32::from_rgba_unmultiplied(0, 0, 0, 96),
        );
        ui.painter().circle_filled(knob_center, 9.0, theme::TEXT);
        if keyboard_focused(ui, &response) {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                CornerRadius::same(13),
                Stroke::new(1.0_f32, theme::BG),
                StrokeKind::Outside,
            );
            ui.painter().rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(14),
                Stroke::new(2.0_f32, theme::ACCENT),
                StrokeKind::Outside,
            );
        }
    }
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Checkbox,
            ui.is_enabled(),
            *value,
            accessible_label,
        )
    });
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// 4px cyan-filled range slider with 16px white thumb and tabular pill readout.
pub fn suite_slider_u32(
    ui: &mut Ui,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    unit: &str,
) -> Response {
    let min = *range.start() as f32;
    let max = (*range.end() as f32).max(min + 1.0);
    let track_w = 152.0_f32;
    let total_w = track_w + 10.0 + 68.0;
    let mut changed = false;

    let inner = ui.allocate_ui_with_layout(
        Vec2::new(total_w, 26.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let (rect, mut resp) =
                ui.allocate_exact_size(Vec2::new(track_w, 20.0), Sense::click_and_drag());
            let mut frac = ((*value as f32 - min) / (max - min)).clamp(0.0, 1.0);
            if (resp.clicked() || resp.dragged())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let next_frac = ((pos.x - rect.left() - 8.0) / (track_w - 16.0)).clamp(0.0, 1.0);
                let raw = min + next_frac * (max - min);
                let snapped = (raw / 10.0).round() * 10.0;
                let next_val = snapped.clamp(min, max) as u32;
                if next_val != *value {
                    *value = next_val;
                    changed = true;
                    resp.mark_changed();
                }
                frac = ((*value as f32 - min) / (max - min)).clamp(0.0, 1.0);
            }
            if ui.is_rect_visible(rect) {
                let cy = rect.center().y;
                let track = egui::Rect::from_min_max(
                    Pos2::new(rect.left() + 8.0, cy - 2.0),
                    Pos2::new(rect.right() - 8.0, cy + 2.0),
                );
                ui.painter()
                    .rect_filled(track, CornerRadius::same(2), theme::BORDER_SOFT);
                let knob_x = track.left() + frac * track.width();
                let filled = egui::Rect::from_min_max(track.min, Pos2::new(knob_x, track.max.y));
                ui.painter()
                    .rect_filled(filled, CornerRadius::same(2), theme::ACCENT);
                ui.painter()
                    .circle_filled(Pos2::new(knob_x, cy), 8.0, theme::TEXT);
                if resp.has_focus() {
                    ui.painter().circle_stroke(
                        Pos2::new(knob_x, cy),
                        10.0,
                        Stroke::new(2.0_f32, theme::ACCENT),
                    );
                }
            }
            ui.add_space(10.0);
            let readout = format!("{value} {unit}");
            let font = FontId::new(theme::FONT_CAPTION, theme::medium_family());
            let galley = ui
                .painter()
                .layout_no_wrap(readout, font, theme::TEXT_SECONDARY);
            let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(68.0, 24.0), Sense::hover());
            ui.painter().rect_filled(
                pill_rect,
                CornerRadius::same(theme::RADIUS_SM),
                theme::BUTTON_BG,
            );
            ui.painter().galley(
                pill_rect.center() - galley.size() * 0.5,
                galley,
                theme::TEXT_SECONDARY,
            );
            resp.on_hover_cursor(CursorIcon::PointingHand)
        },
    );
    let mut resp = inner.inner;
    if changed {
        resp.mark_changed();
    }
    resp
}

/// 4px cyan-filled float range slider with 16px white thumb and tabular pill readout.
pub fn suite_slider_f32(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fmt: impl Fn(f32) -> String,
) -> Response {
    let min = *range.start();
    let max = (*range.end()).max(min + f32::EPSILON);
    let step = step.max(0.001);
    let track_w = 152.0_f32;
    let pill_w = 56.0_f32;
    let total_w = track_w + 10.0 + pill_w;
    let mut changed = false;

    let inner = ui.allocate_ui_with_layout(
        Vec2::new(total_w, 26.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let (rect, mut resp) =
                ui.allocate_exact_size(Vec2::new(track_w, 20.0), Sense::click_and_drag());
            let mut frac = ((*value - min) / (max - min)).clamp(0.0, 1.0);
            if (resp.clicked() || resp.dragged())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let next_frac = ((pos.x - rect.left() - 8.0) / (track_w - 16.0)).clamp(0.0, 1.0);
                let raw = min + next_frac * (max - min);
                let snapped = (raw / step).round() * step;
                let next_val = snapped.clamp(min, max);
                if (next_val - *value).abs() > f32::EPSILON {
                    *value = next_val;
                    changed = true;
                    resp.mark_changed();
                }
                frac = ((*value - min) / (max - min)).clamp(0.0, 1.0);
            }
            if ui.is_rect_visible(rect) {
                let cy = rect.center().y;
                let track = egui::Rect::from_min_max(
                    Pos2::new(rect.left() + 8.0, cy - 2.0),
                    Pos2::new(rect.right() - 8.0, cy + 2.0),
                );
                ui.painter()
                    .rect_filled(track, CornerRadius::same(2), theme::BORDER_SOFT);
                let knob_x = track.left() + frac * track.width();
                let filled = egui::Rect::from_min_max(track.min, Pos2::new(knob_x, track.max.y));
                ui.painter()
                    .rect_filled(filled, CornerRadius::same(2), theme::ACCENT);
                ui.painter()
                    .circle_filled(Pos2::new(knob_x, cy), 8.0, theme::TEXT);
                if resp.has_focus() {
                    ui.painter().circle_stroke(
                        Pos2::new(knob_x, cy),
                        11.0,
                        Stroke::new(2.0_f32, theme::ACCENT),
                    );
                }
            }
            ui.add_space(10.0);
            let readout = fmt(*value);
            let font = FontId::new(theme::FONT_CAPTION, theme::medium_family());
            let galley = ui
                .painter()
                .layout_no_wrap(readout, font, theme::TEXT_SECONDARY);
            let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(pill_w, 24.0), Sense::hover());
            ui.painter().rect_filled(
                pill_rect,
                CornerRadius::same(theme::RADIUS_SM),
                theme::BUTTON_BG,
            );
            ui.painter().galley(
                pill_rect.center() - galley.size() * 0.5,
                galley,
                theme::TEXT_SECONDARY,
            );
            resp.on_hover_cursor(CursorIcon::PointingHand)
        },
    );
    let mut resp = inner.inner;
    if changed {
        resp.mark_changed();
    }
    resp
}

const COMBO_PAD_LEFT: f32 = 11.0;
const COMBO_PAD_RIGHT: f32 = 10.0;
const COMBO_ICON_GAP: f32 = 8.0;
const COMBO_CHEVRON_W: f32 = 12.0;

/// Shared dark popup frame matching the suite's `.csd-menu` components.
pub fn suite_popup_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgb(0x1a, 0x1a, 0x1e))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0x35, 0x35, 0x3c)))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(egui::Margin::same(4))
        .shadow(egui::Shadow {
            offset: [0, 10],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(150),
        })
}

/// Exact trigger width used by [`SuiteCombo`] for a given selected label so
/// `horizontal_wrapped` rows reserve the right amount of space.
pub fn suite_combo_trigger_width(ui: &Ui, selected: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(selected.to_string(), font, theme::TEXT);
    (galley.size().x + COMBO_PAD_LEFT + COMBO_PAD_RIGHT + COMBO_ICON_GAP + COMBO_CHEVRON_W)
        .max(ui.spacing().combo_width)
}

/// Suite custom-dropdown trigger matching FilmGrainPro's calm `.csd` style:
/// steady fill with `INPUT_BORDER` → `INPUT_BORDER_HOVER` → `ACCENT` border
/// transition (120ms), no click squish/bounce, rotating stroke chevron when
/// open, dark bordered popup 4px below the trigger, 28px option rows with 4px
/// gap, accent selected row with a vector check mark, and an explicit
/// pointing-hand cursor throughout.
pub struct SuiteCombo {
    id_salt: egui::Id,
    selected_text: egui::WidgetText,
    width: Option<f32>,
    height: Option<f32>,
}

/// Create a Lore dropdown matching the suite's custom dark dropdowns.
pub fn suite_combo(id_salt: impl std::hash::Hash) -> SuiteCombo {
    SuiteCombo {
        id_salt: egui::Id::new(id_salt),
        selected_text: egui::WidgetText::default(),
        width: None,
        height: None,
    }
}

impl SuiteCombo {
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn selected_text(mut self, selected_text: impl Into<egui::WidgetText>) -> Self {
        self.selected_text = selected_text.into();
        self
    }

    pub fn show_ui<R>(
        self,
        ui: &mut Ui,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        let Self {
            id_salt,
            selected_text,
            width,
            height,
        } = self;

        let button_id = ui.make_persistent_id(id_salt);
        let popup_id = button_id.with("popup");
        let is_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let enabled = ui.is_enabled();

        let trigger_h = ui.spacing().interact_size.y;
        let chrome_w = COMBO_PAD_LEFT + COMBO_PAD_RIGHT + COMBO_ICON_GAP + COMBO_CHEVRON_W;
        let (wrap_mode, wrap_w) = match width {
            Some(fixed_w) => (egui::TextWrapMode::Truncate, (fixed_w - chrome_w).max(0.0)),
            None => (egui::TextWrapMode::Extend, f32::INFINITY),
        };
        let label_plain = selected_text.text().to_owned();
        let galley =
            selected_text.into_galley(ui, Some(wrap_mode), wrap_w, egui::TextStyle::Button);
        let trigger_w = width
            .unwrap_or_else(|| (galley.size().x + chrome_w).max(ui.spacing().combo_width))
            .max(chrome_w);

        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(trigger_w, trigger_h), Sense::click());
        response.widget_info(|| {
            let mut info = WidgetInfo::new(WidgetType::ComboBox);
            info.enabled = enabled;
            info.current_text_value = Some(label_plain.clone());
            info
        });
        let response = response.on_hover_cursor(if enabled {
            CursorIcon::PointingHand
        } else {
            CursorIcon::NotAllowed
        });

        if ui.is_rect_visible(rect) {
            let hovered = enabled && response.hovered();
            let focused = enabled && keyboard_focused(ui, &response);

            let hov_t = theme::animate_directional(
                ui.ctx(),
                button_id.with("hov"),
                hovered,
                theme::T_COMBO,
                theme::ease_out_css,
            );
            let open_t = theme::animate_directional(
                ui.ctx(),
                button_id.with("open"),
                is_open,
                theme::T_COMBO,
                theme::ease_out_css,
            );
            let open_color_t = theme::animate_directional(
                ui.ctx(),
                button_id.with("open_c"),
                is_open || focused,
                theme::T_COMBO_COLOR,
                theme::ease_out_css,
            );
            let chev_color_t = theme::animate_directional(
                ui.ctx(),
                button_id.with("chev_c"),
                is_open,
                theme::T_COMBO_COLOR,
                theme::ease_out_css,
            );

            let mut bg = theme::BUTTON_BG;
            let resting_border =
                theme::lerp_color(theme::INPUT_BORDER, theme::INPUT_BORDER_HOVER, hov_t);
            let mut border = theme::lerp_color(resting_border, theme::ACCENT, open_color_t);
            let mut fg = theme::TEXT;
            let mut chevron_color =
                theme::lerp_color(theme::TEXT_MUTED, theme::ACCENT, chev_color_t);

            if !enabled {
                bg = bg.gamma_multiply(0.45);
                border = border.gamma_multiply(0.45);
                fg = fg.gamma_multiply(0.45);
                chevron_color = chevron_color.gamma_multiply(0.45);
            }

            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS_SM),
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );

            ui.painter().galley_with_override_text_color(
                Pos2::new(
                    rect.left() + COMBO_PAD_LEFT,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                fg,
            );

            // Lucide-style stroke chevron that rotates 180° and shifts to accent when open.
            let chev_center = Pos2::new(
                rect.right() - COMBO_PAD_RIGHT - COMBO_CHEVRON_W * 0.5,
                rect.center().y,
            );
            let angle = open_t * std::f32::consts::PI;
            let (sin_a, cos_a) = angle.sin_cos();
            let rot = |dx: f32, dy: f32| {
                Pos2::new(
                    chev_center.x + dx * cos_a - dy * sin_a,
                    chev_center.y + dx * sin_a + dy * cos_a,
                )
            };
            let chev_pts = vec![rot(-3.8, -1.8), rot(0.0, 2.0), rot(3.8, -1.8)];
            ui.painter().add(egui::Shape::line(
                chev_pts,
                Stroke::new(1.5_f32, chevron_color),
            ));
        }

        let max_h = height.unwrap_or(260.0);
        let min_menu_w = rect.width().max(150.0);
        let inner = egui::Popup::menu(&response)
            .id(popup_id)
            .gap(4.0)
            .width(min_menu_w)
            .frame(suite_popup_frame())
            .style(|style: &mut egui::Style| {
                style.spacing.item_spacing.y = 4.0;
                style.spacing.button_padding = Vec2::new(10.0, 0.0);
                style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
                style.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
                style.visuals.widgets.active.bg_stroke = Stroke::NONE;
                style.visuals.widgets.open.bg_stroke = Stroke::NONE;
            })
            .show(|ui| {
                ui.set_min_width((min_menu_w - 8.0).max(142.0));
                egui::ScrollArea::vertical()
                    .max_height(max_h)
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        add_contents(ui)
                    })
                    .inner
            })
            .map(|r| r.inner);

        egui::InnerResponse { inner, response }
    }
}

/// One option row inside a [`SuiteCombo`] popup: 28px high, 6px radius,
/// 60ms hover tint, bright hover label, and accent text with a crisp vector
/// check mark when selected (matching `.csd-option`).
pub fn combo_option(ui: &mut Ui, selected: bool, label: impl Into<String>) -> Response {
    let label = label.into();
    let font_family = if selected {
        theme::medium_family()
    } else {
        egui::FontFamily::Proportional
    };
    let font = FontId::new(theme::FONT_SMALL, font_family);
    let base_fg = if selected {
        theme::ACCENT
    } else {
        theme::TEXT_SECONDARY
    };
    let galley = ui.painter().layout_no_wrap(label.clone(), font, base_fg);
    let check_reserve = if selected { 22.0 } else { 0.0 };
    let width = ui
        .available_width()
        .max(galley.size().x + 20.0 + check_reserve);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let enabled = response.enabled();
    let response = response.on_hover_cursor(if enabled {
        CursorIcon::PointingHand
    } else {
        CursorIcon::NotAllowed
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hovered = enabled && (response.hovered() || keyboard_focused(ui, &response));
    let hover_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("hov"),
        hovered,
        theme::T_COMBO_OPTION,
        theme::ease_out_css,
    );
    let selected_bg = theme::tint(theme::ACCENT, 0x29);
    let hover_bg = Color32::from_rgba_unmultiplied(255, 255, 255, 20);
    let fill = if selected {
        theme::lerp_color(selected_bg, theme::tint(theme::ACCENT, 0x3b), hover_t)
    } else {
        theme::lerp_color(Color32::TRANSPARENT, hover_bg, hover_t)
    };
    let fg = if selected {
        theme::ACCENT
    } else {
        theme::lerp_color(theme::TEXT_SECONDARY, Color32::WHITE, hover_t)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), fill);
    ui.painter().galley_with_override_text_color(
        Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    if selected {
        let cx = rect.right() - 14.0;
        let cy = rect.center().y;
        let check_pts = vec![
            Pos2::new(cx - 4.0, cy + 0.2),
            Pos2::new(cx - 1.2, cy + 3.0),
            Pos2::new(cx + 4.2, cy - 3.0),
        ];
        ui.painter()
            .add(egui::Shape::line(check_pts, Stroke::new(1.55_f32, fg)));
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, selected, &label));
    response
}

/// Borderless Option C semantic chip for passage-kind filters in Search.
pub fn kind_chip(
    ui: &mut Ui,
    selected: bool,
    label: impl Into<String>,
    fg: Color32,
    bg: Color32,
) -> Response {
    let label = label.into();
    let font = FontId::new(theme::FONT_CAPTION, theme::medium_family());
    let probe = ui.painter().layout_no_wrap(label.clone(), font.clone(), fg);
    let size = Vec2::new(probe.size().x + 20.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response.on_hover_cursor(CursorIcon::PointingHand);
    }
    let enabled = response.enabled();
    let hovered = enabled && response.hovered();
    let hover_t: f32 = if hovered { 1.0 } else { 0.0 };
    // Resting chips keep their full tint; hovering lifts the tint slightly
    // without dipping dark first.
    let hover_fill = if bg.a() < 255 {
        theme::tint(bg, bg.a().saturating_add(0x14))
    } else {
        Color32::from_rgb(0x36, 0x36, 0x3a)
    };
    let fill = theme::lerp_color(bg, hover_fill, hover_t);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), fill);
    if selected {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.5_f32, fg),
            StrokeKind::Inside,
        );
    }
    ui.painter()
        .galley(rect.center() - probe.size() * 0.5, probe, fg);
    if keyboard_focused(ui, &response) {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(theme::RADIUS_SM + 1),
            Stroke::new(2.0_f32, theme::ACCENT),
            StrokeKind::Inside,
        );
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, response.enabled(), selected, &label)
    });
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Compact 28×28 painted icon button with active state (reuses private 4-arg `paint_icon` + `Icon`).
pub fn icon_tab(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, label));
    let response = response.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hovered = ui.is_enabled() && response.hovered();
        let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
        let hov_t = theme::animate_directional(
            ui.ctx(),
            response.id.with("hov"),
            hovered,
            theme::T_HOVER,
            theme::ease_out_css,
        );
        let prs_t = theme::animate_directional(
            ui.ctx(),
            response.id.with("prs"),
            pressed,
            theme::T_PRESS,
            theme::ease_out_css,
        );
        let press_scale = 1.0 - theme::PRESS_DELTA * prs_t;
        let bg = if active {
            theme::tint(theme::ACCENT, 0x29)
        } else {
            theme::lerp_color(Color32::TRANSPARENT, theme::BUTTON_BG_HOVER, hov_t)
        };
        let fg = if active {
            theme::ACCENT_HOVER
        } else {
            theme::lerp_color(theme::TEXT_MUTED, theme::TEXT, hov_t)
        };
        let start_idx = silk_press_start(ui);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        paint_icon(ui.painter(), rect.center(), icon, fg);
        apply_silk_press_transform(ui, start_idx, rect.center(), press_scale);
        if keyboard_focused(ui, &response) {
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
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    // Exact TeacherPro D3 Option A: borderless accent-tint toggle, 0ms crisp state swap, pure tonal press.
    let bg = if selected {
        if pressed {
            theme::tint(theme::ACCENT, 0x36)
        } else if hovered {
            theme::tint(theme::ACCENT, 0x32)
        } else {
            theme::tint(theme::ACCENT, 0x29)
        }
    } else if pressed {
        Color32::from_rgb(26, 26, 30)
    } else if hovered {
        theme::BUTTON_BG_HOVER
    } else {
        Color32::from_rgb(30, 30, 33)
    };
    let text_color = if selected {
        theme::ACCENT
    } else if hovered {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);

    let galley = ui.painter().layout_no_wrap(label.clone(), font, text_color);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, text_color);

    if keyboard_focused(ui, &response) {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(theme::RADIUS_SM + 1),
            Stroke::new(2.0_f32, theme::ACCENT),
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
        .corner_radius(theme::RADIUS_MD)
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
    let size = Vec2::new(galley.size().x + theme::TAG_PAD_X * 2.0, theme::TAG_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

/// Status tag — Option C (Quiet Borderless Tint · 6px radius · 24px height · 6px dot).
pub fn status_pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::new(theme::FONT_MICRO, theme::medium_family());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(
        galley.size().x + theme::TAG_PAD_X * 2.0 + 12.0,
        theme::TAG_H,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().circle_filled(
        Pos2::new(rect.left() + theme::TAG_PAD_X + 3.0, rect.center().y),
        3.0,
        fg,
    );
    ui.painter().galley(
        Pos2::new(
            rect.left() + theme::TAG_PAD_X + 12.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
}

pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::new(theme::FONT_MICRO, theme::medium_family());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + theme::TAG_PAD_X * 2.0, theme::TAG_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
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
    let hover_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("hover"),
        enabled && response.hovered(),
        theme::T_HOVER,
        theme::ease_out_css,
    );
    let prs_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        theme::T_PRESS,
        theme::ease_out_css,
    );
    let press_scale = 1.0 - theme::PRESS_DELTA * prs_t;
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
    if keyboard_focused(ui, &response) {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(theme::RADIUS_SM + 1),
            Stroke::new(2.0_f32, theme::ACCENT),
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

    let hovered = ui.is_enabled() && response.hovered() && !selected;
    let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
    if selected {
        ui.painter().rect_filled(
            rect.translate(Vec2::new(0.0, 1.0)),
            CornerRadius::same(theme::RADIUS_SM),
            Color32::from_black_alpha(105),
        );
        let pill_bg = if pressed {
            theme::BUTTON_BG.gamma_multiply(0.90)
        } else {
            theme::BUTTON_BG
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), pill_bg);
    } else if pressed {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Color32::from_rgb(28, 28, 32),
        );
    }

    let text_color = if selected {
        theme::ACCENT
    } else if hovered {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let icon_color = text_color;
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

    if keyboard_focused(ui, &response) {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(theme::RADIUS_SM + 1),
            Stroke::new(2.0_f32, theme::ACCENT),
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
    let (response, _, _) = book_card_inner(ui, book, selected, lang, active_progress, false, None);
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
    cover: Option<&egui::TextureHandle>,
) -> (bool, BookCardAction) {
    let (response, action, blocked_click) =
        book_card_inner(ui, book, selected, lang, active_progress, true, cover);
    let card_clicked = response.clicked() && !blocked_click;
    (card_clicked, action)
}

fn format_book_stats(
    lang: crate::i18n::UiLanguage,
    pages: u32,
    passages: usize,
    figures: usize,
) -> String {
    match lang {
        crate::i18n::UiLanguage::De => {
            let page_word = if pages == 1 { "Seite" } else { "Seiten" };
            let passage_word = if passages == 1 { "Passage" } else { "Passagen" };
            if figures > 0 {
                format!("{pages} {page_word} · {passages} {passage_word} · {figures} Abb.")
            } else {
                format!("{pages} {page_word} · {passages} {passage_word}")
            }
        }
        crate::i18n::UiLanguage::En => {
            let page_word = if pages == 1 { "page" } else { "pages" };
            let passage_word = if passages == 1 { "passage" } else { "passages" };
            if figures > 0 {
                format!("{pages} {page_word} · {passages} {passage_word} · {figures} fig.")
            } else {
                format!("{pages} {page_word} · {passages} {passage_word}")
            }
        }
    }
}

fn paint_book_cover(ui: &mut Ui, cover_rect: egui::Rect, cover: Option<&egui::TextureHandle>) {
    let radius = CornerRadius::same(theme::RADIUS_SM);
    ui.painter()
        .rect_filled(cover_rect, radius, theme::PANEL_ELEVATED);
    if let Some(tex) = cover {
        let tex_size = tex.size_vec2();
        let target_aspect = cover_rect.width() / cover_rect.height().max(1.0);
        let tex_aspect = tex_size.x / tex_size.y.max(1.0);
        // Top-aligned aspect-fill so book cover titles are never clipped.
        let uv = if tex_aspect > target_aspect {
            let crop_w = target_aspect / tex_aspect;
            let x0 = (1.0 - crop_w) * 0.5;
            egui::Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + crop_w, 1.0))
        } else {
            let crop_h = (tex_aspect / target_aspect).clamp(0.1, 1.0);
            egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, crop_h))
        };
        egui::Image::new(egui::load::SizedTexture::from_handle(tex))
            .uv(uv)
            .corner_radius(radius)
            .paint_at(ui, cover_rect);
    } else {
        // Quiet placeholder lines while the preview decodes or if none exists yet.
        let bar_x = cover_rect.left() + 9.0;
        let bar_w = (cover_rect.width() - 18.0).max(12.0);
        for (idx, frac) in [0.72_f32, 0.92, 0.56].iter().enumerate() {
            let y = cover_rect.top() + 18.0 + idx as f32 * 9.0;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(Pos2::new(bar_x, y), Vec2::new(bar_w * frac, 3.0)),
                CornerRadius::same(1),
                theme::BORDER_HOVER,
            );
        }
    }
    ui.painter().rect_stroke(
        cover_rect,
        radius,
        Stroke::new(1.0_f32, Color32::from_white_alpha(26)),
        StrokeKind::Inside,
    );
}

fn book_card_inner(
    ui: &mut Ui,
    book: &lore_core::Book,
    selected: bool,
    lang: lore_core::UiLanguage,
    active_progress: Option<f32>,
    show_menu: bool,
    cover: Option<&egui::TextureHandle>,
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
        theme::reset_directional(ui.ctx(), response.id.with("hover"), false);
        theme::reset_directional(ui.ctx(), response.id.with("press"), false);
        (0.0, 0.0)
    } else {
        (
            theme::animate_directional(
                ui.ctx(),
                response.id.with("hover"),
                response.hovered(),
                theme::T_HOVER,
                theme::ease_out_css,
            ),
            theme::animate_directional(
                ui.ctx(),
                response.id.with("press"),
                response.is_pointer_button_down_on(),
                theme::T_PRESS,
                theme::ease_out_css,
            ),
        )
    };
    let select_t = theme::animate_directional(
        ui.ctx(),
        response.id.with("select"),
        selected,
        0.14,
        theme::ease_out_css,
    );

    let hover_bg = theme::lerp_color(theme::PANEL, theme::PANEL_ELEVATED, hover_t);
    let pressed_bg = theme::lerp_color(hover_bg, theme::BUTTON_BG, prs_t);
    let bg = theme::lerp_color(pressed_bg, theme::ACCENT_FAINT, select_t);
    let hover_border = theme::lerp_color(theme::BORDER, theme::BORDER_HOVER, hover_t);
    // Keep press feedback neutral (#474747) — no blue outline flash on click.
    let pressed_border = theme::lerp_color(hover_border, theme::BORDER_HOVER, prs_t);
    let border = theme::lerp_color(pressed_border, theme::ACCENT, select_t);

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

    // Framed portrait PDF cover thumbnail matching FolioScan's Books cards.
    let cover_w = 56.0_f32;
    let cover_h = 78.0_f32;
    let cover_rect = egui::Rect::from_min_size(Pos2::new(left, top), Vec2::new(cover_w, cover_h));
    paint_book_cover(ui, cover_rect, cover);

    let content_left = cover_rect.right() + 14.0;
    let body_width = (rect.right() - pad_x - content_left).max(60.0);

    // Top row: format badge on the left, tinted dot status pill on the right.
    let format_label = format_badge_label(&book.source_file);
    let badge_galley = ui.painter().layout_no_wrap(
        format_label,
        FontId::new(theme::FONT_MICRO, theme::medium_family()),
        theme::TEXT_MUTED,
    );
    let badge_rect = egui::Rect::from_min_size(
        Pos2::new(content_left, top),
        Vec2::new(badge_galley.size().x + theme::TAG_PAD_X * 2.0, theme::TAG_H),
    );
    ui.painter().rect_filled(
        badge_rect,
        CornerRadius::same(theme::RADIUS_SM),
        theme::BUTTON_BG,
    );
    ui.painter().galley(
        Pos2::new(
            badge_rect.left() + theme::TAG_PAD_X,
            badge_rect.center().y - badge_galley.size().y * 0.5,
        ),
        badge_galley,
        theme::TEXT_SECONDARY,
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
    let pill_w = status_galley.size().x + theme::TAG_PAD_X * 2.0 + 12.0;
    let pill_rect = egui::Rect::from_min_size(
        Pos2::new(rect.right() - pad_x - pill_w, top),
        Vec2::new(pill_w, theme::TAG_H),
    );
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(theme::RADIUS_SM), status_bg);
    ui.painter().circle_filled(
        Pos2::new(
            pill_rect.left() + theme::TAG_PAD_X + 3.0,
            pill_rect.center().y,
        ),
        3.0,
        status_fg,
    );
    ui.painter().galley(
        Pos2::new(
            pill_rect.left() + theme::TAG_PAD_X + 12.0,
            pill_rect.center().y - status_galley.size().y * 0.5,
        ),
        status_galley,
        status_fg,
    );

    // Body: SemiBold 1-2 line title + quiet full-word stats directly underneath.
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
    let title_top = top + theme::TAG_H + 8.0;
    let title_h = title_galley.size().y;
    ui.painter().galley(
        Pos2::new(content_left, title_top),
        title_galley,
        theme::TEXT,
    );

    let stats = format_book_stats(lang, book.page_count, book.chunk_count, book.figure_count);
    let stats_galley = ui.painter().layout_no_wrap(
        truncate_to_width(&stats, body_width, theme::FONT_CAPTION),
        FontId::proportional(theme::FONT_CAPTION),
        theme::TEXT_MUTED,
    );
    let stats_y = title_top + title_h + 5.0;
    ui.painter().galley(
        Pos2::new(content_left, stats_y),
        stats_galley,
        theme::TEXT_MUTED,
    );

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
    let tag_y = footer_bottom - theme::TAG_H;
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
        let pill_w = galley.size().x + theme::TAG_PAD_X * 2.0;
        if tag_x + pill_w > tag_limit {
            break;
        }
        let pill_rect =
            egui::Rect::from_min_size(Pos2::new(tag_x, tag_y), Vec2::new(pill_w, theme::TAG_H));
        ui.painter().rect_filled(
            pill_rect,
            CornerRadius::same(theme::RADIUS_SM),
            theme::BUTTON_BG,
        );
        ui.painter().galley(
            Pos2::new(
                pill_rect.left() + theme::TAG_PAD_X,
                pill_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            theme::TEXT_SECONDARY,
        );
        tag_x = pill_rect.right() + 6.0;
    }

    if let Some(progress) = active_progress {
        let track = egui::Rect::from_min_size(
            Pos2::new(left, rect.bottom() - 12.0),
            Vec2::new((rect.width() - pad_x * 2.0).max(60.0), 4.0),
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

    let mut action = BookCardAction::None;
    let mut blocked_click = false;
    if show_menu {
        let dots_size = Vec2::new(26.0, 26.0);
        let dots_rect = egui::Rect::from_min_size(
            Pos2::new(
                rect.right() - pad_x + 4.0 - dots_size.x,
                tag_y + theme::TAG_H * 0.5 - dots_size.y * 0.5,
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
            ui.painter()
                .circle_filled(Pos2::new(cx + dx, cy), 1.4, dot_color);
        }
        egui::Popup::menu(&dots_resp)
            .id(popup_id)
            .gap(4.0)
            .frame(suite_popup_frame())
            .show(|ui| {
                ui.set_min_width(184.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                let menu_row = |ui: &mut Ui, label: &str, danger: bool| -> bool {
                    let w = ui.available_width().max(176.0);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
                    if ui.is_rect_visible(rect) {
                        if resp.hovered() {
                            let bg = if danger {
                                theme::tint(theme::RED, 0x24)
                            } else {
                                theme::BUTTON_BG_HOVER
                            };
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(theme::RADIUS_SM),
                                bg,
                            );
                        }
                        let fg = if danger { theme::RED } else { theme::TEXT };
                        let galley = ui.painter().layout_no_wrap(
                            label.to_string(),
                            FontId::new(theme::FONT_SMALL, theme::medium_family()),
                            fg,
                        );
                        ui.painter().galley(
                            Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5),
                            galley,
                            fg,
                        );
                    }
                    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                };
                if menu_row(ui, crate::i18n::t(lang, "Öffnen", "Open"), false) {
                    action = BookCardAction::Open;
                    ui.close();
                }
                if menu_row(
                    ui,
                    crate::i18n::t(lang, "Ordner öffnen", "Open folder"),
                    false,
                ) {
                    action = BookCardAction::OpenFolder;
                    ui.close();
                }
                if menu_row(
                    ui,
                    crate::i18n::t(lang, "Neu extrahieren", "Re-extract"),
                    false,
                ) {
                    action = BookCardAction::Reextract;
                    ui.close();
                }
                if menu_row(
                    ui,
                    crate::i18n::t(lang, "Für KI exportieren", "Export for AI"),
                    false,
                ) {
                    action = BookCardAction::Export;
                    ui.close();
                }
                ui.add_space(2.0);
                let div_y = ui.cursor().top() + 1.0;
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    div_y,
                    Stroke::new(1.0_f32, theme::BORDER),
                );
                ui.add_space(5.0);
                if menu_row(ui, crate::i18n::t(lang, "Löschen…", "Delete…"), true) {
                    action = BookCardAction::Delete;
                    ui.close();
                }
            });
        blocked_click = dots_resp.hovered()
            || dots_resp.clicked()
            || popup_open
            || action != BookCardAction::None;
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

/// Comfortable Charcoal Studio single-line text input with recessed slate well,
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
            // Clean 3-spine shelf icon balanced to match Search & Review strokes.
            let lib_stroke = Stroke::new((sw * 0.88).max(1.15), color);
            for (dx, top, rot) in [(-6.5, -6.6, 0.0), (-2.0, -7.0, 0.0), (2.2, -5.8, 1.6)] {
                painter.add(egui::Shape::line(
                    vec![
                        p(dx, top),
                        p(dx + 3.0, top),
                        p(dx + 3.0 + rot, 5.8),
                        p(dx + rot, 5.8),
                        p(dx, top),
                    ],
                    lib_stroke,
                ));
            }
            painter.line_segment([p(-8.4, 7.6), p(8.4, 7.6)], lib_stroke);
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
            // Exact Lucide `settings` icon (viewBox="0 0 24 24", stroke-width="1.9", 16x16px)
            // matching FolioScan, FilmLogPro, and TeacherPro.
            const LUCIDE_SETTINGS: &[(f32, f32)] = &[
                (0.22, -10.00),
                (-0.22, -10.00),
                (-0.99, -9.85),
                (-1.63, -9.41),
                (-2.07, -8.77),
                (-2.22, -8.00),
                (-2.22, -7.82),
                (-2.29, -7.30),
                (-2.49, -6.82),
                (-2.81, -6.41),
                (-3.22, -6.09),
                (-3.65, -5.84),
                (-4.13, -5.64),
                (-4.65, -5.57),
                (-5.17, -5.64),
                (-5.65, -5.84),
                (-5.80, -5.92),
                (-6.54, -6.17),
                (-7.32, -6.12),
                (-8.02, -5.78),
                (-8.53, -5.19),
                (-8.75, -4.81),
                (-9.00, -4.07),
                (-8.95, -3.29),
                (-8.61, -2.59),
                (-8.02, -2.08),
                (-7.87, -1.98),
                (-7.46, -1.66),
                (-7.14, -1.25),
                (-6.94, -0.77),
                (-6.87, -0.26),
                (-6.87, 0.25),
                (-6.94, 0.77),
                (-7.14, 1.25),
                (-7.45, 1.67),
                (-7.87, 1.99),
                (-8.02, 2.08),
                (-8.61, 2.59),
                (-8.95, 3.29),
                (-9.00, 4.07),
                (-8.75, 4.81),
                (-8.53, 5.19),
                (-8.02, 5.78),
                (-7.32, 6.12),
                (-6.54, 6.17),
                (-5.80, 5.92),
                (-5.65, 5.84),
                (-5.17, 5.64),
                (-4.65, 5.57),
                (-4.13, 5.64),
                (-3.65, 5.84),
                (-3.22, 6.09),
                (-2.81, 6.41),
                (-2.49, 6.82),
                (-2.29, 7.30),
                (-2.22, 7.82),
                (-2.22, 8.00),
                (-2.07, 8.77),
                (-1.63, 9.41),
                (-0.99, 9.85),
                (-0.22, 10.00),
                (0.22, 10.00),
                (0.99, 9.85),
                (1.63, 9.41),
                (2.07, 8.77),
                (2.22, 8.00),
                (2.22, 7.82),
                (2.29, 7.30),
                (2.49, 6.82),
                (2.81, 6.41),
                (3.22, 6.09),
                (3.65, 5.84),
                (4.13, 5.64),
                (4.65, 5.57),
                (5.17, 5.64),
                (5.65, 5.84),
                (5.80, 5.92),
                (6.54, 6.17),
                (7.32, 6.12),
                (8.02, 5.78),
                (8.53, 5.19),
                (8.75, 4.80),
                (9.00, 4.06),
                (8.95, 3.28),
                (8.61, 2.58),
                (8.02, 2.07),
                (7.87, 1.99),
                (7.45, 1.67),
                (7.14, 1.25),
                (6.94, 0.77),
                (6.87, 0.25),
                (6.87, -0.25),
                (6.94, -0.77),
                (7.14, -1.25),
                (7.45, -1.67),
                (7.87, -1.99),
                (8.02, -2.08),
                (8.61, -2.59),
                (8.95, -3.29),
                (9.00, -4.07),
                (8.75, -4.81),
                (8.53, -5.19),
                (8.02, -5.78),
                (7.32, -6.12),
                (6.54, -6.17),
                (5.80, -5.92),
                (5.65, -5.84),
                (5.17, -5.64),
                (4.65, -5.57),
                (4.13, -5.64),
                (3.65, -5.84),
                (3.22, -6.09),
                (2.81, -6.41),
                (2.49, -6.82),
                (2.29, -7.30),
                (2.22, -7.82),
                (2.22, -8.00),
                (2.07, -8.77),
                (1.63, -9.41),
                (0.99, -9.85),
            ];
            let ls = (16.0_f32 / 24.0_f32) * (s / 0.92_f32);
            let cog_stroke = Stroke::new(1.9_f32 * ls, color);
            let pts: Vec<Pos2> = LUCIDE_SETTINGS
                .iter()
                .map(|&(x, y)| Pos2::new(center.x + x * ls, center.y + y * ls))
                .collect();
            painter.add(egui::Shape::closed_line(pts, cog_stroke));
            painter.circle_stroke(center, 3.0_f32 * ls, cog_stroke);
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
        color: Color32::from_rgb(0x7d, 0xd3, 0xfc),
        background: theme::tint(theme::ACCENT, 0x29),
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
