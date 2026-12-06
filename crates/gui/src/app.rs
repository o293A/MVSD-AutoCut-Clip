//! The window: title bar, folder, clips and montage.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Key, Modifiers, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, pos2, vec2,
};
use mvsd_autocut_core::montage::Fit;
use mvsd_autocut_core::paths::AppDirs;

use crate::audio::{Device, Speaker};
use crate::length_window::{LengthWindow, say};
use crate::session::{
    MAX_TARGET, MIN_TARGET, Notice, Scan, Session, Source, Wake, Work, check_list,
};
use crate::theme::{self, Palette, WINDOW_RADIUS, bold, font};
use crate::titlebar;
use crate::viewer::Viewer;
use crate::widgets::{area, card, pill};
use crate::{LOGO, LOGO_SIDE};

const GAP: f32 = 12.0;
const ROW: f32 = 30.0;
const LIST: f32 = 360.0;
/// The clips of a list, kept next to the settings.
const PROJECT: &str = "project.txt";

/// The file dialog to open next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    None,
    Folder,
    Files,
}

/// Which page is shown: the choice of the clips, their length, or the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Choose,
    Length,
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Clips drawn at random from a folder.
    Random,
    /// Clips chosen one by one.
    List,
}

/// What is chosen on the way to a project.
struct Wizard {
    mode: Option<Mode>,
    folder: Option<PathBuf>,
    files: Vec<PathBuf>,
    length: f64,
    fit: Fit,
    /// Why the last choice was refused.
    error: Option<String>,
    /// How the length is typed.
    units: LengthWindow,
}

impl Wizard {
    fn new(length: f64, fit: Fit) -> Self {
        Self {
            mode: None,
            folder: None,
            files: Vec::new(),
            length,
            fit,
            error: None,
            units: LengthWindow::default(),
        }
    }

    fn source(&self) -> Option<Source> {
        match self.mode? {
            Mode::Random => self.folder.clone().map(Source::Folder),
            Mode::List => (!self.files.is_empty()).then(|| Source::List(self.files.clone())),
        }
    }
}

pub struct App {
    stage: Stage,
    wizard: Wizard,
    dialog: Dialog,
    /// Row of the list being dragged.
    drag: Option<usize>,
    /// The list as last written to the settings.
    saved_list: Option<Vec<PathBuf>>,
    session: Session,
    viewer: Viewer,
    /// Keeps the sound card open.
    _device: Device,
    /// Theme, folder and level of the application, kept from one start to the next.
    settings: PathBuf,
    dark: bool,
    wake: Wake,
    logo: TextureHandle,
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
        let listed = lines.next() == Some("list");
        let (device, speaker): (Device, Speaker) = Device::open();
        theme::apply(ctx, dark);
        let repaint = ctx.clone();
        let wake: Wake = Arc::new(move || repaint.request_repaint());
        let list = if listed {
            let text = std::fs::read_to_string(dirs.config.join(PROJECT)).unwrap_or_default();
            check_list(text.lines().map(PathBuf::from).collect()).ok()
        } else {
            None
        };
        let mut app = App {
            stage: Stage::Choose,
            wizard: Wizard::new(target, fit),
            dialog: Dialog::None,
            drag: None,
            saved_list: None,
            session: Session::new(dirs),
            viewer: Viewer::new(speaker, volume, muted),
            _device: device,
            settings,
            dark,
            wake,
            logo: logo(ctx),
            length: LengthWindow::default(),
            confirm_short: false,
        };
        app.session.set_length(target, fit);
        // A project that was kept is taken up again; otherwise, the first page.
        let source = match (folder.filter(|f| f.is_dir()), list) {
            (Some(folder), _) => Some(Source::Folder(folder)),
            (None, Some(files)) => Some(Source::List(files)),
            (None, None) => remembered.filter(|f| f.is_dir()).map(Source::Folder),
        };
        if let Some(source) = source {
            app.start(source, (target, fit));
        }
        app
    }

    /// Starts a project on `source`, with the length asked for.
    fn start(&mut self, source: Source, length: (f64, Fit)) {
        self.confirm_short = false;
        self.viewer.close();
        if self.session.begin(source, length, &self.wake) {
            self.stage = Stage::Project;
            self.remember();
        }
    }

    /// Back to the first page, to choose a new project.
    fn restart(&mut self) {
        self.viewer.close();
        self.wizard = Wizard::new(self.session.target(), self.session.fit);
        self.stage = Stage::Choose;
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
        let listed = self.session.list.is_some();
        let text = format!(
            "{theme}\n{}\n{}\n{sound}\n{}\n{fit}\n{}\n",
            if listed {
                ""
            } else {
                folder.unwrap_or_default()
            },
            self.viewer.volume,
            self.session.target(),
            if listed { "list" } else { "random" }
        );
        let files = self.session.list.as_ref().map(|l| {
            l.iter()
                .filter_map(|f| f.to_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
        self.saved_list.clone_from(&self.session.list);
        let written = self
            .settings
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&self.settings, text))
            .and_then(|()| match files {
                Some(files) => std::fs::write(self.settings.with_file_name(PROJECT), files),
                None => Ok(()),
            });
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
            match self.stage {
                Stage::Choose => {
                    self.wizard.mode = Some(Mode::Random);
                    self.wizard.folder = Some(folder);
                    self.wizard.error = None;
                }
                Stage::Project if self.session.working().is_none() => {
                    let length = (self.session.target(), self.session.fit);
                    self.start(Source::Folder(folder), length);
                }
                _ => {}
            }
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
        if self.stage == Stage::Project {
            self.project(ui, body, &p);
        } else {
            self.wizard_page(ui, body, &p);
        }
        if self.length.show(&ctx, &mut self.session) {
            self.confirm_short = false;
            self.remember();
        }
        if std::mem::take(&mut self.viewer.settled) || self.session.list != self.saved_list {
            self.remember();
        }
        titlebar::resizing(ui, window);
    }

    /// The window of a project: folder, clips, player and montage.
    fn project(&mut self, ui: &mut Ui, body: Rect, p: &Palette) {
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
        self.folder_card(ui, folder, p);
        let action = self.clips_card(ui, clips, p);
        // Not while a montage moves the files.
        if self.session.working().is_none() {
            match action {
                Row::Open(index) => self.viewer.open_clip(&self.session, index, &self.wake),
                Row::Move(from, to) => {
                    self.session.move_clip(from, to);
                    // The player shows the same clip, wherever it now stands.
                    self.confirm_short = false;
                }
                Row::None => {}
            }
        }
        self.show_first_clip();
        self.viewer
            .show(ui, player, &mut self.session, &self.wake, p);
        self.montage_card(ui, montage, p);
    }

    /// The pages before a project: how the clips are chosen, then the length.
    fn wizard_page(&mut self, ui: &mut Ui, body: Rect, p: &Palette) {
        let size = vec2(body.width().min(820.0), 440.0_f32.min(body.height()));
        let rect = Rect::from_center_size(body.center(), size);
        let length = self.stage == Stage::Length;
        let inner = card(
            ui,
            rect,
            if length {
                "Durée du montage"
            } else {
                "Nouveau projet"
            },
            p,
        );
        let inner = inner.shrink2(vec2(8.0, 4.0));
        let mut at = pos2(inner.max.x, inner.max.y - 28.0);
        if length {
            if pill(ui, &mut at, "Terminer", true, true, p)
                && let Some(source) = self.wizard.source()
            {
                let asked = (self.wizard.length, self.wizard.fit);
                self.start(source, asked);
            }
            if pill(ui, &mut at, "Retour", false, true, p) {
                self.stage = Stage::Choose;
            }
            self.length_page(ui, inner, p);
            return;
        }
        let ready = self.wizard.source().is_some();
        if pill(ui, &mut at, "Suivant", true, ready, p) {
            self.stage = Stage::Length;
        }
        if self.session.folder.is_some() && pill(ui, &mut at, "Annuler", false, true, p) {
            self.stage = Stage::Project;
        }
        self.choose_page(ui, inner, p);
    }

    fn length_page(&mut self, ui: &mut Ui, inner: Rect, p: &Palette) {
        let what = match self.wizard.mode {
            Some(Mode::List) => format!(
                "{} clips choisis, pris dans l'ordre de la liste jusqu'à la durée voulue.",
                self.wizard.files.len()
            ),
            _ => "Les clips sont tirés au hasard jusqu'à la durée voulue.".to_owned(),
        };
        let top = Rect::from_min_size(inner.min + vec2(0.0, 6.0), vec2(inner.width(), 24.0));
        line(ui, top, &what, 13.0, p.soft);
        let room = Rect::from_min_max(
            pos2(inner.min.x, top.max.y + 12.0),
            pos2(inner.max.x, inner.max.y - 40.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| {
            let (mut length, mut fit) = (self.wizard.length, self.wizard.fit);
            self.wizard.units.body(ui, (&mut length, &mut fit), None);
            self.wizard.length = length.clamp(MIN_TARGET, MAX_TARGET);
            self.wizard.fit = fit;
        });
    }

    fn choose_page(&mut self, ui: &mut Ui, inner: Rect, p: &Palette) {
        let prompt = Rect::from_min_size(inner.min + vec2(0.0, 4.0), vec2(inner.width(), 26.0));
        ui.painter().text(
            pos2(prompt.min.x, prompt.center().y),
            Align2::LEFT_CENTER,
            "Comment voulez-vous choisir les clips du montage ?",
            bold(15.0),
            p.text,
        );
        let top = prompt.max.y + 10.0;
        let width = (inner.width() - GAP) / 2.0;
        let options = [
            (
                Mode::Random,
                "Clips tirés au hasard",
                "Vous choisissez un dossier : l'application tire les clips au hasard, \
                 jusqu'à la durée voulue.",
            ),
            (
                Mode::List,
                "Liste de clips",
                "Vous choisissez les clips voulus, puis leur ordre : ils sont pris dans cet \
                 ordre, jusqu'à la durée voulue.",
            ),
        ];
        for (i, (mode, title, text)) in options.into_iter().enumerate() {
            // Two cards side by side.
            #[allow(clippy::cast_precision_loss)]
            let left = inner.min.x + i as f32 * (width + GAP);
            let rect = Rect::from_min_size(pos2(left, top), vec2(width, 132.0));
            if option(ui, rect, (title, text), self.wizard.mode == Some(mode), p) {
                self.wizard.mode = Some(mode);
                self.wizard.error = None;
            }
        }
        let row = Rect::from_min_size(
            pos2(inner.min.x, top + 132.0 + 22.0),
            vec2(inner.width(), 40.0),
        );
        let mut at = pos2(row.max.x - 6.0, row.min.y + 6.0);
        let (action, text) = match self.wizard.mode {
            None => (
                None,
                "Choisissez l'une des deux façons ci-dessus.".to_owned(),
            ),
            Some(Mode::Random) => (
                Some("Choisir un dossier"),
                self.wizard.folder.as_ref().map_or_else(
                    || "Aucun dossier choisi. Choisissez-le ou déposez-le ici.".to_owned(),
                    |f| f.display().to_string(),
                ),
            ),
            Some(Mode::List) => (Some("Choisir les clips"), listed(&self.wizard.files)),
        };
        if let Some(label) = action
            && pill(ui, &mut at, label, true, true, p)
        {
            match self.wizard.mode {
                Some(Mode::List) => self.dialog = Dialog::Files,
                _ => self.dialog = Dialog::Folder,
            }
        }
        let field = Rect::from_min_max(row.min, pos2(at.x, row.max.y));
        area(ui, field, p);
        let ink = if self.wizard.mode.is_some() {
            p.text
        } else {
            p.soft
        };
        line(ui, field.shrink2(vec2(12.0, 0.0)), &text, 13.0, ink);
        if let Some(error) = &self.wizard.error {
            let below = Rect::from_min_size(
                pos2(inner.min.x + 4.0, row.max.y + 8.0),
                vec2(inner.width(), 22.0),
            );
            line(ui, below, error, 12.5, p.error);
        }
    }

    fn folder_card(&mut self, ui: &mut Ui, rect: Rect, p: &Palette) {
        let listed = self.session.list.is_some();
        let inner = card(
            ui,
            rect,
            if listed {
                "Liste de clips"
            } else {
                "Dossier des clips"
            },
            p,
        );
        let exporting = matches!(self.session.working(), Some((Work::Exporting, _)));
        let mut at = pos2(inner.max.x, inner.min.y + 3.0);
        if pill(ui, &mut at, "Nouveau projet", true, !exporting, p) {
            self.restart();
        }
        // The length is only asked for again when the clips are drawn.
        if !listed {
            let said = match self.session.fit {
                Fit::AtMost => format!("Durée : ≤ {}", say(self.session.target())),
                Fit::Around => format!("Durée : ≈ {}", say(self.session.target())),
            };
            if pill(ui, &mut at, &said, false, !exporting, p) {
                self.length.open = !self.length.open;
            }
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
        let text = match (&self.session.list, &self.session.folder) {
            (Some(files), Some(folder)) => format!(
                "{} clips · montage et clips rangés dans {}",
                files.len(),
                folder.display()
            ),
            (None, Some(folder)) => folder.display().to_string(),
            _ => "Aucun projet.".to_owned(),
        };
        let ink = if self.session.folder.is_some() {
            p.text
        } else {
            p.soft
        };
        line(ui, field.shrink2(vec2(12.0, 0.0)), &text, 13.0, ink);
    }

    /// What the list says when it has no clip.
    fn empty_list(&self) -> &'static str {
        match (
            self.session.working(),
            &self.session.scan,
            &self.session.list,
        ) {
            (Some((Work::Scanning, _)), _, _) => "Analyse en cours…",
            (_, None, _) => "Aucun clip analysé.",
            (_, Some(_), Some(_)) => "Tous les clips de la liste ont été montés.",
            (_, Some(_), None) => "Aucun clip à la racine de ce dossier.",
        }
    }

    /// What was done in the list of clips.
    fn clips_card(&mut self, ui: &mut Ui, rect: Rect, p: &Palette) -> Row {
        let title = if self.session.list.is_some() {
            "Clips de la liste"
        } else {
            "Clips à la racine du dossier"
        };
        let inner = card(ui, rect, title, p);
        ui.painter().text(
            pos2(rect.max.x - 18.0, rect.min.y + 20.0),
            Align2::RIGHT_CENTER,
            "Glisser pour ordonner",
            font(11.5),
            p.soft,
        );
        area(ui, inner, p);
        let inner = inner.shrink(8.0);
        let listing = self.session.scan.as_ref().map(Scan::listing);
        let count = self
            .session
            .scan
            .as_ref()
            .map_or(0, |s| s.clips.len() + s.failures.len());
        let (Some(scan), Some(listing)) = (&self.session.scan, listing) else {
            line(ui, inner, self.empty_list(), 13.0, p.soft);
            return Row::None;
        };
        if count == 0 {
            line(ui, inner, self.empty_list(), 13.0, p.soft);
            return Row::None;
        }
        let selected = self.viewer.selected();
        let movable = self.session.working().is_none();
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mut drag = self.drag.filter(|_| movable);
        let mut action = Row::None;
        // Rows on screen, for finding the one under the pointer.
        let mut shown: Vec<(usize, Rect)> = Vec::new();
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            if drag.is_some() {
                autoscroll(ui, inner, pointer);
            }
            ScrollArea::vertical()
                .auto_shrink(false)
                .show_rows(ui, ROW, count, |ui, rows| {
                    for i in rows {
                        let size = vec2(ui.available_width(), ROW);
                        // Unreadable files come after the clips, and stay there.
                        let index = listing.get(i).copied().unwrap_or(i);
                        let is_clip = index < scan.clips.len();
                        let sense = if movable && is_clip {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        };
                        let (row, response) = ui.allocate_exact_size(size, sense);
                        shown.push((i, row));
                        if response.drag_started() {
                            drag = Some(i);
                        }
                        if drag == Some(i) {
                            ui.painter()
                                .rect_filled(row, CornerRadius::same(6), p.hover);
                        } else if selected == Some(index) {
                            ui.painter()
                                .rect_filled(row, CornerRadius::same(6), p.selection);
                        } else if response.hovered() {
                            ui.painter().rect_filled(row, CornerRadius::same(6), p.card);
                        }
                        let mut text = row.shrink2(vec2(6.0, 0.0));
                        if movable && is_clip {
                            grip(ui, row.min + vec2(11.0, ROW / 2.0), p);
                            text.min.x += 16.0;
                        }
                        clip_row(ui, text, scan, index, p);
                        let hint = hint_of(scan, index);
                        let response = if movable && is_clip {
                            response.on_hover_cursor(CursorIcon::Grab)
                        } else {
                            response
                        };
                        if response.on_hover_text(hint).clicked() && is_clip {
                            action = Row::Open(index);
                        }
                    }
                });
        });
        if let Some(from) = drag {
            let last = scan.clips.len().saturating_sub(1);
            let target = drop_row(ui, inner, pointer, &shown, (from, last), p);
            if ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
                if let Some(to) = target.filter(|&to| to != from) {
                    action = Row::Move(from, to);
                }
                drag = None;
            }
        }
        self.drag = drag;
        action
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
                    && self.session.list.is_none()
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
                    let short = length.is_some_and(|l| l < target - 1e-6);
                    if self.session.fit == Fit::Around && self.session.list.is_none() && short {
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

/// The name of row `index`, with the reason when the file cannot be read.
fn hint_of(scan: &Scan, index: usize) -> String {
    match scan.failures.get(index.wrapping_sub(scan.clips.len())) {
        Some((_, reason)) => format!("{} : {reason}", name_of(scan, index)),
        None => name_of(scan, index),
    }
}

/// What the list view asked for.
enum Row {
    None,
    /// Show this clip (index in the scan).
    Open(usize),
    /// Move row `.0` of the list to row `.1`.
    Move(usize, usize),
}

/// A choice between ways of working, as a large button; true when clicked.
fn option(ui: &mut Ui, rect: Rect, (title, text): (&str, &str), chosen: bool, p: &Palette) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with(title), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let back = if chosen || response.hovered() {
        p.selection
    } else {
        p.area
    };
    let edge = if chosen {
        Stroke::new(2.0, p.accent)
    } else {
        Stroke::new(1.0, p.outline)
    };
    ui.painter()
        .rect(rect, CornerRadius::same(10), back, edge, StrokeKind::Inside);
    ui.painter().text(
        rect.min + vec2(18.0, 24.0),
        Align2::LEFT_CENTER,
        title,
        bold(15.0),
        p.text,
    );
    let ink = if chosen { p.text } else { p.soft };
    let galley = ui
        .painter()
        .layout(text.to_owned(), font(13.0), ink, rect.width() - 36.0);
    ui.painter()
        .galley(rect.min + vec2(18.0, 46.0), galley, ink);
    response.clicked()
}

/// Near the top or bottom of the list, a dragged row makes it move by itself.
fn autoscroll(ui: &mut Ui, inner: Rect, pointer: Option<egui::Pos2>) {
    let Some(pos) = pointer else { return };
    let push = if pos.y < inner.min.y + 24.0 {
        10.0
    } else if pos.y > inner.max.y - 24.0 {
        -10.0
    } else {
        return;
    };
    ui.scroll_with_delta(vec2(0.0, push));
    ui.ctx().request_repaint();
}

/// Where a dragged row would land: the row under the pointer, with a line
/// showing the place; the ends of the list when the pointer is above or below.
fn drop_row(
    ui: &Ui,
    inner: Rect,
    pointer: Option<egui::Pos2>,
    shown: &[(usize, Rect)],
    (from, last): (usize, usize),
    p: &Palette,
) -> Option<usize> {
    let pos = pointer?;
    let under = shown
        .iter()
        .find(|(_, r)| pos.y >= r.min.y && pos.y < r.max.y)
        .map(|&(i, _)| i);
    let beyond = if pos.y < inner.min.y {
        Some(0)
    } else if pos.y > inner.max.y {
        Some(last)
    } else {
        None
    };
    let to = under.or(beyond)?.min(last);
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    ui.ctx().request_repaint();
    if let Some(&(_, row)) = shown.iter().find(|&&(i, _)| i == to) {
        let y = if to < from { row.min.y } else { row.max.y };
        ui.painter()
            .with_clip_rect(inner)
            .hline(row.x_range(), y, Stroke::new(2.0, p.accent));
    }
    Some(to)
}

/// Six dots, to show that a row can be taken.
fn grip(ui: &Ui, center: egui::Pos2, p: &Palette) {
    for dx in [-2.5, 2.5] {
        for dy in [-5.0, 0.0, 5.0] {
            ui.painter()
                .circle_filled(center + vec2(dx, dy), 1.2, p.pale);
        }
    }
}

/// The names of the files chosen, as one line.
fn listed(files: &[PathBuf]) -> String {
    if files.is_empty() {
        return "Aucun clip choisi.".to_owned();
    }
    let names: Vec<String> = files
        .iter()
        .filter_map(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    format!("{} clips : {}", files.len(), names.join(", "))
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
        let asked = std::mem::replace(&mut self.dialog, Dialog::None);
        if asked == Dialog::Folder {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Dossier des clips")
                .set_parent(frame);
            if let Some(folder) = &self.wizard.folder {
                dialog = dialog.set_directory(folder);
            }
            if let Some(folder) = dialog.pick_folder() {
                self.wizard.folder = Some(folder);
                self.wizard.error = None;
            }
        }
        if asked == Dialog::Files {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Clips du montage")
                .add_filter("Vidéos", &["mp4", "mov", "mkv", "webm", "avi"])
                .set_parent(frame);
            if let Some(file) = self.wizard.files.first().and_then(|f| f.parent()) {
                dialog = dialog.set_directory(file);
            }
            if let Some(files) = dialog.pick_files() {
                match check_list(files) {
                    Ok(files) => {
                        self.wizard.files = files;
                        self.wizard.error = None;
                    }
                    Err(error) => self.wizard.error = Some(error),
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let rect = ui.max_rect();
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| self.draw(ui));
        // What a click changed is only drawn by a further frame: without one the
        // window would show the old page until the pointer moves again.
        if self.dialog != Dialog::None || ui.input(|i| !i.events.is_empty()) {
            ui.ctx().request_repaint();
        }
    }

    /// Transparent behind: only the drawn rounded corners show.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}
