//! The window with the sound of every clip of the montage: each clip has its own
//! volume, and any number of them can be chosen to be changed together.

use std::collections::BTreeSet;

use eframe::egui::{
    Align2, Context, CornerRadius, Event, Key, Modifiers, ScrollArea, Sense, Ui, Window, pos2, vec2,
};
use mvsd_autocut_core::edits::MAX_VOLUME;

use crate::session::{Scan, Session};
use crate::theme::{Palette, font};
use crate::widgets::{Icon, Slide, icon_pill, pill, slider};

const ROW: f32 = 34.0;
/// One press of "+" or "−": ten points of the recorded sound.
const STEP: f64 = 0.1;

/// The chosen clips, and where the last click was.
#[derive(Debug, Default)]
pub struct Volumes {
    chosen: BTreeSet<usize>,
    /// Position in the list of the last clip clicked.
    anchor: Option<usize>,
    /// Clip being dragged on its slider, and the volume under the pointer.
    sliding: Option<(usize, f64)>,
    /// The level shown on the slider of the whole choice.
    level: f64,
}

/// What the window asks for.
pub struct Outcome {
    pub open: bool,
    /// Clips (as numbered in the scan) and the volume they are to have.
    pub changes: Vec<(usize, f64)>,
}

impl Volumes {
    pub fn new() -> Self {
        Self {
            level: 1.0,
            ..Self::default()
        }
    }

    /// A click on the clip at `at` in `order`: alone, added or toggled with
    /// Ctrl, or with everything from the last click up to it with Shift.
    fn click(&mut self, at: usize, order: &[usize], modifiers: Modifiers) {
        let Some(&clip) = order.get(at) else { return };
        let range = self
            .anchor
            .filter(|_| modifiers.shift)
            .map(|from| (from.min(at), from.max(at)));
        if let Some((first, last)) = range {
            if !modifiers.command {
                self.chosen.clear();
            }
            let end = last.min(order.len() - 1);
            if first <= end {
                self.chosen.extend(&order[first..=end]);
            }
            // The anchor stays: the next Shift click is still counted from it.
            return;
        }
        if modifiers.command {
            if !self.chosen.remove(&clip) {
                self.chosen.insert(clip);
            }
        } else {
            self.chosen.clear();
            self.chosen.insert(clip);
        }
        self.anchor = Some(at);
    }

    fn all(&mut self, order: &[usize]) {
        self.chosen = order.iter().copied().collect();
    }

    /// Shows the window; `session` must have a scan.
    pub fn show(&mut self, ctx: &Context, session: &Session, p: &Palette) -> Outcome {
        let mut open = true;
        let mut changes = Vec::new();
        let Some(scan) = &session.scan else {
            return Outcome {
                open: false,
                changes,
            };
        };
        // The clips of the montage, each once, in playing order.
        let order: Vec<usize> = scan
            .listing()
            .into_iter()
            .filter(|&i| scan.used(i))
            .collect();
        self.chosen.retain(|c| order.contains(c));
        if self.anchor.is_some_and(|a| a >= order.len()) {
            self.anchor = None;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            self.all(&order);
        }
        let idle = session.working().is_none();
        Window::new("Audio du montage")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([600.0, 460.0])
            .min_size([520.0, 300.0])
            .show(ctx, |ui| {
                self.header(ui, &order, idle, &mut changes, scan, p);
                let height = ui.available_height().max(ROW * 3.0);
                ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink(false)
                    .show_rows(ui, ROW, order.len(), |ui, rows| {
                        for at in rows {
                            let clip = order[at];
                            let volume = scan.clips[clip].volume;
                            self.row(ui, (at, clip), volume, &order, idle, &mut changes, scan, p);
                        }
                    });
            });
        Outcome { open, changes }
    }

    fn header(
        &mut self,
        ui: &mut Ui,
        order: &[usize],
        idle: bool,
        changes: &mut Vec<(usize, f64)>,
        scan: &Scan,
        p: &Palette,
    ) {
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        let mut at = pos2(row.max.x, row.min.y);
        if pill(ui, &mut at, "Aucun", false, !self.chosen.is_empty(), p) {
            self.chosen.clear();
        }
        if pill(
            ui,
            &mut at,
            "Tout sélectionner",
            false,
            !order.is_empty(),
            p,
        ) {
            self.all(order);
        }
        let text = format!("{} sélectionné(s) sur {}", self.chosen.len(), order.len());
        ui.painter().text(
            pos2(row.min.x + 4.0, row.center().y),
            Align2::LEFT_CENTER,
            text,
            font(12.5),
            p.text,
        );
        let (row, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        let mut at = pos2(row.max.x, row.min.y);
        let some = idle && !self.chosen.is_empty();
        let chosen = &self.chosen;
        let mut set = |how: &dyn Fn(f64) -> f64| {
            changes.extend(chosen.iter().map(|&c| (c, how(scan.clips[c].volume))));
        };
        if pill(ui, &mut at, "Remettre à 100 %", false, some, p) {
            set(&|_| 1.0);
        }
        if pill(ui, &mut at, "+10 %", false, some, p) {
            set(&|v| nudge(v, STEP));
        }
        if pill(ui, &mut at, "−10 %", false, some, p) {
            set(&|v| nudge(v, -STEP));
        }
        if pill(ui, &mut at, "Couper le son", true, some, p) {
            set(&|_| 0.0);
        }
        let (row, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        ui.painter().text(
            pos2(row.min.x + 4.0, row.center().y),
            Align2::LEFT_CENTER,
            "Niveau de la sélection",
            font(12.5),
            p.text,
        );
        let label = format!("{:.0} %", self.level * 100.0);
        ui.painter().text(
            pos2(row.max.x - 4.0, row.center().y),
            Align2::RIGHT_CENTER,
            label,
            font(12.5),
            p.text,
        );
        let track = eframe::egui::Rect::from_min_max(
            pos2(row.min.x + 160.0, row.min.y),
            pos2(row.max.x - 60.0, row.max.y),
        );
        match slider(
            ui,
            track,
            "selection-level",
            (self.level, MAX_VOLUME),
            some,
            p,
        ) {
            Slide::Moving(v) => self.level = v,
            Slide::Done(v) => {
                self.level = v;
                changes.extend(self.chosen.iter().map(|&clip| (clip, v)));
            }
            Slide::Idle => {}
        }
        ui.add_space(4.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui,
        (at, clip): (usize, usize),
        volume: f64,
        order: &[usize],
        idle: bool,
        changes: &mut Vec<(usize, f64)>,
        scan: &Scan,
        p: &Palette,
    ) {
        ui.push_id(clip, |ui| {
            let size = vec2(ui.available_width(), ROW);
            let (row, response) = ui.allocate_exact_size(size, Sense::click());
            let chosen = self.chosen.contains(&clip);
            if chosen {
                ui.painter()
                    .rect_filled(row, CornerRadius::same(6), p.selection);
            } else if response.hovered() {
                ui.painter().rect_filled(row, CornerRadius::same(6), p.card);
            }
            if response.clicked() {
                // Those of the click itself: a key let go with the button still counts.
                let modifiers = ui.input(|i| {
                    i.events
                        .iter()
                        .find_map(|e| match e {
                            Event::PointerButton {
                                pressed: false,
                                modifiers,
                                ..
                            } => Some(*modifiers),
                            _ => None,
                        })
                        .unwrap_or(i.modifiers)
                });
                self.click(at, order, modifiers);
            }
            let shown = match self.sliding {
                Some((c, v)) if c == clip => v,
                _ => volume,
            };
            let name = scan.clips[clip]
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut right = pos2(row.max.x - 6.0, row.min.y + 3.0);
            let label = if shown <= 0.0 {
                "muet".to_owned()
            } else {
                format!("{:.0} %", shown * 100.0)
            };
            ui.painter().text(
                pos2(right.x, row.center().y),
                Align2::RIGHT_CENTER,
                label,
                font(12.5),
                p.text,
            );
            right.x -= 52.0;
            let (icon, hint) = if volume <= 0.0 {
                (Icon::Muted, "Rétablir le son")
            } else {
                (Icon::Speaker, "Couper le son de ce clip")
            };
            if icon_pill(ui, &mut right, icon, hint, idle, p) {
                changes.push((clip, if volume <= 0.0 { 1.0 } else { 0.0 }));
            }
            let track = eframe::egui::Rect::from_min_max(
                pos2(right.x - 150.0, row.min.y),
                pos2(right.x, row.max.y),
            );
            match slider(ui, track, "volume", (shown, MAX_VOLUME), idle, p) {
                Slide::Moving(v) => self.sliding = Some((clip, v)),
                Slide::Done(v) => {
                    self.sliding = None;
                    changes.push((clip, v));
                }
                Slide::Idle => {}
            }
            let room = eframe::egui::Rect::from_min_max(
                pos2(row.min.x + 10.0, row.min.y),
                pos2(track.min.x - 8.0, row.max.y),
            );
            ui.painter().with_clip_rect(room).text(
                pos2(room.min.x, room.center().y),
                Align2::LEFT_CENTER,
                format!("{}. {name}", at + 1),
                font(13.0),
                p.text,
            );
        });
    }
}

/// `volume` moved by `delta`, in whole percents and within bounds.
pub fn nudge(volume: f64, delta: f64) -> f64 {
    (((volume + delta).clamp(0.0, MAX_VOLUME)) * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(v: &Volumes) -> Vec<usize> {
        v.chosen.iter().copied().collect()
    }

    #[test]
    fn clicks_choose_alone_add_and_span() {
        let order = [7, 3, 9, 4, 1];
        let mut v = Volumes::new();
        v.click(1, &order, Modifiers::NONE);
        assert_eq!(chosen(&v), [3]);
        // Shift: from the first click to this one, both included.
        v.click(3, &order, Modifiers::SHIFT);
        assert_eq!(chosen(&v), [3, 4, 9]);
        // Still counted from the first click, going the other way.
        v.click(0, &order, Modifiers::SHIFT);
        assert_eq!(chosen(&v), [3, 7]);
        // Ctrl adds and takes away.
        v.click(4, &order, Modifiers::COMMAND);
        v.click(1, &order, Modifiers::COMMAND);
        assert_eq!(chosen(&v), [1, 7]);
        // Ctrl and Shift keep what was chosen.
        v.click(2, &order, Modifiers::COMMAND);
        v.click(4, &order, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(chosen(&v), [1, 4, 7, 9]);
        v.all(&order);
        assert_eq!(v.chosen.len(), 5);
        v.click(2, &order, Modifiers::NONE);
        assert_eq!(chosen(&v), [9]);
        // Out of the list: nothing happens.
        v.click(9, &order, Modifiers::NONE);
        assert_eq!(chosen(&v), [9]);
    }

    #[test]
    fn volumes_move_by_tens_within_bounds() {
        assert!((nudge(1.0, STEP) - 1.1).abs() < 1e-9);
        assert!((nudge(0.05, -STEP)).abs() < 1e-9);
        assert!((nudge(1.95, STEP) - MAX_VOLUME).abs() < 1e-9);
        assert!((nudge(0.3, STEP) - 0.4).abs() < 1e-9);
    }
}
