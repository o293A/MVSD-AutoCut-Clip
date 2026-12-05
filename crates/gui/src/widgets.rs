//! Cards, pill buttons and drawn icons.

use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, vec2,
};

use crate::theme::{AREA_RADIUS, CARD_RADIUS, Palette, bold, font};

/// A rounded card holding one block; returns the room under its title.
pub fn card(ui: &Ui, rect: Rect, title: &str, p: &Palette) -> Rect {
    ui.painter().rect(
        rect,
        CornerRadius::same(CARD_RADIUS),
        p.card,
        Stroke::new(1.0, p.outline),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.min + vec2(18.0, 20.0),
        Align2::LEFT_CENTER,
        title,
        bold(14.0),
        p.text,
    );
    Rect::from_min_max(rect.min + vec2(10.0, 38.0), rect.max - vec2(10.0, 10.0))
}

pub fn area(ui: &Ui, rect: Rect, p: &Palette) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(AREA_RADIUS), p.area);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Minimize,
    Maximize,
    Restore,
    Close,
    Sun,
    Moon,
    Scissors,
}

fn draw_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    icon: Icon,
    color: Color32,
    back: Color32,
) {
    let r = size / 2.0;
    let stroke = Stroke::new(1.5, color);
    let line = |a: Vec2, b: Vec2| {
        painter.line_segment([center + a, center + b], stroke);
    };
    match icon {
        Icon::Minimize => line(vec2(-r, 0.0), vec2(r, 0.0)),
        Icon::Close => {
            line(vec2(-r, -r), vec2(r, r));
            line(vec2(-r, r), vec2(r, -r));
        }
        Icon::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::splat(size)),
                2.0,
                stroke,
                StrokeKind::Middle,
            );
        }
        Icon::Restore => {
            for shift in [vec2(r * 0.28, -r * 0.28), vec2(-r * 0.22, r * 0.22)] {
                let rect = Rect::from_center_size(center + shift, Vec2::splat(size * 0.75));
                painter.rect(rect, 2.0, back, stroke, StrokeKind::Middle);
            }
        }
        Icon::Sun => {
            painter.circle_stroke(center, r * 0.48, stroke);
            for k in 0u8..8 {
                let angle = f32::from(k) * std::f32::consts::FRAC_PI_4;
                let d = vec2(angle.cos(), angle.sin());
                line(d * r * 0.8, d * r * 1.15);
            }
        }
        Icon::Scissors => {
            for side in [-1.0, 1.0] {
                let ring = vec2(-r * 0.7, side * r * 0.55);
                painter.circle_stroke(center + ring, r * 0.34, stroke);
                // From each ring, through the pivot, to the opposite tip.
                line(
                    ring + vec2(r * 0.3, -side * r * 0.2),
                    vec2(r, -side * r * 0.65),
                );
            }
        }
        Icon::Moon => {
            painter.circle_filled(center, r, color);
            painter.circle_filled(center + vec2(r * 0.55, -r * 0.4), r * 0.85, back);
        }
    }
}

pub fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    icon: Icon,
    hint: &str,
    p: &Palette,
) -> Response {
    let response = ui
        .interact(rect, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let danger = icon == Icon::Close && response.hovered();
    let back = if danger {
        Color32::from_rgb(196, 84, 80)
    } else if response.hovered() {
        p.hover
    } else {
        p.card
    };
    ui.painter()
        .circle_filled(rect.center(), rect.height() / 2.0, back);
    let ink = if danger { Color32::WHITE } else { p.text };
    draw_icon(ui.painter(), rect.center(), 10.0, icon, ink, back);
    response.on_hover_text(hint)
}

/// A pill button whose right edge is at `at`; moves `at` left past it. `filled`
/// marks the main action. Returns true when clicked.
pub fn pill(
    ui: &mut Ui,
    at: &mut Pos2,
    text: &str,
    filled: bool,
    enabled: bool,
    p: &Palette,
) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font(12.5), Color32::BLACK);
    let (drawn, ink, clicked) = shape(ui, at, galley.size().x + 28.0, text, filled, enabled, p);
    ui.painter()
        .text(drawn.center(), Align2::CENTER_CENTER, text, font(12.5), ink);
    clicked.clicked()
}

/// A pill showing an icon, explained under the pointer.
pub fn icon_pill(
    ui: &mut Ui,
    at: &mut Pos2,
    icon: Icon,
    hint: &str,
    enabled: bool,
    p: &Palette,
) -> bool {
    let (drawn, ink, response) = shape(ui, at, 40.0, hint, false, enabled, p);
    draw_icon(ui.painter(), drawn.center(), 14.0, icon, ink, p.button);
    let clicked = response.clicked();
    response.on_hover_text(hint);
    clicked
}

/// The body of a pill `width` wide: where it was drawn, the ink for what goes on
/// it, and what the pointer did.
fn shape(
    ui: &mut Ui,
    at: &mut Pos2,
    width: f32,
    id: &str,
    filled: bool,
    enabled: bool,
    p: &Palette,
) -> (Rect, Color32, Response) {
    let rect = Rect::from_min_max(Pos2::new(at.x - width, at.y), Pos2::new(at.x, at.y + 28.0));
    at.x = rect.min.x - 8.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(rect, ui.scope_id().with(id), sense);
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    let hovered = enabled && response.hovered();
    let (back, ink, edge) = if !enabled {
        (p.card, p.pale, Stroke::new(1.0, p.outline))
    } else if filled {
        let back = if hovered { p.accent_hover } else { p.accent };
        (back, p.on_accent, Stroke::NONE)
    } else {
        let back = if hovered { p.hover } else { p.button };
        (back, p.text, Stroke::new(1.0, p.outline))
    };
    let drawn = if enabled && response.is_pointer_button_down_on() {
        rect.shrink(1.0)
    } else {
        rect
    };
    ui.painter().rect(
        drawn,
        CornerRadius::same(14),
        back,
        edge,
        StrokeKind::Inside,
    );
    (drawn, ink, response)
}
