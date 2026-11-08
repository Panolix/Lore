use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

// Palette lifted from TeacherPro so the two apps read as siblings.
pub const BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
pub const BG_APP: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
pub const PANEL: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub const PANEL_ELEVATED: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(0x3d, 0x3d, 0x3d);

pub const TEXT: Color32 = Color32::from_rgb(0xf4, 0xf5, 0xf7);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xa7, 0xae, 0xb9);
pub const TEXT_SOFT: Color32 = Color32::from_rgb(0x8f, 0x99, 0xa6);

pub const ACCENT: Color32 = Color32::from_rgb(0x3b, 0x9d, 0xbf);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x46, 0xae, 0xd1);
/// Darker accent for the pressed/focused widget fill, so white text on it
/// still meets 4.5:1. Strong text in egui inherits the active widget colour,
/// so active.fg must stay light.
pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(0x2a, 0x7f, 0x9b);
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(8, 26, 33, 0x30);
pub const ACCENT_FAINT: Color32 = Color32::from_rgba_premultiplied(4, 13, 16, 0x18);
/// Text on a filled accent or danger button. Accent and red are light enough
/// that white would fail the 4.5:1 contrast requirement at button sizes.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x08, 0x12, 0x16);

pub const GREEN: Color32 = Color32::from_rgb(0x34, 0xd3, 0x77);
pub const AMBER: Color32 = Color32::from_rgb(0xf5, 0xad, 0x2e);
pub const RED: Color32 = Color32::from_rgb(0xf2, 0x5c, 0x5c);
pub const PURPLE: Color32 = Color32::from_rgb(0xa1, 0x7a, 0xfa);

// Controls need a little more separation from the panel than cards do.
pub const BUTTON_BG: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
pub const BUTTON_BG_HOVER: Color32 = Color32::from_rgb(0x38, 0x38, 0x38);
pub const BUTTON_BORDER: Color32 = Color32::from_rgb(0x4a, 0x4a, 0x4a);
pub const BUTTON_BORDER_HOVER: Color32 = Color32::from_rgb(0x5e, 0x5e, 0x5e);

// Typography scale. Everything in the UI should come from here. 11.5 is the
// floor: smaller labels become hard to read on a 1x display even with the
// default 115% UI scale.
// Five compact sizes: display, title, section, body, meta.
pub const FONT_DISPLAY: f32 = 24.0;
pub const FONT_TITLE: f32 = 18.0;
pub const FONT_H2: f32 = 15.0;
pub const FONT_BODY: f32 = 13.0;
pub const FONT_SMALL: f32 = 11.5;
pub const FONT_CAPTION: f32 = 11.5;
pub const FONT_MICRO: f32 = 11.5;

/// Three corner-radius tokens: small controls, cards and large panels.
pub const RADIUS_SM: u8 = 8;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 13;

/// A translucent tint of `color`, used for status backgrounds.
pub fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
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
    visuals.extreme_bg_color = Color32::from_rgb(0x0d, 0x0d, 0x0d);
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

    visuals.widgets.noninteractive = widget(PANEL, BORDER, TEXT_MUTED);
    visuals.widgets.inactive = widget(BUTTON_BG, BUTTON_BORDER, TEXT);
    visuals.widgets.hovered = egui::style::WidgetVisuals {
        expansion: 1.0,
        ..widget(BUTTON_BG_HOVER, BUTTON_BORDER_HOVER, TEXT)
    };
    visuals.widgets.active = widget(ACCENT_ACTIVE, ACCENT_HOVER, TEXT);
    visuals.widgets.open = widget(BUTTON_BG, BORDER_SOFT, TEXT);
    visuals.hyperlink_color = ACCENT_HOVER;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.0);
    style.spacing.interact_size = egui::vec2(24.0, 28.0);
    style.spacing.slider_width = 150.0;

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
        FontId::new(FONT_SMALL, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(FONT_SMALL, FontFamily::Monospace),
    );

    ctx.set_style(style);
}
