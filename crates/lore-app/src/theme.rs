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
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(8, 26, 33, 0x30);
pub const ACCENT_FAINT: Color32 = Color32::from_rgba_premultiplied(4, 13, 16, 0x18);

pub const GREEN: Color32 = Color32::from_rgb(0x34, 0xd3, 0x77);
pub const AMBER: Color32 = Color32::from_rgb(0xf5, 0xad, 0x2e);
pub const RED: Color32 = Color32::from_rgb(0xf2, 0x5c, 0x5c);
pub const PURPLE: Color32 = Color32::from_rgb(0xa1, 0x7a, 0xfa);
pub const BLUE: Color32 = Color32::from_rgb(0x74, 0xb3, 0xff);

// Typography scale. Everything in the UI should come from here.
pub const FONT_DISPLAY: f32 = 28.0;
pub const FONT_TITLE: f32 = 21.0;
pub const FONT_H2: f32 = 16.5;
pub const FONT_BODY: f32 = 14.0;
pub const FONT_SMALL: f32 = 12.5;
pub const FONT_CAPTION: f32 = 11.5;
pub const FONT_MICRO: f32 = 10.5;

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
    ctx.set_zoom_factor(scale.clamp(0.9, 1.6));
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
    visuals.window_corner_radius = CornerRadius::same(13);
    visuals.menu_corner_radius = CornerRadius::same(11);

    let widget = |fill: Color32, stroke: Color32, fg: Color32| egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0_f32, stroke),
        fg_stroke: Stroke::new(1.0_f32, fg),
        corner_radius: CornerRadius::same(9),
        expansion: 0.0,
    };

    visuals.widgets.noninteractive = widget(PANEL, BORDER, TEXT_MUTED);
    visuals.widgets.inactive = widget(PANEL_ELEVATED, BORDER, TEXT);
    visuals.widgets.hovered = widget(Color32::from_rgb(0x2f, 0x2f, 0x2f), BORDER_SOFT, TEXT);
    visuals.widgets.active = widget(ACCENT, ACCENT_HOVER, Color32::WHITE);
    visuals.widgets.open = widget(PANEL_ELEVATED, BORDER_SOFT, TEXT);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);
    style.spacing.interact_size = egui::vec2(0.0, 32.0);
    style.spacing.slider_width = 180.0;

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
        FontId::new(13.5, FontFamily::Proportional),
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
