//! The player card: the video, the detection timeline and the corrections.

use eframe::egui::{
    Align2, Color32, Context, CornerRadius, CursorIcon, Event, Key, Modifiers, Painter,
    PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui,
    ViewportBuilder, ViewportId, pos2, vec2,
};
use mvsd_autocut_core::edits::{Cut, Edits, MAX_VOLUME};
use mvsd_autocut_core::ffmpeg::Tools;
use mvsd_autocut_core::model::ScoreCurve;
use mvsd_autocut_core::params::DetectParams;
use mvsd_autocut_core::preview;

use crate::audio::Speaker;
use crate::audio_window::Volumes;
use crate::player::{Part, Player};
use crate::session::{Session, Wake};
use crate::theme::{Palette, font};
use crate::widgets::{Icon, Slide, area, card, icon_pill, pill, slider};

const RED: Color32 = Color32::from_rgb(255, 77, 94);
const GREEN: Color32 = Color32::from_rgb(61, 190, 122);
const TIMELINE: f32 = 92.0;
/// How close to an edge or a marker the pointer must be, in points.
const REACH: f32 = 7.0;
/// How close to a kill the playhead must be to remove it, in seconds.
const NEAR_KILL: f64 = 0.5;
const SHORTEST: f64 = 0.1;
const SPEEDS: [f64; 3] = [0.5, 1.0, 2.0];

/// What the mouse took hold of on the timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grip {
    /// One edge of a passage: its end, or else its start.
    Edge { cut: usize, end: bool },
    /// Where passage `0` touches the next: the way the pointer goes will tell
    /// which of the two edges is meant, as each can only shrink its passage.
    Seam(usize),
}

/// A passage edge being moved with the mouse.
struct Drag {
    /// The clip it belongs to.
    clip: usize,
    grip: Grip,
    cuts: Vec<Cut>,
}

enum Action {
    AddKill(f64),
    RemoveKill(usize),
    TogglePassage(usize),
    SetPassages(Vec<Cut>),
    Split(f64),
    /// The clip on screen gets this volume.
    Volume(f64),
    /// Only the green passages of the clip, or the whole clip again.
    Green,
    Reset,
    Undo,
    Redo,
}

// Independent switches of a window, not a state machine.
#[allow(clippy::struct_excessive_bools)]
pub struct Viewer {
    speaker: Speaker,
    /// Level of the application, from 0 to 1: what is heard while working. It
    /// changes neither the clips nor the exported video.
    pub volume: f32,
    pub muted: bool,
    /// The level of the application was changed and is to be kept.
    pub settled: bool,
    /// Volume of the clip on screen while its slider is being dragged.
    sliding: Option<f64>,
    /// The window with the sound of every clip of the montage.
    volumes: Option<Volumes>,
    player: Option<Player>,
    /// Playing the planned montage rather than one clip.
    montage: bool,
    /// Playing only the passages kept of the clip.
    green: bool,
    drag: Option<Drag>,
    /// The montage on the whole screen.
    full: Option<Player>,
    pub error: Option<String>,
}

impl Viewer {
    pub fn new(speaker: Speaker, volume: f32, muted: bool) -> Self {
        Self {
            speaker,
            volume,
            muted,
            settled: false,
            sliding: None,
            volumes: None,
            player: None,
            montage: false,
            green: false,
            drag: None,
            full: None,
            error: None,
        }
    }

    /// Lets go of the video files.
    pub fn close(&mut self) {
        self.player = None;
        self.montage = false;
        self.green = false;
        self.drag = None;
        self.full = None;
        self.error = None;
        self.sliding = None;
        self.volumes = None;
    }

    /// The clip on screen.
    pub fn selected(&self) -> Option<usize> {
        self.player.as_ref().map(|p| p.current().index)
    }

    pub fn open_clip(&mut self, session: &Session, index: usize, wake: &Wake) {
        let Some(clip) = session.scan.as_ref().and_then(|s| s.clips.get(index)) else {
            return;
        };
        let mut parts = if self.green {
            green_parts(session, index)
        } else {
            Vec::new()
        };
        // Nothing kept: the whole clip, as before.
        self.green = !parts.is_empty();
        if parts.is_empty() {
            parts.push(Part {
                index,
                clip: clip.clone(),
                start: 0.0,
                end: clip.media.duration,
            });
        }
        self.open(parts, false, wake);
    }

    /// Switches between the whole clip and only its green passages, which then play.
    fn toggle_green(&mut self, session: &Session, wake: &Wake) {
        let Some(index) = self.selected() else { return };
        if self.montage || session.working().is_some() {
            return;
        }
        let (time, playing) = self
            .player
            .as_ref()
            .map_or((0.0, false), |p| (p.time(), p.playing()));
        if self.green {
            self.green = false;
            self.open_clip(session, index, wake);
            if let Some(player) = &mut self.player {
                player.seek(time);
                if playing {
                    player.toggle();
                }
            }
        } else if !green_parts(session, index).is_empty() {
            self.green = true;
            self.open_clip(session, index, wake);
            if let Some(player) = &mut self.player {
                player.toggle();
            }
        }
    }

    fn open_montage(&mut self, session: &Session, wake: &Wake) {
        self.green = false;
        self.open(montage_parts(session), true, wake);
        if let Some(player) = &mut self.player {
            player.toggle();
        }
    }

    /// Plays the whole planned montage on the whole screen.
    fn open_full(&mut self, session: &Session, wake: &Wake) {
        if let Some(player) = &mut self.player {
            player.pause();
        }
        match Tools::locate(None) {
            Ok(tools) => {
                let parts = montage_parts(session);
                self.full = Player::new(
                    tools,
                    wake.clone(),
                    parts,
                    preview::FULL,
                    self.speaker.clone(),
                );
                if let Some(player) = &mut self.full {
                    player.toggle();
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// The window of the whole screen; a double click or Escape closes it.
    fn full_screen(&mut self, ctx: &Context) {
        let Some(player) = &mut self.full else { return };
        let (volume, muted, settled) = (&mut self.volume, &mut self.muted, &mut self.settled);
        let speaker = &self.speaker;
        let window = ViewportBuilder::default()
            .with_title("MVSD AutoCut : montage")
            .with_fullscreen(true);
        let id = ViewportId::from_hash_of("montage");
        let close = ctx.show_viewport_immediate(id, window, |ui, _| {
            player.poll(ui.ctx());
            let rect = ui.max_rect();
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, Color32::BLACK);
            if let Some(error) = &player.error {
                let at = rect.center();
                ui.painter()
                    .text(at, Align2::CENTER_CENTER, error, font(16.0), Color32::WHITE);
            } else if let Some(texture) = &player.texture {
                video(ui, rect, texture);
            }
            let response = ui.interact(rect, ui.scope_id().with("full"), Sense::click());
            if tapped(ui.ctx(), Key::Space) {
                player.toggle();
            }
            // Up, Down and M change what is heard, as in the window.
            let louder = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp));
            let quieter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
            if louder || quieter {
                *volume = (*volume + if louder { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                *muted = false;
                *settled = true;
            }
            if tapped(ui.ctx(), Key::M) {
                *muted = !*muted;
                *settled = true;
            }
            speaker.set(*volume, *muted);
            let escape = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            let closed = ui.input(|i| i.viewport().close_requested());
            response.double_clicked() || escape || closed
        });
        if close {
            self.full = None;
            ctx.request_repaint();
        }
    }

    fn open(&mut self, parts: Vec<Part>, montage: bool, wake: &Wake) {
        let (green, volumes) = (self.green, self.volumes.take());
        self.close();
        self.green = green && !montage;
        self.volumes = volumes;
        match Tools::locate(None) {
            Ok(tools) => {
                self.player = Player::new(
                    tools,
                    wake.clone(),
                    parts,
                    preview::SMALL,
                    self.speaker.clone(),
                );
                self.montage = montage;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &mut Session,
        wake: &Wake,
        p: &Palette,
    ) {
        if session.scan.is_none() {
            self.close();
        }
        if let Some(player) = &mut self.player {
            player.poll(ui.ctx());
        }
        self.speaker.set(self.volume, self.muted);
        let title = if self.montage {
            "Lecteur : montage"
        } else {
            "Lecteur"
        };
        let inner = card(ui, rect, title, p);
        let ready = session.scan.as_ref().is_some_and(|s| s.duration() > 0.0)
            && session.working().is_none();
        let mut corner = pos2(inner.max.x, rect.min.y + 6.0);
        if pill(ui, &mut corner, "Montage en plein écran", false, ready, p) {
            self.open_full(session, wake);
        }
        let rows = 28.0 + 8.0 + TIMELINE + 8.0 + 28.0 + 8.0 + 28.0 + 8.0;
        let video = Rect::from_min_max(inner.min, pos2(inner.max.x, inner.max.y - rows));
        let transport = Rect::from_min_size(
            pos2(inner.min.x, video.max.y + 8.0),
            vec2(inner.width(), 28.0),
        );
        let timeline = Rect::from_min_size(
            pos2(inner.min.x, transport.max.y + 8.0),
            vec2(inner.width(), TIMELINE),
        );
        let corrections = Rect::from_min_size(
            pos2(inner.min.x, timeline.max.y + 8.0),
            vec2(inner.width(), 28.0),
        );
        let sound = Rect::from_min_size(
            pos2(inner.min.x, corrections.max.y + 8.0),
            vec2(inner.width(), 28.0),
        );
        area(ui, video, p);
        area(ui, timeline, p);
        self.picture(ui, video, session, p);
        self.transport(ui, transport, session, wake, p);
        // All three each time: each one draws.
        let typed = self.keys(ui, session);
        let moused = self.timeline(ui, timeline, session, p);
        let clicked = self.corrections(ui, corrections, session, p);
        let heard = self.sound_row(ui, sound, session, p);
        let action = typed.or(moused).or(clicked).or(heard);
        if let Some(action) = action {
            self.apply(action, session, wake);
        }
        if let Some(window) = &mut self.volumes {
            let outcome = window.show(ui.ctx(), session, p);
            if !outcome.open {
                self.volumes = None;
            }
            if !outcome.changes.is_empty() {
                self.set_volumes(&outcome.changes, session);
            }
        }
        self.full_screen(ui.ctx());
    }

    /// The sound of the clip on screen, then that of the application.
    fn sound_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &Session,
        p: &Palette,
    ) -> Option<Action> {
        let action = self.clip_sound(ui, rect, session.working().is_none(), p);
        self.app_sound(ui, rect, session, p);
        action
    }

    /// The volume of the clip on screen: a mute button, a slider and its level.
    fn clip_sound(&mut self, ui: &mut Ui, rect: Rect, idle: bool, p: &Palette) -> Option<Action> {
        let mut action = None;
        let clip = self.player.as_ref().map(Player::volume);
        let painter = ui.painter().with_clip_rect(rect);
        let left = rect.min.x;
        painter.text(
            pos2(left + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Son du clip",
            font(12.5),
            p.text,
        );
        let shown = self.sliding.or(clip).unwrap_or(1.0);
        let mut mute = pos2(left + 84.0 + 40.0, rect.min.y);
        let (icon, hint) = if shown <= 0.0 {
            (Icon::Muted, "Rétablir le son de ce clip")
        } else {
            (Icon::Speaker, "Couper le son de ce clip")
        };
        if icon_pill(ui, &mut mute, icon, hint, idle && clip.is_some(), p) {
            action = Some(Action::Volume(if shown <= 0.0 { 1.0 } else { 0.0 }));
        }
        let track = Rect::from_min_size(pos2(left + 134.0, rect.min.y), vec2(170.0, 28.0));
        match slider(
            ui,
            track,
            "clip-volume",
            (shown, MAX_VOLUME),
            idle && clip.is_some(),
            p,
        ) {
            Slide::Moving(v) => self.sliding = Some(v),
            Slide::Done(v) => {
                self.sliding = None;
                action = Some(Action::Volume(v));
            }
            Slide::Idle => {}
        }
        let label = if shown <= 0.0 {
            "muet".to_owned()
        } else {
            format!("{:.0} %", shown * 100.0)
        };
        painter.text(
            pos2(track.max.x + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font(12.5),
            p.text,
        );
        action
    }

    /// The window of the clips, and the level of the application.
    fn app_sound(&mut self, ui: &mut Ui, rect: Rect, session: &Session, p: &Palette) {
        let painter = ui.painter().with_clip_rect(rect);
        let mut at = pos2(rect.max.x, rect.min.y);
        let planned = session.scan.as_ref().is_some_and(|s| s.duration() > 0.0);
        if pill(ui, &mut at, "Audio du montage", false, planned, p) {
            self.volumes = if self.volumes.is_some() {
                None
            } else {
                Some(Volumes::new())
            };
        }
        let (icon, hint) = if self.muted {
            (Icon::Muted, "Rétablir le son de l'application")
        } else {
            (
                Icon::Speaker,
                "Couper le son de l'application : les clips ne changent pas",
            )
        };
        if icon_pill(ui, &mut at, icon, hint, self.speaker.available(), p) {
            self.muted = !self.muted;
            self.settled = true;
        }
        let track = Rect::from_min_size(pos2(at.x - 110.0, rect.min.y), vec2(110.0, 28.0));
        let level = if self.muted {
            0.0
        } else {
            f64::from(self.volume)
        };
        let moved = slider(
            ui,
            track,
            "app-volume",
            (level, 1.0),
            self.speaker.available(),
            p,
        );
        if let Slide::Moving(v) | Slide::Done(v) = moved {
            // A float from 0 to 1.
            #[allow(clippy::cast_possible_truncation)]
            let v = v as f32;
            self.volume = v;
            self.muted = false;
            self.settled = matches!(moved, Slide::Done(_));
        }
        painter.text(
            pos2(track.min.x - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            if self.speaker.available() {
                "Son de l'application"
            } else {
                "Aucune sortie audio"
            },
            font(12.5),
            p.text,
        );
    }

    /// Gives clips their volume as one step, and lets the players know.
    fn set_volumes(&mut self, changes: &[(usize, f64)], session: &mut Session) {
        let Some(scan) = &session.scan else { return };
        let step = changes
            .iter()
            .filter_map(|&(index, volume)| {
                let mut edits = scan.edits.get(index)?.clone();
                edits.set_volume(volume);
                Some((index, edits))
            })
            .collect();
        if session.change_many(step) {
            self.sync_volumes(session);
        }
    }

    /// The players take in the volumes the session holds.
    fn sync_volumes(&mut self, session: &Session) {
        let Some(scan) = &session.scan else { return };
        let volume = |index: usize| scan.clips.get(index).map(|c| c.volume);
        for player in [self.player.as_mut(), self.full.as_mut()]
            .into_iter()
            .flatten()
        {
            player.set_volumes(volume);
        }
    }

    fn picture(&self, ui: &Ui, rect: Rect, session: &Session, p: &Palette) {
        let message = |text: &str, ink| {
            ui.painter().with_clip_rect(rect).text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                font(13.0),
                ink,
            );
        };
        let error = self
            .error
            .as_deref()
            .or_else(|| self.player.as_ref().and_then(|p| p.error.as_deref()));
        if let Some(error) = error {
            message(error, p.error);
        } else if let Some(texture) = self.player.as_ref().and_then(|p| p.texture.as_ref()) {
            video(ui, rect, texture);
        } else if self.player.is_some() {
            message("Chargement…", p.soft);
        } else if session.scan.is_some() {
            message("Cliquez sur un clip de la liste pour le voir.", p.soft);
        }
    }

    fn transport(&mut self, ui: &mut Ui, rect: Rect, session: &Session, wake: &Wake, p: &Palette) {
        let ready = session.scan.is_some() && session.working().is_none();
        let planned = session.scan.as_ref().is_some_and(|s| s.duration() > 0.0);
        let mut at = pos2(rect.max.x, rect.min.y);
        let other = if self.montage {
            "Voir le clip"
        } else {
            "Voir le montage"
        };
        if pill(ui, &mut at, other, false, ready && planned, p) {
            match self.selected() {
                Some(index) if self.montage => self.open_clip(session, index, wake),
                _ => self.open_montage(session, wake),
            }
        }
        let kept = self
            .selected()
            .is_some_and(|i| !green_parts(session, i).is_empty());
        let label = "Vert seul (Tab)";
        if pill(
            ui,
            &mut at,
            label,
            self.green,
            ready && !self.montage && (kept || self.green),
            p,
        ) {
            self.toggle_green(session, wake);
        }
        let Some(player) = &mut self.player else {
            return;
        };
        let speed = player.speed();
        if pill(ui, &mut at, &format!("Vitesse {speed}x"), false, true, p) {
            let next = SPEEDS.iter().position(|&s| s > speed).unwrap_or(0);
            player.set_speed(SPEEDS[next]);
        }
        if pill(ui, &mut at, "Image ▶", false, true, p) {
            player.step(1.0);
        }
        if pill(ui, &mut at, "◀ Image", false, true, p) {
            player.step(-1.0);
        }
        let play = if player.playing() { "Pause" } else { "Lecture" };
        if pill(ui, &mut at, play, true, true, p) {
            player.toggle();
        }
        let part = player.current();
        let name = part.clip.path.file_name().map(|n| n.to_string_lossy());
        let text = format!(
            "{:.2} / {:.2} s · {}",
            player.time(),
            part.clip.media.duration,
            name.unwrap_or_default()
        );
        let room = Rect::from_min_max(rect.min, pos2(at.x, rect.max.y));
        ui.painter().with_clip_rect(room).text(
            pos2(room.min.x + 8.0, room.center().y),
            Align2::LEFT_CENTER,
            text,
            font(12.5),
            p.text,
        );
    }

    fn keys(&mut self, ui: &Ui, session: &Session) -> Option<Action> {
        // A number being typed is not a command.
        if ui.ctx().text_edit_focused() {
            return None;
        }
        let pressed = |modifiers, key| ui.ctx().input_mut(|i| i.consume_key(modifiers, key));
        if pressed(Modifiers::COMMAND, Key::Z) {
            return Some(Action::Undo);
        }
        if pressed(Modifiers::COMMAND, Key::Y) {
            return Some(Action::Redo);
        }
        let (_, edits, detected, cuts) = self.corrected(session)?;
        let player = self.player.as_mut()?;
        let time = player.time();
        // With Shift first: a plain arrow would also match it.
        let kills = edits.kills(detected);
        if pressed(Modifiers::SHIFT, Key::ArrowRight) {
            if let Some(&next) = kills.iter().find(|&&k| k > time + 0.05) {
                player.seek(next);
            }
        } else if pressed(Modifiers::SHIFT, Key::ArrowLeft) {
            if let Some(&previous) = kills.iter().rev().find(|&&k| k < time - 0.05) {
                player.seek(previous);
            }
        } else if pressed(Modifiers::NONE, Key::ArrowRight) {
            player.step(1.0);
        } else if pressed(Modifiers::NONE, Key::ArrowLeft) {
            player.step(-1.0);
        } else if tapped(ui.ctx(), Key::Tab) {
            return Some(Action::Green);
        } else if tapped(ui.ctx(), Key::Space) {
            player.toggle();
        } else if pressed(Modifiers::NONE, Key::Delete) {
            return passage_at(&cuts, time).map(Action::TogglePassage);
        }
        None
    }

    /// The clip on screen with its corrections and passages.
    fn corrected<'a>(
        &self,
        session: &'a Session,
    ) -> Option<(usize, &'a Edits, &'a [f64], Vec<Cut>)> {
        let index = self.selected()?;
        let scan = session.scan.as_ref()?;
        let (edits, detected) = (scan.edits.get(index)?, scan.detected.get(index)?);
        let duration = scan.clips.get(index)?.media.duration;
        let cuts = edits.passages(duration, detected, &session.preset.cut);
        Some((index, edits, detected, cuts))
    }

    fn timeline(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &Session,
        p: &Palette,
    ) -> Option<Action> {
        let (index, edits, detected, mut cuts) = self.corrected(session)?;
        let scan = session.scan.as_ref()?;
        let duration = scan.clips.get(index)?.media.duration;
        let curve = scan.curves.get(index)?;
        let kills = edits.kills(detected);
        let inner = plot(rect);
        let x = |t: f64| across(inner, t / duration);
        let time =
            |at: Pos2| f64::from((at.x - inner.min.x) / inner.width()).clamp(0.0, 1.0) * duration;
        let reach = f64::from(REACH / inner.width()) * duration;
        let editable = session.working().is_none();
        let response = ui.interact(
            rect,
            ui.scope_id().with("timeline"),
            Sense::click_and_drag(),
        );
        let player = self.player.as_mut()?;
        let mut action = None;
        let hovered = response.hover_pos();
        // A montage playing may have gone on to another clip.
        if self.drag.as_ref().is_some_and(|d| d.clip != index) {
            self.drag = None;
        }
        if self.drag.is_some()
            || hovered.is_some_and(|at| editable && grip_at(&cuts, time(at), reach).is_some())
        {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if response.drag_started_by(PointerButton::Primary) && editable {
            let origin = ui.input(|i| i.pointer.press_origin());
            self.drag = origin
                .and_then(|at| grip_at(&cuts, time(at), reach))
                .map(|grip| Drag {
                    clip: index,
                    grip,
                    cuts: cuts.clone(),
                });
        }
        let pointer = response.interact_pointer_pos();
        if let Some(at) = pointer
            && (response.dragged_by(PointerButton::Primary) || response.clicked())
        {
            if let Some(drag) = &mut self.drag {
                player.pause();
                if let Some((cut, end)) = held(&drag.cuts, drag.grip, time(at)) {
                    drag.grip = Grip::Edge { cut, end };
                    player.seek(move_edge(&mut drag.cuts, cut, end, time(at), duration));
                }
            } else {
                // Restarting the playback at every movement would freeze the picture.
                if response.dragged() {
                    player.pause();
                }
                player.seek(time(at));
            }
        }
        if response.drag_stopped() {
            action = self.drag.take().map(|d| Action::SetPassages(d.cuts));
        }
        if response.secondary_clicked()
            && let Some(at) = pointer
        {
            let near = kills
                .iter()
                .enumerate()
                .map(|(i, &k)| (i, (x(k) - at.x).abs()))
                .filter(|k| k.1 <= REACH)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            action =
                Some(near.map_or_else(|| Action::AddKill(time(at)), |k| Action::RemoveKill(k.0)));
        }
        if let Some(drag) = &self.drag {
            cuts.clone_from(&drag.cuts);
        }

        Marks {
            rect,
            duration,
            cuts: &cuts,
            curve,
            detect: &session.preset.detect,
            kills,
            time: player.time(),
        }
        .paint(&ui.painter().with_clip_rect(rect), p);
        response.on_hover_text(
            "Clic : se placer. Clic droit : ajouter ou retirer un kill. \
             Tirer un bord vert : ajuster le passage. Ciseaux : le couper en deux.",
        );
        action
    }

    fn corrections(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &Session,
        p: &Palette,
    ) -> Option<Action> {
        let mut at = pos2(rect.max.x, rect.min.y);
        let idle = session.working().is_none();
        let shown = self.corrected(session);
        let time = self.player.as_ref().map_or(0.0, Player::time);
        let (kill, passage, enabled, changed) =
            shown.as_ref().map_or((None, None, true, false), |s| {
                let (_, edits, detected, cuts) = s;
                let kill = edits
                    .kills(detected)
                    .iter()
                    .enumerate()
                    .map(|(i, &k)| (i, (k - time).abs()))
                    .filter(|k| k.1 <= NEAR_KILL)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|k| k.0);
                let passage = passage_at(cuts, time);
                let enabled = passage.is_none_or(|i| cuts[i].enabled);
                (kill, passage, enabled, !edits.is_empty())
            });
        let open = idle && shown.is_some();
        let mut action = None;
        if pill(ui, &mut at, "Réinitialiser", false, open && changed, p) {
            action = Some(Action::Reset);
        }
        if pill(ui, &mut at, "Refaire", false, idle && session.can_redo(), p) {
            action = Some(Action::Redo);
        }
        if pill(ui, &mut at, "Défaire", false, idle && session.can_undo(), p) {
            action = Some(Action::Undo);
        }
        let label = if enabled {
            "Désactiver le passage"
        } else {
            "Activer le passage"
        };
        if pill(ui, &mut at, label, false, open && passage.is_some(), p) {
            action = passage.map(Action::TogglePassage);
        }
        let cuttable = shown.as_ref().is_some_and(|s| split(&s.3, time).is_some());
        if icon_pill(
            ui,
            &mut at,
            Icon::Scissors,
            "Couper le passage à la position",
            open && cuttable,
            p,
        ) {
            action = Some(Action::Split(time));
        }
        if pill(
            ui,
            &mut at,
            "Retirer le kill",
            false,
            open && kill.is_some(),
            p,
        ) {
            action = kill.map(Action::RemoveKill);
        }
        if pill(ui, &mut at, "Ajouter un kill", false, open, p) {
            action = Some(Action::AddKill(time));
        }
        action
    }

    fn apply(&mut self, action: Action, session: &mut Session, wake: &Wake) {
        if matches!(action, Action::Green) {
            self.toggle_green(session, wake);
            return;
        }
        let before = self.player.as_ref().map(|p| (p.current().index, p.time()));
        // A volume is heard at once: the picture stays where it is.
        let volume_only = matches!(action, Action::Volume(_));
        let changed = match action {
            Action::Undo => session.undo(),
            Action::Redo => session.redo(),
            other => {
                let Some((index, edits, detected, mut cuts)) = self.corrected(session) else {
                    return;
                };
                let mut edits = edits.clone();
                let Some(scan) = &session.scan else { return };
                let duration = scan.clips[index].media.duration;
                match other {
                    Action::AddKill(time) => {
                        edits.add_kill(time, duration, detected, &session.preset.cut);
                    }
                    Action::RemoveKill(kill) => edits.remove_kill(kill, detected),
                    Action::TogglePassage(i) => {
                        if let Some(cut) = cuts.get_mut(i) {
                            cut.enabled = !cut.enabled;
                            edits.cuts = Some(cuts);
                        }
                    }
                    Action::SetPassages(new) => {
                        if new != cuts {
                            edits.cuts = Some(new);
                        }
                    }
                    Action::Split(time) => {
                        if let Some(parts) = split(&cuts, time) {
                            edits.cuts = Some(parts);
                        }
                    }
                    Action::Volume(volume) => edits.set_volume(volume),
                    Action::Reset => edits = Edits::default(),
                    Action::Undo | Action::Redo | Action::Green => {}
                }
                session.change(index, edits).then_some(index)
            }
        };
        // The montage on screen is no longer the one planned: back to the clip.
        if let Some(index) = changed
            && !volume_only
            && (self.montage || self.green || self.selected() != Some(index))
        {
            self.open_clip(session, index, wake);
            // Same clip as on screen: stay where the correction was made.
            if let Some((clip, time)) = before
                && clip == index
                && let Some(player) = &mut self.player
            {
                player.seek(time);
            }
        }
        self.sync_volumes(session);
    }
}

/// Whether `key` was pressed, alone, and not merely held down: a key that
/// repeats would start the player over and over.
fn tapped(ctx: &Context, key: Key) -> bool {
    ctx.input_mut(|i| {
        // The raw events: egui takes Tab for moving the focus and drops it from the others.
        let fresh = i.raw.events.iter().any(|e| {
            matches!(e, Event::Key { key: k, pressed: true, repeat: false, modifiers, .. }
                if *k == key && modifiers.is_none())
        });
        // Taken in any case, so that a repeat does not reach anything else.
        i.consume_key(Modifiers::NONE, key);
        fresh
    })
}

/// The passages kept of clip `index`, in order, those that touch made one.
fn green_parts(session: &Session, index: usize) -> Vec<Part> {
    let Some(scan) = &session.scan else {
        return Vec::new();
    };
    let (Some(clip), Some(edits), Some(detected)) = (
        scan.clips.get(index),
        scan.edits.get(index),
        scan.detected.get(index),
    ) else {
        return Vec::new();
    };
    let cuts = edits.passages(clip.media.duration, detected, &session.preset.cut);
    let mut parts: Vec<Part> = Vec::new();
    for cut in cuts.iter().filter(|c| c.enabled) {
        match parts.last_mut() {
            Some(last) if cut.start <= last.end + 1e-6 => last.end = last.end.max(cut.end),
            _ => parts.push(Part {
                index,
                clip: clip.clone(),
                start: cut.start,
                end: cut.end,
            }),
        }
    }
    parts
}

/// The passages of the planned montage, in playing order.
fn montage_parts(session: &Session) -> Vec<Part> {
    let Some(scan) = &session.scan else {
        return Vec::new();
    };
    scan.timeline
        .videos
        .iter()
        .flat_map(|v| &v.segments)
        .map(|s| Part {
            index: s.clip,
            clip: scan.clips[s.clip].clone(),
            start: s.start,
            end: s.end,
        })
        .collect()
}

/// The frame, as large as fits in `rect`.
fn video(ui: &Ui, rect: Rect, texture: &TextureHandle) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let shown = Rect::from_center_size(rect.center(), size * scale);
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter()
        .image(texture.id(), shown, whole, Color32::WHITE);
}

/// The passages with the one holding `time` cut in two there. `None` outside any
/// passage, or too close to an edge to leave two.
fn split(cuts: &[Cut], time: f64) -> Option<Vec<Cut>> {
    let i = cuts
        .iter()
        .position(|c| c.start + SHORTEST <= time && time <= c.end - SHORTEST)?;
    let mut cuts = cuts.to_vec();
    let mut second = cuts[i];
    second.start = time;
    cuts[i].end = time;
    cuts.insert(i + 1, second);
    Some(cuts)
}

/// What lies within `reach` seconds of `at`.
fn grip_at(cuts: &[Cut], at: f64, reach: f64) -> Option<Grip> {
    let (cut, end, _) = cuts
        .iter()
        .enumerate()
        .flat_map(|(i, c)| [(i, false, c.start), (i, true, c.end)])
        .filter(|e| (e.2 - at).abs() <= reach)
        .min_by(|a, b| (a.2 - at).abs().total_cmp(&(b.2 - at).abs()))?;
    let left = if end { Some(cut) } else { cut.checked_sub(1) };
    match left {
        Some(i)
            if cuts
                .get(i + 1)
                .is_some_and(|next| next.start <= cuts[i].end) =>
        {
            Some(Grip::Seam(i))
        }
        _ => Some(Grip::Edge { cut, end }),
    }
}

/// The edge a grip moves with the pointer now at `to`; none yet on a seam the
/// pointer has not left.
fn held(cuts: &[Cut], grip: Grip, to: f64) -> Option<(usize, bool)> {
    match grip {
        Grip::Edge { cut, end } => Some((cut, end)),
        Grip::Seam(i) if to < cuts[i].end => Some((i, true)),
        Grip::Seam(i) if to > cuts[i].end => Some((i + 1, false)),
        Grip::Seam(_) => None,
    }
}

/// The part of the timeline the curve is drawn in.
fn plot(rect: Rect) -> Rect {
    rect.shrink2(vec2(8.0, 6.0))
}

/// The point `share` of the way along `rect`.
fn across(rect: Rect, share: f64) -> f32 {
    // Positions within a few thousand points: single precision is plenty.
    #[allow(clippy::cast_possible_truncation)]
    let share = share.clamp(0.0, 1.0) as f32;
    rect.min.x + share * rect.width()
}

/// What the timeline shows.
struct Marks<'a> {
    rect: Rect,
    duration: f64,
    cuts: &'a [Cut],
    curve: &'a ScoreCurve,
    detect: &'a DetectParams,
    kills: &'a [f64],
    /// The playhead.
    time: f64,
}

impl Marks<'_> {
    fn paint(&self, canvas: &Painter, p: &Palette) {
        let inner = plot(self.rect);
        let x = |t: f64| across(inner, t / self.duration);
        for cut in self.cuts {
            let block = Rect::from_x_y_ranges(x(cut.start)..=x(cut.end), inner.y_range());
            if cut.enabled {
                canvas.rect_filled(block, CornerRadius::same(3), GREEN.gamma_multiply(0.28));
                canvas.rect_stroke(block, 3.0, Stroke::new(1.0, GREEN), StrokeKind::Inside);
            } else {
                canvas.rect_stroke(block, 3.0, Stroke::new(1.0, p.pale), StrokeKind::Inside);
                let across = [block.left_bottom(), block.right_top()];
                canvas.line_segment(across, Stroke::new(1.0, p.pale));
            }
        }
        // Scores lie between 0 and 1.
        #[allow(clippy::cast_possible_truncation)]
        let y = |score: f64| inner.max.y - score.clamp(0.0, 1.0) as f32 * inner.height();
        for (level, ink) in [
            (self.detect.high_threshold, p.soft),
            (self.detect.low_threshold, p.pale),
        ] {
            let ends = [pos2(inner.min.x, y(level)), pos2(inner.max.x, y(level))];
            canvas.extend(Shape::dashed_line(&ends, Stroke::new(1.0, ink), 4.0, 4.0));
        }
        let points = self
            .curve
            .scores
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                // Sample indices are far below 2^52.
                #[allow(clippy::cast_precision_loss)]
                let at = i as f64 / f64::from(self.curve.scan_fps.max(1));
                pos2(x(at), y(f64::from(s)))
            })
            .collect();
        canvas.add(Shape::line(points, Stroke::new(1.2, p.text)));
        for &kill in self.kills {
            canvas.vline(x(kill), inner.y_range(), Stroke::new(1.5, RED));
            canvas.circle_filled(pos2(x(kill), inner.min.y + 3.0), 3.5, RED);
        }
        canvas.vline(
            x(self.time),
            self.rect.y_range(),
            Stroke::new(2.0, p.accent),
        );
    }
}

/// The passage holding `time`.
fn passage_at(cuts: &[Cut], time: f64) -> Option<usize> {
    cuts.iter().position(|c| c.start <= time && time <= c.end)
}

/// Moves one edge of passage `i`, without crossing its other edge or a neighbour.
/// Returns where the edge ended up.
fn move_edge(cuts: &mut [Cut], i: usize, end: bool, to: f64, duration: f64) -> f64 {
    let before = i.checked_sub(1).map_or(0.0, |j| cuts[j].end);
    let after = cuts.get(i + 1).map_or(duration, |c| c.start);
    let cut = &mut cuts[i];
    if end {
        // Not `clamp`: a passage squeezed between two others leaves no room.
        cut.end = to.max(cut.start + SHORTEST).min(after.max(cut.end));
        cut.end
    } else {
        cut.start = to.min(cut.end - SHORTEST).max(before.min(cut.start));
        cut.start
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_never_crosses_anything() {
        let cut = |start, end| Cut {
            start,
            end,
            enabled: true,
        };
        let mut cuts = [cut(1.0, 2.0), cut(4.0, 6.0), cut(8.0, 9.0)];
        assert_eq!(move_edge(&mut cuts, 1, false, 0.0, 10.0), 2.0);
        assert_eq!(move_edge(&mut cuts, 1, true, 99.0, 10.0), 8.0);
        assert_eq!(move_edge(&mut cuts, 1, true, 0.0, 10.0), 2.1);
        assert_eq!(move_edge(&mut cuts, 2, true, 99.0, 10.0), 10.0);
        assert_eq!(move_edge(&mut cuts, 0, false, -5.0, 10.0), 0.0);
        let mut tight = [cut(1.0, 1.05), cut(1.05, 2.0)];
        move_edge(&mut tight, 0, true, 0.0, 10.0);
        assert!(tight[0].end <= tight[1].start && tight[0].end > tight[0].start);
    }

    #[test]
    fn a_passage_cut_in_two_is_trimmed_on_either_side() {
        let whole = [Cut {
            start: 1.0,
            end: 9.0,
            enabled: true,
        }];
        assert!(split(&whole, 1.05).is_none() && split(&whole, 20.0).is_none());
        let mut cuts = split(&whole, 5.0).unwrap();
        assert_eq!((cuts[0].end, cuts[1].start, cuts[1].end), (5.0, 5.0, 9.0));
        let seam = grip_at(&cuts, 5.1, 0.2).unwrap();
        assert_eq!(seam, Grip::Seam(0));
        assert_eq!(grip_at(&cuts, 4.9, 0.2), Some(Grip::Seam(0)));
        assert_eq!(held(&cuts, seam, 5.0), None);
        assert_eq!(held(&cuts, seam, 4.0), Some((0, true)));
        assert_eq!(held(&cuts, seam, 6.0), Some((1, false)));
        move_edge(&mut cuts, 0, true, 4.0, 10.0);
        move_edge(&mut cuts, 1, false, 6.0, 10.0);
        assert_eq!((cuts[0].end, cuts[1].start), (4.0, 6.0));
        let end = Grip::Edge { cut: 0, end: true };
        assert_eq!(grip_at(&cuts, 4.1, 0.2), Some(end));
        assert_eq!(grip_at(&cuts, 5.0, 0.2), None);
    }
}
