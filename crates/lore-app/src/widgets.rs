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
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(theme::FONT_MICRO);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 18.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

/// A full-width navigation or filter row with an optional count.
pub fn nav_row(ui: &mut Ui, label: &str, count: usize, selected: bool) -> bool {
    filter_row(ui, label, None, count, selected)
}

/// A filter row with an optional subtitle, used by the Library panes.
pub fn filter_row(
    ui: &mut Ui,
    label: &str,
    subtitle: Option<&str>,
    count: usize,
    selected: bool,
) -> bool {
    let response = egui::Frame::new()
        .fill(if selected {
            theme::ACCENT_SOFT
        } else {
            Color32::TRANSPARENT
        })
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(label)
                            .size(theme::FONT_SMALL)
                            .color(if selected {
                                theme::TEXT
                            } else {
                                theme::TEXT_MUTED
                            }),
                    );
                    if let Some(subtitle) = subtitle {
                        ui.label(
                            RichText::new(subtitle)
                                .size(theme::FONT_MICRO)
                                .color(theme::TEXT_SOFT),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(count.to_string())
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                });
            });
        })
        .response;
    response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn rail_button(ui: &mut Ui, icon: Icon, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());

    let bg = if selected {
        theme::ACCENT_SOFT
    } else if response.hovered() {
        theme::PANEL_ELEVATED
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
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
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(2.0_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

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
        .inner_margin(egui::Margin::same(12))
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
        .corner_radius(theme::RADIUS_MD)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(140.0);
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
    let size = Vec2::new(galley.size().x + 18.0, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    if selected {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            theme::ACCENT_SOFT,
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), theme::PANEL);
    }

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_SM),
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
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::click());

    if !ui.is_rect_visible(rect) {
        return response;
    }

    let bg = if selected {
        theme::ACCENT_SOFT
    } else if response.hovered() {
        theme::PANEL
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    }

    if selected {
        let bar = egui::Rect::from_min_size(
            Pos2::new(rect.left() + 1.0, rect.center().y - 10.0),
            Vec2::new(2.0, 20.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), theme::ACCENT);
    }

    let cover = egui::Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, rect.center().y - 15.0),
        Vec2::splat(30.0),
    );
    ui.painter().rect_filled(
        cover,
        CornerRadius::same(theme::RADIUS_SM),
        theme::PANEL_ELEVATED,
    );
    ui.painter().rect_stroke(
        cover,
        CornerRadius::same(theme::RADIUS_SM),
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
        FontId::proportional(theme::FONT_H2),
        if selected {
            theme::ACCENT
        } else {
            theme::TEXT_MUTED
        },
    );

    ui.painter().text(
        Pos2::new(rect.left() + 50.0, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        truncate(&book.title, 34),
        FontId::proportional(theme::FONT_BODY),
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
        Pos2::new(rect.left() + 50.0, rect.center().y + 8.0),
        Align2::LEFT_CENTER,
        truncate(&meta, 34),
        FontId::proportional(theme::FONT_CAPTION),
        theme::TEXT_MUTED,
    );

    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, book.title.as_str())
    });

    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(2.0_f32, theme::ACCENT_HOVER),
            StrokeKind::Inside,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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
