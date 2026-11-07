use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

// Palette lifted from TeacherPro so the two apps read as siblings.
pub const BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
pub const BG_APP: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
pub const PANEL: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub const PANEL_ELEVATED: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);

pub const TEXT: Color32 = Color32::from_rgb(0xf3, 0xf4, 0xf6);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9c, 0xa3, 0xaf);
pub const TEXT_SOFT: Color32 = Color32::from_rgb(0x8b, 0x95, 0xa5);

pub const ACCENT: Color32 = Color32::from_rgb(0x2d, 0x86, 0xa5);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x34, 0x97, 0xb8);
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(7, 22, 27, 0x2a);
pub const ACCENT_FAINT: Color32 = Color32::from_rgba_premultiplied(3, 10, 12, 0x12);

pub const GREEN: Color32 = Color32::from_rgb(0x22, 0xc5, 0x5e);
pub const RED: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const PURPLE: Color32 = Color32::from_rgb(0x8b, 0x5c, 0xf6);

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/InterVariable.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".to_owned());
    ctx.set_fonts(fonts);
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
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);

    let widget = |fill: Color32, stroke: Color32, fg: Color32| egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, stroke),
        fg_stroke: Stroke::new(1.0, fg),
        corner_radius: CornerRadius::same(8),
        expansion: 0.0,
    };

    visuals.widgets.noninteractive = widget(PANEL, BORDER, TEXT_MUTED);
    visuals.widgets.inactive = widget(PANEL_ELEVATED, BORDER, TEXT);
    visuals.widgets.hovered = widget(Color32::from_rgb(0x2c, 0x2c, 0x2c), BORDER_SOFT, TEXT);
    visuals.widgets.active = widget(ACCENT, ACCENT_HOVER, Color32::WHITE);
    visuals.widgets.open = widget(PANEL_ELEVATED, BORDER_SOFT, TEXT);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size = egui::vec2(0.0, 26.0);

    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(19.0, FontFamily::Proportional),
    );

    ctx.set_style(style);
}
