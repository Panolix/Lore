use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

// Refined Charcoal Studio — exact suite parity with TeacherPro v4 & FolioScan.
// One neutral ramp, one accent. Colour is reserved for state: accent means
// "this is interactive or current", green/amber/red mean status, nothing else.
pub const BG: Color32 = Color32::from_rgb(20, 20, 20); // #141414
pub const BG_APP: Color32 = Color32::from_rgb(16, 16, 16); // #101010
pub const PANEL: Color32 = Color32::from_rgb(26, 26, 26); // #1a1a1a
pub const PANEL_ELEVATED: Color32 = Color32::from_rgb(33, 33, 33); // #212121
pub const BORDER: Color32 = Color32::from_rgb(40, 40, 40); // #282828
pub const BORDER_SOFT: Color32 = Color32::from_rgb(53, 53, 53); // #353535
pub const BORDER_HOVER: Color32 = Color32::from_rgb(71, 71, 71); // #474747
pub const INPUT_BORDER: Color32 = Color32::from_rgb(99, 99, 99); // #636363 (3.05:1 WCAG 1.4.11)
pub const INPUT_BORDER_HOVER: Color32 = Color32::from_rgb(122, 122, 122); // #7a7a7a

pub const TEXT: Color32 = Color32::from_rgb(245, 245, 245); // #f5f5f5
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(217, 217, 217); // #d9d9d9
pub const TEXT_MUTED: Color32 = Color32::from_rgb(179, 179, 179); // #b3b3b3
pub const TEXT_SOFT: Color32 = Color32::from_rgb(148, 148, 148); // #949494
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(4, 5, 6, 165);

pub const ACCENT: Color32 = Color32::from_rgb(56, 174, 230); // #38aee6
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(86, 190, 238); // #56beee (TeacherPro v4 parity)
/// Darker accent for the pressed/focused widget fill, so white text on it
/// still meets 4.5:1. Strong text in egui inherits the active widget colour,
/// so active.fg must stay light.
pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(14, 116, 164);
/// Selected rows and quiet accent washes.
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_unmultiplied_const(56, 174, 230, 0x34);
pub const ACCENT_FAINT: Color32 = Color32::from_rgba_unmultiplied_const(56, 174, 230, 0x1a);
/// Text on a filled accent or danger button. Accent and red are light enough
/// that white would fail the 4.5:1 contrast requirement at button sizes.
pub const ON_ACCENT: Color32 = Color32::from_rgb(6, 19, 28);

pub const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
pub const RED: Color32 = Color32::from_rgb(248, 113, 113);
pub const PURPLE: Color32 = Color32::from_rgb(0xa7, 0x8b, 0xfa); // #a78bfa (TeacherPro v4 parity)

// Controls sit on PANEL, so they need a lift rather than an outline. Borders
// are reserved for structure (panes, dividers) and focus rings.
pub const BUTTON_BG: Color32 = Color32::from_rgb(38, 38, 38); // #262626
pub const BUTTON_BG_HOVER: Color32 = Color32::from_rgb(44, 44, 44); // #2c2c2c

// A compact desktop scale. Body is 14 px at 100% zoom; 11.5 px is reserved
// for uppercase labels, status and page markers, never running prose.
pub const FONT_DISPLAY: f32 = 26.0;
pub const FONT_TITLE: f32 = 20.0;
pub const FONT_H2: f32 = 16.0;
pub const FONT_BODY: f32 = 14.0;
pub const FONT_SMALL: f32 = 13.0;
pub const FONT_CAPTION: f32 = 13.0;
/// Labels only: uppercase, tracked, never running prose. Anything a person
/// must read at a glance uses CAPTION or larger.
pub const FONT_MICRO: f32 = 13.0;

// Uppercase section labels match TeacherPro .tp-section-title (12px, 0.08em tracking).
pub const TRACKING: f32 = 0.96;

/// A 4-point spacing grid. Use the names, not raw numbers.
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
#[allow(dead_code)]
pub const SPACE_XXL: f32 = 32.0;

/// Long-form text never spans the whole window. 68 characters at body size.
pub const MEASURE: f32 = 720.0;
/// Centred page column on wide displays (reading, forms, settings).
pub const CONTENT_MAX: f32 = 1080.0;
/// Wider workspace column for grids and side-by-side split panes.
pub const CONTENT_WIDE: f32 = 1280.0;
/// Canonical modal width tiers so every dialog shares balanced proportions.
pub const DIALOG_COMPACT: f32 = 420.0;
pub const DIALOG_FORM: f32 = 520.0;
pub const DIALOG_WIDE: f32 = 560.0;

/// Two radii: controls and surfaces. Anything larger than LARGE is a window.
pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 14;

/// Unified Option C tag & compact button geometry (suite parity).
pub const TAG_H: f32 = 24.0;
pub const TAG_PAD_X: f32 = 9.0;
pub const BTN_H: f32 = 28.0;
pub const BTN_PAD_X: f32 = 12.0;

/// FolioScan-parity motion tokens (all hover/press/toggle animations use
/// directional curves that restart ease-out on both enter and leave).
pub const T_CONTROL: f32 = 0.20;
pub const T_HOVER: f32 = 0.10;
pub const T_PRESS: f32 = 0.09;
pub const T_COMBO: f32 = 0.12;
pub const T_COMBO_COLOR: f32 = 0.09;
pub const T_COMBO_OPTION: f32 = 0.06;
pub const PRESS_DELTA: f32 = 0.020; // scale 0.98 (GPU-locked uniform press)

/// A translucent tint of `color`, used for status backgrounds.
pub fn tint(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// Smoothly interpolate between two sRGB colours for hover/selection motion.
pub fn lerp_color(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    let mix = |a: u8, b: u8| -> u8 { ((a as f32) + ((b as f32) - (a as f32)) * t).round() as u8 };
    // `Color32` stores premultiplied RGBA; interpolating directly in
    // premultiplied space avoids double-premultiplying translucent colours
    // into dark flashes mid-animation.
    Color32::from_rgba_premultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

fn cubic_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x <= 0.0 || x >= 1.0 {
        return x;
    }
    let bezier = |u: f32, p1: f32, p2: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        if bezier(mid, x1, x2) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier(0.5 * (lo + hi), y1, y2)
}

/// Standard CSS `ease-out` (`cubic-bezier(0.0, 0.0, 0.58, 1.0)`), matching FolioScan.
pub fn ease_out_css(t: f32) -> f32 {
    cubic_bezier(t, 0.0, 0.0, 0.58, 1.0)
}

/// Smooth 200ms toggle curve matching CSS `cubic-bezier(0.2, 0.0, 0.0, 1.0)`.
pub fn ease_out_smooth(t: f32) -> f32 {
    cubic_bezier(t, 0.2, 0.0, 0.0, 1.0)
}

#[derive(Clone, Copy)]
struct DirectionalAnim {
    target: bool,
    start_val: f32,
    start_time: f64,
    current_val: f32,
    generation: u64,
}

fn anim_gen_id() -> egui::Id {
    egui::Id::new("lore-directional-anim-gen")
}

/// Invalidate all active directional transitions (paired with `ctx.clear_animations()`
/// on route switches so leaving a screen never replays a stale hover or press).
pub fn clear_animations(ctx: &egui::Context) {
    ctx.clear_animations();
    ctx.data_mut(|d| {
        let id = anim_gen_id();
        let next = d.get_temp::<u64>(id).unwrap_or(0).wrapping_add(1);
        d.insert_temp(id, next);
    });
}

/// Immediately snap a single directional transition to `value`.
pub fn reset_directional(ctx: &egui::Context, id: egui::Id, value: bool) {
    let now = ctx.input(|i| i.time);
    let generation = ctx.data(|d| d.get_temp::<u64>(anim_gen_id()).unwrap_or(0));
    let v = if value { 1.0 } else { 0.0 };
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            DirectionalAnim {
                target: value,
                start_val: v,
                start_time: now,
                current_val: v,
                generation,
            },
        );
    });
}

/// CSS-style directional boolean transition: whenever `target` flips, restarts
/// `easing` from the current value so BOTH enter and leave ease out immediately
/// (unlike `ease_out(ctx.animate_bool_with_time(...))`, which reverses into ease-in
/// on hover-out and feels sticky).
pub fn animate_directional(
    ctx: &egui::Context,
    id: egui::Id,
    target: bool,
    duration: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    let now = ctx.input(|i| i.time);
    let generation = ctx.data(|d| d.get_temp::<u64>(anim_gen_id()).unwrap_or(0));
    let end_val = if target { 1.0 } else { 0.0 };

    if duration <= 0.0 {
        reset_directional(ctx, id, target);
        return end_val;
    }

    let (val, animating) = ctx.data_mut(|d| {
        let mut state = match d.get_temp::<DirectionalAnim>(id) {
            Some(prev) if prev.generation == generation => prev,
            _ => {
                let fresh = DirectionalAnim {
                    target,
                    start_val: end_val,
                    start_time: now,
                    current_val: end_val,
                    generation,
                };
                d.insert_temp(id, fresh);
                return (end_val, false);
            }
        };

        if state.target != target {
            state.target = target;
            state.start_val = state.current_val;
            state.start_time = now;
        }

        let elapsed = (now - state.start_time).max(0.0) as f32;
        if elapsed >= duration {
            state.current_val = end_val;
            d.insert_temp(id, state);
            (end_val, false)
        } else {
            let p = easing(elapsed / duration);
            let next = state.start_val + (end_val - state.start_val) * p;
            state.current_val = next;
            d.insert_temp(id, state);
            (next, true)
        }
    });

    if animating {
        ctx.request_repaint();
    }
    val
}

use std::sync::atomic::{AtomicBool, Ordering};

static CUSTOM_WEIGHTS_READY: AtomicBool = AtomicBool::new(false);
const MEDIUM_FAMILY_NAME: &str = "inter-medium";
const SEMIBOLD_FAMILY_NAME: &str = "inter-semibold";

pub fn medium_family() -> FontFamily {
    if CUSTOM_WEIGHTS_READY.load(Ordering::Relaxed) {
        FontFamily::Name(MEDIUM_FAMILY_NAME.into())
    } else {
        FontFamily::Proportional
    }
}

pub fn semibold_family() -> FontFamily {
    if CUSTOM_WEIGHTS_READY.load(Ordering::Relaxed) {
        FontFamily::Name(SEMIBOLD_FAMILY_NAME.into())
    } else {
        FontFamily::Proportional
    }
}

pub fn medium_text(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(FontId::new(size, medium_family()))
}

pub fn semibold_text(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(FontId::new(size, semibold_family()))
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Inter for everything proportional; it is legible at small sizes and has
    // tabular figures, which keeps table columns aligned. Static Medium (500)
    // and SemiBold (600) instances give egui real typographic weight hierarchy.
    fonts.font_data.insert(
        "inter".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/InterVariable.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-medium".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/InterMedium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-semibold".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/InterSemiBold.ttf"
        ))),
    );

    let fallback_tail = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
        family.insert(0, "inter".to_owned());
    }
    let mut medium_chain = vec!["inter-medium".to_owned(), "inter".to_owned()];
    medium_chain.extend(fallback_tail.clone());
    fonts
        .families
        .insert(FontFamily::Name(MEDIUM_FAMILY_NAME.into()), medium_chain);

    let mut semibold_chain = vec!["inter-semibold".to_owned(), "inter".to_owned()];
    semibold_chain.extend(fallback_tail);
    fonts.families.insert(
        FontFamily::Name(SEMIBOLD_FAMILY_NAME.into()),
        semibold_chain,
    );

    if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
        // Keep the bundled monospace for code, but fall back to Inter for prose.
        family.push("inter".to_owned());
    }

    CUSTOM_WEIGHTS_READY.store(true, Ordering::Relaxed);
    ctx.set_fonts(fonts);
}

/// User-controlled UI scale. Applied with the context zoom so every widget,
/// including custom-painted ones, scales consistently.
pub fn apply_scale(ctx: &egui::Context, scale: f32) {
    ctx.set_zoom_factor(scale.clamp(0.85, 1.6));
}

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();

    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    // Match TeacherPro .tp-input (#262626 elevated fill on #1a1a1a cards).
    visuals.extreme_bg_color = BUTTON_BG;
    visuals.faint_bg_color = PANEL;
    visuals.override_text_color = Some(TEXT);

    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.5_f32, ACCENT);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_MD);

    let widget = |fill: Color32, stroke: Color32, fg: Color32| egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0_f32, stroke),
        fg_stroke: Stroke::new(1.0_f32, fg),
        corner_radius: CornerRadius::same(RADIUS_SM),
        expansion: 0.0,
    };

    // Keep the structural hairline stroke visible: egui paints separators,
    // markdown rules and collapsing-indent guides from this colour.
    visuals.widgets.noninteractive = widget(Color32::TRANSPARENT, BORDER, TEXT_MUTED);
    visuals.widgets.inactive = widget(BUTTON_BG, BORDER_SOFT, TEXT);
    visuals.widgets.inactive.weak_bg_fill = BUTTON_BG;
    visuals.widgets.hovered = egui::style::WidgetVisuals {
        expansion: 0.0,
        ..widget(BUTTON_BG_HOVER, BORDER_HOVER, TEXT)
    };
    visuals.widgets.hovered.weak_bg_fill = BUTTON_BG_HOVER;
    visuals.widgets.active = widget(ACCENT_ACTIVE, ACCENT_ACTIVE, TEXT);
    visuals.widgets.open = widget(BUTTON_BG_HOVER, BORDER_HOVER, TEXT);
    visuals.hyperlink_color = ACCENT_HOVER;

    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(SPACE_SM, SPACE_SM);
    style.spacing.button_padding = egui::vec2(BTN_PAD_X, 5.0);
    style.spacing.interact_size = egui::vec2(28.0, 28.0);
    style.spacing.slider_width = 150.0;
    style.spacing.menu_margin = egui::Margin::same(SPACE_SM as i8);
    style.spacing.window_margin = egui::Margin::same(SPACE_LG as i8);
    // Scrollbars overlay their content and stay hidden until hovered/scrolled,
    // matching the suite's overlay-scroll web apps instead of drawing static
    // bars beside every list and reading pane.
    style.spacing.scroll.foreground_color = false;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(FONT_TITLE, semibold_family()),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(FONT_BODY, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Button, FontId::new(FONT_SMALL, medium_family()));
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(FONT_CAPTION, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(FONT_CAPTION, FontFamily::Monospace),
    );

    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_does_not_double_premultiply_translucent_colors() {
        let base = tint(ACCENT, 0x29);
        let brighter = tint(base, 0x3d);
        assert!(brighter.r() > base.r());
        assert!(brighter.g() > base.g());
        assert!(brighter.b() > base.b());
        assert_eq!(brighter.a(), 0x3d);
    }

    #[test]
    fn lerp_color_stays_monotonic_for_translucent_colors() {
        let from = tint(ACCENT, 0x29);
        let to = tint(ACCENT, 0x3b);
        let mid = lerp_color(from, to, 0.5);
        assert!(mid.r() >= from.r() && mid.r() <= to.r());
        assert!(mid.g() >= from.g() && mid.g() <= to.g());
        assert!(mid.b() >= from.b() && mid.b() <= to.b());
        assert!(mid.a() >= from.a() && mid.a() <= to.a());
    }

    #[test]
    fn animate_directional_eases_out_on_both_enter_and_leave() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("test-directional-hover");
        let step = |time: f64, target: bool| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut val = 0.0;
            let _ = ctx.run(input, |ctx| {
                val = animate_directional(ctx, id, target, T_HOVER, ease_out_css);
            });
            val
        };

        // First seen settled at false.
        assert_eq!(step(0.0, false), 0.0);
        // Hover in: half-way through 100ms ease-out should be well past 0.5.
        assert_eq!(step(0.01, true), 0.0);
        let in_mid = step(0.06, true);
        assert!(in_mid > 0.65, "expected fast hover-in, got {in_mid}");
        assert_eq!(step(0.11, true), 1.0);

        // Hover out: half-way through 100ms ease-out should have dropped below 0.35
        // (no sticky plateau like reversed ease-out).
        assert_eq!(step(0.20, false), 1.0);
        let out_mid = step(0.25, false);
        assert!(out_mid < 0.35, "expected fast hover-out, got {out_mid}");
        assert_eq!(step(0.30, false), 0.0);
    }
}
