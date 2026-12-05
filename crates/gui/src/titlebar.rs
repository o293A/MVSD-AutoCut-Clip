//! The title bar and the resizing edges of the borderless window.

use eframe::egui::viewport::ResizeDirection;
use eframe::egui::{
    Align2, Color32, CursorIcon, PointerButton, Rect, Sense, Stroke, TextureHandle, Ui, Vec2,
    ViewportCommand, pos2,
};

use crate::theme::{Palette, bold};
use crate::widgets::{Icon, icon_button};

/// Draws the bar; true when the theme button was clicked.
pub fn show(ui: &mut Ui, rect: Rect, mark: &TextureHandle, dark: bool, p: &Palette) -> bool {
    let ctx = ui.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    // the whole bar moves the window; buttons, added after, come first
    let back = ui.interact(
        rect,
        ui.scope_id().with("titlebar"),
        Sense::click_and_drag(),
    );
    if back.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if back.drag_started_by(PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let logo = Rect::from_center_size(pos2(rect.min.x + 24.0, rect.center().y), Vec2::splat(30.0));
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(mark.id(), logo, whole, Color32::WHITE);
    let c = logo.center();
    ui.painter().text(
        pos2(logo.max.x + 12.0, c.y),
        Align2::LEFT_CENTER,
        "MVSD AutoCut",
        bold(15.0),
        p.text,
    );
    let mut x = rect.max.x - 18.0;
    let mut round = || {
        let r = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(30.0));
        x -= 34.0;
        r
    };
    if icon_button(ui, round(), "close", Icon::Close, "Fermer", p).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    let (icon, hint) = if maximized {
        (Icon::Restore, "Restaurer")
    } else {
        (Icon::Maximize, "Agrandir")
    };
    if icon_button(ui, round(), "maximize", icon, hint, p).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if icon_button(ui, round(), "minimize", Icon::Minimize, "Réduire", p).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    let theme = Rect::from_center_size(pos2(x - 14.0, rect.center().y), Vec2::splat(30.0));
    let (icon, hint) = if dark {
        (Icon::Sun, "Mode clair")
    } else {
        (Icon::Moon, "Mode sombre")
    };
    ui.painter()
        .circle_stroke(theme.center(), 15.0, Stroke::new(1.0, p.outline));
    icon_button(ui, theme, "theme", icon, hint, p).clicked()
}

/// Edges and corners that resize the window.
pub fn resizing(ui: &mut Ui, window: Rect) {
    const E: f32 = 6.0;
    const C: f32 = 16.0;
    let ctx = ui.ctx().clone();
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let (a, b) = (window.min, window.max);
    let zones = [
        (
            Rect::from_min_max(pos2(a.x + C, a.y), pos2(b.x - C, a.y + E)),
            ResizeDirection::North,
            CursorIcon::ResizeNorth,
        ),
        (
            Rect::from_min_max(pos2(a.x + C, b.y - E), pos2(b.x - C, b.y)),
            ResizeDirection::South,
            CursorIcon::ResizeSouth,
        ),
        (
            Rect::from_min_max(pos2(a.x, a.y + C), pos2(a.x + E, b.y - C)),
            ResizeDirection::West,
            CursorIcon::ResizeWest,
        ),
        (
            Rect::from_min_max(pos2(b.x - E, a.y + C), pos2(b.x, b.y - C)),
            ResizeDirection::East,
            CursorIcon::ResizeEast,
        ),
        // the top corners stay small, away from the close button
        (
            Rect::from_min_size(a, Vec2::splat(E + 2.0)),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNorthWest,
        ),
        (
            Rect::from_min_size(pos2(b.x - E - 2.0, a.y), Vec2::splat(E + 2.0)),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNorthEast,
        ),
        (
            Rect::from_min_size(pos2(a.x, b.y - C), Vec2::splat(C)),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeSouthWest,
        ),
        (
            Rect::from_min_size(b - Vec2::splat(C), Vec2::splat(C)),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeSouthEast,
        ),
    ];
    for (k, (rect, direction, cursor)) in zones.into_iter().enumerate() {
        let r = ui
            .interact(rect, ui.scope_id().with(("edge", k)), Sense::drag())
            .on_hover_and_drag_cursor(cursor);
        if r.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}
