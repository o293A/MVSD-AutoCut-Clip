//! The window: title bar, folder, clips and montage.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, Key, Modifiers, Rect, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, pos2, vec2,
};
use mvsd_autocut_core::montage::Fit;
use mvsd_autocut_core::paths::AppDirs;

use crate::audio::{Device, Speaker};
use crate::length_window::{LengthWindow, say};
use crate::session::{MAX_TARGET, MIN_TARGET, Notice, Scan, Session, Wake, Work};
use crate::theme::{self, Palette, WINDOW_RADIUS, bold, font};
use crate::titlebar;
use crate::viewer::Viewer;
use crate::widgets::{area, card, pill};
use crate::{LOGO, LOGO_SIDE};

const GAP: f32 = 12.0;
const ROW: f32 = 30.0;
const LIST: f32 = 360.0;

pub struct App {
    session: Session,
    viewer: Viewer,
    /// Keeps the sound card open.
    _device: Device,
    /// Theme, folder and level of the application, kept from one start to the next.
    settings: PathBuf,
    dark: bool,
    wake: Wake,
    logo: TextureHandle,
    pick_folder: bool,
    length: LengthWindow,
    /// The montage would be short and the user is being asked.
    confirm_short: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, dirs: AppDirs, folder: Option<PathBuf>) -> Self {
        theme::install_fonts(ctx);
        let settings = dirs.config.join("window.txt");
        // A missing or unreadable file only means the defaults.
        let saved = std::fs::read_to_string(&settings).unwrap_or_default();
        let mut lines = saved.lines();
        let dark = lines.next() != Some("light");
        let remembered = lines.next().filter(|l| !l.is_empty()).map(PathBuf::from);
        let volume = lines
            .next()
            .and_then(|l| l.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map_or(1.0, |v| v.clamp(0.0, 1.0));
        let muted = lines.next() == Some("muted");
        let target = lines
            .next()
            .and_then(|l| l.parse::<f64>().ok())
            .filter(|t| t.is_finite())
            .map_or(60.0, |t| t.clamp(MIN_TARGET, MAX_TARGET));
        let fit = if lines.next() == Some("atmost") {
            Fit::AtMost
        } else {
            Fit::Around
        };
        let (device, speaker): (Device, Speaker) = Device::open();
        theme::apply(ctx, dark);
        let repaint = ctx.clone();
        let wake: Wake = Arc::new(move || repaint.request_repaint());
        let mut app = App {
            session: Session::new(dirs),
            viewer: Viewer::new(speaker, volume, muted),
            _device: device,
            settings,
            dark,
            wake,
            logo: logo(ctx),
            pick_folder: false,
            length: LengthWindow::default(),
            confirm_short: false,
        };
        app.session.set_length(target, fit);
        if let Some(folder) = folder.or(remembered).filter(|f| f.is_dir()) {
            app.open(folder);
        }
        app
    }

    fn open(&mut self, folder: PathBuf) {
        self.confirm_short = false;
        self.viewer.close();
        self.session.open(folder, &self.wake);
        self.remember();
    }

    fn remember(&mut self) {
        let theme = if self.dark { "dark" } else { "light" };
        let folder = self.session.folder.as_deref().and_then(Path::to_str);
        let sound = if self.viewer.muted { "muted" } else { "sound" };
        let fit = if self.session.fit == Fit::AtMost {
            "atmost"
        } else {
            "around"
        };
        let text = format!(
            "{theme}\n{}\n{}\n{sound}\n{}\n{fit}\n",
            folder.unwrap_or_default(),
            self.viewer.volume,
            self.session.target()
        );
        let written = self
            .settings
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&self.settings, text));
        if let Err(error) = written {
            self.session.notice = Some(Notice {
                text: format!("Réglages non enregistrés : {error}"),
                error: true,
            });
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.session.receive(&self.wake);
        // Keys are the program's own: Tab and Space must not reach a focused button.
        // Except in a field being typed in.
        if !ctx.egui_wants_keyboard_input() {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.session.cancel();
            self.confirm_short = false;
        }
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .find(|p| p.is_dir())
        });
        if let Some(folder) = dropped {
            self.open(folder);
        }
        let p = theme::palette(self.dark);
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let window = ui.max_rect();
        let radius = if maximized { 0 } else { WINDOW_RADIUS };
        ui.painter().rect(
            window,
            CornerRadius::same(radius),
            p.back,
            Stroke::new(1.0, p.outline),
            StrokeKind::Inside,
        );
        let title = Rect::from_min_size(
            window.min + vec2(GAP, 6.0),
            vec2(window.width() - 2.0 * GAP, 44.0),
        );
        if titlebar::show(ui, title, &self.logo, self.dark, &p) {
            self.dark = !self.dark;
            theme::apply(&ctx, self.dark);
            self.remember();
        }
        let body = Rect::from_min_max(
            pos2(window.min.x + GAP, title.max.y + 4.0),
            window.max - Vec2::splat(GAP),
        );
        let folder = Rect::from_min_size(body.min, vec2(body.width(), 84.0));
        let montage = Rect::from_min_max(pos2(body.min.x, body.max.y - 126.0), body.max);
        let clips = Rect::from_min_max(
            pos2(body.min.x, folder.max.y + GAP),
            pos2(body.min.x + LIST, montage.min.y - GAP),
        );
        let player = Rect::from_min_max(
            pos2(clips.max.x + GAP, clips.min.y),
            pos2(body.max.x, clips.max.y),
        );
        self.folder_card(ui, folder, &p);
        let clicked = self.clips_card(ui, clips, &p);
        // Not while a montage moves the files.
        if let Some(index) = clicked
            && self.session.working().is_none()
        {
            self.viewer.open_clip(&self.session, index, &self.wake);
        }
        self.show_first_clip();
        self.viewer
            .show(ui, player, &mut self.session, &self.wake, &p);
        self.montage_card(ui, montage, &p);
        if self.length.show(&ctx, &mut self.session) {
            self.confirm_short = false;
            self.remember();
        }
        if std::mem::take(&mut self.viewer.settled) {
            self.remember();
        }
        titlebar::resizing(ui, window);
    }

    fn folder_card(&mut self, ui: &mut Ui, rect: Rect, p: &Palette) {
        let inner = card(ui, rect, "Dossier des clips", p);
        let exporting = matches!(self.session.working(), Some((Work::Exporting, _)));
        let mut at = pos2(inner.max.x, inner.min.y + 3.0);
        if pill(ui, &mut at, "Choisir un dossier", true, !exporting, p) {
            self.pick_folder = true;
        }
        let said = match self.session.fit {
            Fit::AtMost => format!("Durée : ≤ {}", say(self.session.target())),
            Fit::Around => format!("Durée : ≈ {}", say(self.session.target())),
        };
        if pill(ui, &mut at, &said, false, !exporting, p) {
            self.length.open = !self.length.open;
        }
        let known = self.session.folder.is_some();
        if pill(ui, &mut at, "Actualiser", false, known && !exporting, p) {
            self.confirm_short = false;
            self.session.notice = None;
            self.viewer.close();
            self.session.rescan(&self.wake);
        }
        let field = Rect::from_min_max(inner.min, pos2(at.x, inner.max.y));
        area(ui, field, p);
        let (text, ink) = match &self.session.folder {
            Some(folder) => (folder.display().to_string(), p.text),
            None => (
                "Choisissez le dossier qui contient vos clips, ou déposez-le ici.".to_owned(),
                p.soft,
            ),
        };
        line(ui, field.shrink2(vec2(12.0, 0.0)), &text, 13.0, ink);
    }

    /// The clip clicked, if any.
    fn clips_card(&self, ui: &mut Ui, rect: Rect, p: &Palette) -> Option<usize> {
        let inner = card(ui, rect, "Clips à la racine du dossier", p);
        area(ui, inner, p);
        let inner = inner.shrink(8.0);
        let Some(scan) = &self.session.scan else {
            let text = match self.session.working() {
                Some((Work::Scanning, _)) => "Analyse en cours…",
                _ => "Aucun clip analysé.",
            };
            line(ui, inner, text, 13.0, p.soft);
            return None;
        };
        let listing = scan.listing();
        let count = scan.clips.len() + scan.failures.len();
        if count == 0 {
            let text = "Aucun clip à la racine de ce dossier.";
            line(ui, inner, text, 13.0, p.soft);
            return None;
        }
        let selected = self.viewer.selected();
        let mut clicked = None;
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            ScrollArea::vertical()
                .auto_shrink(false)
                .show_rows(ui, ROW, count, |ui, rows| {
                    for i in rows {
                        let size = vec2(ui.available_width(), ROW);
                        let (row, response) = ui.allocate_exact_size(size, Sense::click());
                        // Unreadable files come after the clips.
                        let index = listing.get(i).copied().unwrap_or(i);
                        if selected == Some(index) {
                            ui.painter()
                                .rect_filled(row, CornerRadius::same(6), p.selection);
                        } else if response.hovered() {
                            ui.painter().rect_filled(row, CornerRadius::same(6), p.card);
                        }
                        clip_row(ui, row.shrink2(vec2(6.0, 0.0)), scan, index, p);
                        let hint = match scan.failures.get(index.wrapping_sub(scan.clips.len())) {
                            Some((_, reason)) => format!("{} : {reason}", name_of(scan, index)),
                            None => name_of(scan, index),
                        };
                        if response.on_hover_text(hint).clicked() && index < scan.clips.len() {
                            clicked = Some(index);
                        }
                    }
                });
        });
        clicked
    }

    /// The player is never left empty once clips are there.
    fn show_first_clip(&mut self) {
        if self.viewer.selected().is_some()
            || self.viewer.error.is_some()
            || self.session.working().is_some()
        {
            return;
        }
        let first = self
            .session
            .scan
            .as_ref()
            .and_then(|s| s.listing().first().copied());
        if let Some(index) = first {
            self.viewer.open_clip(&self.session, index, &self.wake);
        }
    }

    /// Closes the player first: an open file cannot be moved.
    fn make(&mut self) {
        self.confirm_short = false;
        self.viewer.close();
        self.session.make(&self.wake);
    }

    fn montage_card(&mut self, ui: &mut Ui, rect: Rect, p: &Palette) {
        let number = self.session.number.clone();
        let title = match &number {
            Ok(n) => format!("Montage n° {n}"),
            Err(_) => "Montage".to_owned(),
        };
        let inner = card(ui, rect, &title, p);
        let top = Rect::from_min_size(inner.min, vec2(inner.width(), 28.0));
        let working = self.session.working();
        let planned = self.session.scan.as_ref().map(Scan::duration);
        let target = self.session.preset.output.target_duration;
        let mut at = pos2(top.max.x, top.min.y);
        let status = match (working, planned) {
            (Some((work, done)), _) => {
                if pill(ui, &mut at, "Annuler", false, true, p) {
                    self.session.cancel();
                }
                let what = match work {
                    Work::Scanning => "Analyse des clips",
                    Work::Exporting => "Création du montage",
                };
                format!("{what} : {:.0} %", done * 100.0)
            }
            (None, Some(length))
                if length > 0.0
                    && length < target - 1e-6
                    && self.session.fit == Fit::Around
                    && self.confirm_short =>
            {
                if pill(ui, &mut at, "Non", false, true, p) {
                    self.confirm_short = false;
                }
                if pill(ui, &mut at, "Créer quand même", true, true, p) {
                    self.make();
                }
                format!("Seulement {} sur {}.", clock(length), clock(target))
            }
            (None, length) => {
                // Corrections made since may have changed what was being asked.
                self.confirm_short = false;
                let ready = length.is_some_and(|l| l > 0.0) && number.is_ok();
                if pill(ui, &mut at, "Créer le montage", true, ready, p) {
                    if self.session.fit == Fit::Around && length.is_some_and(|l| l < target - 1e-6)
                    {
                        self.confirm_short = true;
                    } else {
                        self.make();
                    }
                }
                let fit = self.session.fit;
                let target = self.session.target();
                self.session
                    .scan
                    .as_ref()
                    .map_or_else(String::new, |s| summary(s, fit, target))
            }
        };
        let room = Rect::from_min_max(top.min + vec2(8.0, 0.0), pos2(at.x, top.max.y));
        line(ui, room, &status, 13.0, p.text);
        let bar = Rect::from_min_size(pos2(inner.min.x, top.max.y + 8.0), vec2(inner.width(), 8.0));
        ui.painter().rect_filled(bar, CornerRadius::same(4), p.area);
        if let Some((_, done)) = working {
            // from 0 to 1
            #[allow(clippy::cast_possible_truncation)]
            let width = bar.width() * done as f32;
            let filled = Rect::from_min_size(bar.min, vec2(width, bar.height()));
            ui.painter()
                .rect_filled(filled, CornerRadius::same(4), p.accent);
        }
        let message = Rect::from_min_max(pos2(inner.min.x + 8.0, bar.max.y + 6.0), inner.max);
        let (text, ink) = match (&self.session.notice, &number) {
            (_, Err(error)) => (error.as_str(), p.error),
            (Some(notice), _) => (
                notice.text.as_str(),
                if notice.error { p.error } else { p.text },
            ),
            (None, _) => (
                "La vidéo va dans « sortie ». Les clips utilisés sont déplacés dans un dossier \
                 portant le numéro du montage.",
                p.soft,
            ),
        };
        ui.scope_builder(UiBuilder::new().max_rect(message), |ui| {
            ui.set_clip_rect(message);
            let label = egui::RichText::new(text).font(font(12.5)).color(ink);
            ui.add(egui::Label::new(label).wrap()).on_hover_text(text);
        });
    }
}

fn logo(ctx: &egui::Context) -> TextureHandle {
    let side = usize::from(LOGO_SIDE);
    let image = ColorImage::from_rgba_unmultiplied([side, side], LOGO);
    // Mipmaps: it is shown much smaller than it is.
    let options = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("logo", image, options)
}

/// One line of text, cut where the rectangle ends.
fn line(ui: &Ui, rect: Rect, text: &str, size: f32, ink: Color32) {
    ui.painter().with_clip_rect(rect).text(
        pos2(rect.min.x, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font(size),
        ink,
    );
}

/// File name of row `index`: a clip, or after them an unreadable file.
fn name_of(scan: &Scan, index: usize) -> String {
    let path = scan.clips.get(index).map_or_else(
        || &scan.failures[index - scan.clips.len()].0,
        |clip| &clip.path,
    );
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn clip_row(ui: &Ui, row: Rect, scan: &Scan, index: usize, p: &Palette) {
    let used = index < scan.clips.len() && scan.used(index);
    let (detail, state, ink) = if let Some(clip) = scan.clips.get(index) {
        let kills = scan.kills(index).len();
        let edited = if scan.edits[index].is_empty() {
            ""
        } else {
            " ✎"
        };
        let detail = format!("{} · {kills} kill(s){edited}", clock(clip.media.duration));
        let (state, ink) = if used {
            ("montage", p.text)
        } else if kills == 0 {
            ("aucun kill", p.pale)
        } else if scan.edits[index]
            .cuts
            .as_ref()
            .is_some_and(|cuts| cuts.iter().all(|c| !c.enabled))
        {
            ("désactivé", p.pale)
        } else {
            ("plus tard", p.soft)
        };
        (detail, state, ink)
    } else {
        // The reason is long: it is shown under the pointer.
        ("voir au survol".to_owned(), "illisible", p.error)
    };
    ui.painter()
        .hline(row.x_range(), row.max.y, Stroke::new(1.0, p.line));
    let split = row.max.x - 175.0;
    let left = Rect::from_min_max(row.min, pos2(split - 8.0, row.max.y));
    line(ui, left, &name_of(scan, index), 13.0, ink);
    let middle = Rect::from_min_max(pos2(split, row.min.y), pos2(row.max.x - 70.0, row.max.y));
    line(ui, middle, &detail, 12.0, p.soft);
    ui.painter().text(
        pos2(row.max.x, row.center().y),
        Align2::RIGHT_CENTER,
        state,
        if used { bold(12.0) } else { font(12.0) },
        ink,
    );
}

fn summary(scan: &Scan, fit: Fit, target: f64) -> String {
    let Some(video) = scan
        .timeline
        .videos
        .first()
        .filter(|v| !v.segments.is_empty())
    else {
        // Clips with kills, but none that fits in the length asked for.
        if fit == Fit::AtMost && (0..scan.clips.len()).any(|i| !scan.kills(i).is_empty()) {
            return format!(
                "Aucun clip ne tient en {} : allongez la durée.",
                say(target)
            );
        }
        return "Aucun kill détecté : rien à monter.".to_owned();
    };
    let used = (0..scan.clips.len()).filter(|&i| scan.used(i)).count();
    format!(
        "Durée : {} · clips : {used} · kills : {}",
        clock(video.duration()),
        video.kill_count()
    )
}

/// `m:ss`, or `h:mm:ss` from an hour.
fn clock(seconds: f64) -> String {
    // Durations are positive and short.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let seconds = seconds.round() as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.pick_folder) {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Dossier des clips")
                .set_parent(frame);
            if let Some(folder) = &self.session.folder {
                dialog = dialog.set_directory(folder);
            }
            if let Some(folder) = dialog.pick_folder() {
                self.open(folder);
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let rect = ui.max_rect();
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| self.draw(ui));
        if self.pick_folder {
            ui.ctx().request_repaint();
        }
    }

    /// Transparent behind: only the drawn rounded corners show.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}
