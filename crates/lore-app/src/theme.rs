use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

// One neutral ramp, one accent. Colour is reserved for state: accent means
// "this is interactive or current", green/amber/red mean status, nothing else.
pub const BG: Color32 = Color32::from_rgb(0x0e, 0x0f, 0x10);
pub const BG_APP: Color32 = Color32::from_rgb(0x14, 0x15, 0x17);
pub const PANEL: Color32 = Color32::from_rgb(0x18, 0x19, 0x1c);
pub const PANEL_ELEVATED: Color32 = Color32::from_rgb(0x21, 0x23, 0x28);
pub const BORDER: Color32 = Color32::from_rgb(0x26, 0x28, 0x2c);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(0x33, 0x36, 0x3c);

pub const TEXT: Color32 = Color32::from_rgb(0xf5, 0xf6, 0xf7);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xa3, 0xa7, 0xae);
pub const TEXT_SOFT: Color32 = Color32::from_rgb(0x7c, 0x81, 0x88);
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(4, 5, 6, 165);

pub const ACCENT: Color32 = Color32::from_rgb(0x4a, 0xa3, 0xc4);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x6b, 0xbb, 0xd8);
/// Darker accent for the pressed/focused widget fill, so white text on it
/// still meets 4.5:1. Strong text in egui inherits the active widget colour,
/// so active.fg must stay light.
pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(0x2f, 0x7b, 0x96);
/// Selected rows and quiet accent washes.
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(20, 48, 58, 0x38);
pub const ACCENT_FAINT: Color32 = Color32::from_rgba_premultiplied(10, 26, 32, 0x1c);
/// Text on a filled accent or danger button. Accent and red are light enough
/// that white would fail the 4.5:1 contrast requirement at button sizes.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x07, 0x12, 0x16);

pub const GREEN: Color32 = Color32::from_rgb(0x4a, 0xc4, 0x7f);
pub const AMBER: Color32 = Color32::from_rgb(0xe0, 0xa3, 0x2e);
pub const RED: Color32 = Color32::from_rgb(0xe0, 0x6c, 0x6c);
pub const PURPLE: Color32 = Color32::from_rgb(0xa1, 0x8c, 0xe8);

// Controls sit on PANEL, so they need a lift rather than an outline. Borders
// are reserved for structure (panes, dividers) and focus rings.
pub const BUTTON_BG: Color32 = Color32::from_rgb(0x23, 0x25, 0x2a);
pub const BUTTON_BG_HOVER: Color32 = Color32::from_rgb(0x2c, 0x2f, 0x35);

// A compact desktop scale. Body is 14 px at 100% zoom; 11.5 px is reserved
// for uppercase labels, status and page markers, never running prose.
pub const FONT_DISPLAY: f32 = 26.0;
pub const FONT_TITLE: f32 = 20.0;
pub const FONT_H2: f32 = 15.5;
pub const FONT_BODY: f32 = 14.0;
pub const FONT_SMALL: f32 = 13.0;
pub const FONT_CAPTION: f32 = 12.5;
/// Labels only: uppercase, tracked, never running prose. Anything a person
/// must read at a glance uses CAPTION or larger.
pub const FONT_MICRO: f32 = 11.5;

// Uppercase labels need a little tracking to stop reading as shouted body text.
pub const TRACKING: f32 = 0.6;

/// A 4-point spacing grid. Use the names, not raw numbers.
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const SPACE_XXL: f32 = 32.0;

/// Long-form text never spans the whole window. 68 characters at body size.
pub const MEASURE: f32 = 720.0;
/// Centred page column on wide displays.
pub const CONTENT_MAX: f32 = 1080.0;
/// Canonical modal width tiers so every dialog shares balanced proportions.
pub const DIALOG_COMPACT: f32 = 420.0;
pub const DIALOG_FORM: f32 = 520.0;
pub const DIALOG_WIDE: f32 = 560.0;

/// Two radii: controls and surfaces. Anything larger than LARGE is a window.
pub const RADIUS_SM: u8 = 7;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 14;

/// A translucent tint of `color`, used for status backgrounds.
pub fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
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
    Color32::from_rgba_unmultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Inter for everything proportional; it is legible at small sizes and has
    // tabular figures, which keeps table columns aligned.
    fonts.font_data.insert(
        "inter".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/InterVariable.ttf"
        ))),
    );

    if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
        family.insert(0, "inter".to_owned());
    }
    if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
        // Keep the bundled monospace for code, but fall back to Inter for prose.
        family.push("inter".to_owned());
    }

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
    visuals.extreme_bg_color = Color32::from_rgb(0x0a, 0x0b, 0x0c);
    visuals.faint_bg_color = PANEL;
    visuals.override_text_color = Some(TEXT);

    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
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

    visuals.widgets.noninteractive = widget(Color32::TRANSPARENT, Color32::TRANSPARENT, TEXT_MUTED);
    visuals.widgets.inactive = widget(BUTTON_BG, BUTTON_BG, TEXT);
    visuals.widgets.hovered = egui::style::WidgetVisuals {
        expansion: 1.0,
        ..widget(BUTTON_BG_HOVER, BUTTON_BG_HOVER, TEXT)
    };
    visuals.widgets.active = widget(ACCENT_ACTIVE, ACCENT_ACTIVE, TEXT);
    visuals.widgets.open = widget(BUTTON_BG, BORDER_SOFT, TEXT);
    visuals.hyperlink_color = ACCENT_HOVER;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(SPACE_SM, SPACE_SM);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size = egui::vec2(28.0, 30.0);
    style.spacing.slider_width = 150.0;
    style.spacing.menu_margin = egui::Margin::same(SPACE_SM as i8);
    style.spacing.window_margin = egui::Margin::same(SPACE_LG as i8);
    // Scroll handles inherit the text colour by default, which draws a bright
    // white bar down the side of every list. Use the quiet surface colour.
    style.spacing.scroll.foreground_color = false;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = false;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(FONT_TITLE, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(FONT_BODY, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(FONT_SMALL, FontFamily::Proportional),
    );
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
