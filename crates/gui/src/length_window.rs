//! The window where the length of the montage is chosen: in hours, minutes and
//! seconds, in minutes only or in seconds only, and whether it may be exceeded.

use eframe::egui::{Context, DragValue, RichText, Ui, Window};
use mvsd_autocut_core::montage::Fit;

use crate::session::{MAX_TARGET, MIN_TARGET, Session};
use crate::theme::font;

/// Quick choices, in seconds.
const QUICK: [(&str, f64); 5] = [
    ("30 s", 30.0),
    ("1 min", 60.0),
    ("2 min", 120.0),
    ("3 min", 180.0),
    ("10 min", 600.0),
];

/// How the length is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Unit {
    #[default]
    Full,
    Minutes,
    Seconds,
}

#[derive(Debug, Default)]
pub struct LengthWindow {
    pub open: bool,
    unit: Unit,
}

/// `seconds` as hours, minutes and seconds.
fn split(seconds: f64) -> (u32, u32, u32) {
    // Between 10 and 3600, rounded to the second.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let total = seconds.round().max(0.0) as u32;
    (total / 3600, total % 3600 / 60, total % 60)
}

/// The length typed, in seconds.
fn join(unit: Unit, (h, m, s): (u32, u32, u32)) -> f64 {
    let seconds = match unit {
        Unit::Full => h * 3600 + m * 60 + s,
        Unit::Minutes => m * 60,
        Unit::Seconds => s,
    };
    f64::from(seconds)
}

/// "1 min", "1 h 05 min 30 s": the length as it is said.
pub fn say(seconds: f64) -> String {
    let (h, m, s) = split(seconds);
    match (h, m, s) {
        (0, m, 0) => format!("{m} min"),
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s:02} s"),
        (h, 0, 0) => format!("{h} h"),
        (h, m, s) => format!("{h} h {m:02} min {s:02} s"),
    }
}

impl LengthWindow {
    /// Shows the window; returns true when the length or the rule changed.
    pub fn show(&mut self, ctx: &Context, session: &mut Session) -> bool {
        if !self.open {
            return false;
        }
        let mut open = true;
        let mut changed = false;
        let editable = session.working().is_none();
        Window::new("Durée du montage")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([420.0, 110.0])
            .show(ctx, |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    let (mut length, mut fit) = (session.target(), session.fit);
                    let planned = session.scan.as_ref().map(crate::session::Scan::duration);
                    if self.body(ui, (&mut length, &mut fit), planned) {
                        session.set_length(length, fit);
                        changed = true;
                    }
                });
            });
        self.open = open;
        changed
    }

    /// The choices, for `length` and `fit` as they are; true if one was changed.
    /// `planned` is the length of the montage it makes, when there is one.
    pub fn body(
        &mut self,
        ui: &mut Ui,
        (length, fit): (&mut f64, &mut Fit),
        planned: Option<f64>,
    ) -> bool {
        let (before, rule_before) = (*length, *fit);
        ui.label(RichText::new("Saisie").font(font(12.5)));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.unit, Unit::Full, "Heures, minutes, secondes");
            ui.selectable_value(&mut self.unit, Unit::Minutes, "Minutes seulement");
            ui.selectable_value(&mut self.unit, Unit::Seconds, "Secondes seulement");
        });
        ui.add_space(6.0);
        let (mut h, mut m, mut s) = split(*length);
        // What each way of typing shows of the length, to tell what was touched.
        match self.unit {
            Unit::Full => {}
            Unit::Minutes => (h, m, s) = (0, m + h * 60, 0),
            Unit::Seconds => (h, m, s) = (0, 0, s + m * 60 + h * 3600),
        }
        let shown = join(self.unit, (h, m, s));
        ui.horizontal(|ui| match self.unit {
            Unit::Full => {
                ui.add(DragValue::new(&mut h).range(0..=1).suffix(" h"));
                ui.add(DragValue::new(&mut m).range(0..=59).suffix(" min"));
                ui.add(DragValue::new(&mut s).range(0..=59).suffix(" s"));
            }
            Unit::Minutes => {
                ui.add(DragValue::new(&mut m).range(1..=60).suffix(" min"));
            }
            Unit::Seconds => {
                ui.add(DragValue::new(&mut s).range(10..=3600).suffix(" s"));
            }
        });
        let typed = join(self.unit, (h, m, s));
        if (typed - shown).abs() > 1e-9 {
            *length = typed;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (label, seconds) in QUICK {
                if ui.button(label).clicked() {
                    *length = seconds;
                }
            }
        });
        ui.add_space(8.0);
        ui.radio_value(
            fit,
            Fit::AtMost,
            "Strictement inférieur ou égal : jamais plus long",
        );
        ui.radio_value(
            fit,
            Fit::Around,
            "À peu près : le dernier clip peut dépasser",
        );
        ui.add_space(6.0);
        let rule = if *fit == Fit::AtMost {
            "au plus"
        } else {
            "environ"
        };
        let asked = say((*length).clamp(MIN_TARGET, MAX_TARGET));
        let text = match planned {
            Some(planned) => format!(
                "Demandé : {asked} ({rule}). Montage prévu : {}.",
                say(planned)
            ),
            None => format!("Demandé : {asked} ({rule})."),
        };
        ui.label(RichText::new(text).font(font(12.5)));
        ui.label(
            RichText::new("Pour TikTok : 1 min, strictement inférieur ou égal.").font(font(12.0)),
        );
        (*length - before).abs() > 1e-9 || *fit != rule_before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_said_and_typed_back() {
        assert_eq!(say(60.0), "1 min");
        assert_eq!(say(90.0), "1 min 30 s");
        assert_eq!(say(45.0), "45 s");
        assert_eq!(say(3600.0), "1 h");
        assert_eq!(say(3930.0), "1 h 05 min 30 s");
        assert_eq!(split(3930.0), (1, 5, 30));
        assert!((join(Unit::Full, (1, 5, 30)) - 3930.0).abs() < 1e-9);
        assert!((join(Unit::Minutes, (0, 3, 0)) - 180.0).abs() < 1e-9);
        assert!((join(Unit::Seconds, (0, 0, 75)) - 75.0).abs() < 1e-9);
    }
}
