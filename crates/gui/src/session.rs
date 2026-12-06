//! What the window works on: the chosen folder, its analysis, and the montage.
//! Long work runs on a thread; nothing here draws.

use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use mvsd_autocut_core::Error;
use mvsd_autocut_core::cache::Cache;
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::detect::Detector;
use mvsd_autocut_core::edits::Edits;
use mvsd_autocut_core::ffmpeg::Tools;
use mvsd_autocut_core::library::{Event, analyze_all, compare_clips, is_video, list_videos};
use mvsd_autocut_core::model::{ClipInfo, ScoreCurve, Timeline, VideoPlan};
use mvsd_autocut_core::montage::{self, Fit, Job, Montage};
use mvsd_autocut_core::params::PerfParams;
use mvsd_autocut_core::paths::AppDirs;
use mvsd_autocut_core::plan::ClipKills;
use mvsd_autocut_core::preset::Preset;

/// Shortest and longest montage that can be asked for, in seconds.
pub const MIN_TARGET: f64 = 10.0;
pub const MAX_TARGET: f64 = 3600.0;

/// Asks the window to draw again.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The analysed clips at the root of the folder, and the montage they would make.
#[derive(Debug, Clone)]
pub struct Scan {
    pub clips: Vec<ClipInfo>,
    pub curves: Vec<ScoreCurve>,
    /// Kills found in each clip, and the corrections made to them.
    pub detected: Vec<Vec<f64>>,
    pub edits: Vec<Edits>,
    /// The order the clips are taken in: drawn at random, or as listed; the
    /// user can change it.
    order: Vec<usize>,
    pub failures: Vec<(PathBuf, String)>,
    pub timeline: Timeline,
}

impl Scan {
    /// The kills in force in clip `index`.
    pub fn kills(&self, index: usize) -> &[f64] {
        self.edits[index].kills(&self.detected[index])
    }

    /// Plans the montage again, with the same random order.
    pub fn replan(&mut self, preset: &Preset, fit: Fit) {
        let kills: Vec<ClipKills> = self
            .clips
            .iter()
            .zip(&self.detected)
            .zip(&self.edits)
            .map(|((clip, detected), edits)| edits.apply(clip.media.duration, detected))
            .collect();
        let target = preset.output.target_duration;
        self.timeline = montage::select_in(&kills, &self.order, &preset.cut, target, fit);
    }

    /// Length of the planned montage, in seconds.
    pub fn duration(&self) -> f64 {
        self.timeline
            .videos
            .first()
            .map_or(0.0, VideoPlan::duration)
    }

    /// Clip indices as listed: those of the montage first, in playing order, then
    /// the others in the order they would be taken.
    pub fn listing(&self) -> Vec<usize> {
        let mut order: Vec<usize> = self
            .timeline
            .videos
            .iter()
            .flat_map(|v| v.segments.iter().map(|s| s.clip))
            .collect();
        order.dedup();
        order.extend(self.order.iter().copied().filter(|&i| !self.used(i)));
        order
    }

    /// Whether clip `index` takes part in the planned montage.
    pub fn used(&self, index: usize) -> bool {
        self.timeline
            .videos
            .iter()
            .any(|v| v.segments.iter().any(|s| s.clip == index))
    }
}

/// Where the clips of a project come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// The clips at the root of a folder, drawn at random.
    Folder(PathBuf),
    /// Clips chosen one by one, in the order given.
    List(Vec<PathBuf>),
}

/// The files that can make a list: those that exist, once each, with names that
/// differ (they are filed away together), and not montages already made.
///
/// # Errors
/// Returns what is wrong, in French, if no file is left or two share a name.
pub fn check_list(files: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut kept: Vec<PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for file in files {
        let in_output = file
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n.eq_ignore_ascii_case(montage::OUTPUT_FOLDER));
        if !file.is_file() || !is_video(&file) || in_output {
            continue;
        }
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match names.iter().position(|n| *n == name) {
            Some(at) if kept[at] == file => {}
            Some(_) => {
                return Err(format!(
                    "Deux clips s'appellent « {name} » : ils ne peuvent pas être rangés ensemble."
                ));
            }
            None => {
                names.push(name);
                kept.push(file);
            }
        }
    }
    if kept.is_empty() {
        return Err("Aucun clip utilisable dans cette sélection.".to_owned());
    }
    Ok(kept)
}

enum Message {
    Progress(f64),
    Scanned(Result<Scan, String>),
    Made(Result<Montage, String>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Work {
    Scanning,
    Exporting,
}

struct Task {
    work: Work,
    done: f64,
    inbox: Receiver<Message>,
    cancel: CancelToken,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Task {
    /// Waits for the thread, so that temporary files are gone before leaving.
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            // A panic has already been reported by the closed channel.
            let _ = thread.join();
        }
    }
}

pub struct Notice {
    pub text: String,
    pub error: bool,
}

pub struct Session {
    dirs: AppDirs,
    pub preset: Preset,
    /// How the length of the montage relates to its target.
    pub fit: Fit,
    /// Where the montages and the filed clips go: the folder of the clips, or
    /// that of the first clip of the list.
    pub folder: Option<PathBuf>,
    /// The clips chosen one by one, in their order; none when drawn from a folder.
    pub list: Option<Vec<PathBuf>>,
    pub scan: Option<Scan>,
    pub notice: Option<Notice>,
    /// The number the next montage will get, as last read.
    pub number: Result<u64, String>,
    task: Option<Task>,
    /// Corrections to go back to, and those undone: each step is made of clips
    /// with their former state.
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// Clips and the state of their corrections.
type Step = Vec<(usize, Edits)>;

impl Session {
    pub fn new(dirs: AppDirs) -> Self {
        Self {
            number: next_number(&dirs),
            dirs,
            // The default preset; the size of its videos is that of the source.
            preset: {
                let mut preset = Preset::builtins().swap_remove(0);
                // Only the target counts here, and a short one must stay valid.
                preset.output.tolerance = 0.0;
                preset
            },
            fit: Fit::default(),
            folder: None,
            list: None,
            scan: None,
            notice: None,
            task: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The running work and how far it is, from 0 to 1.
    pub fn working(&self) -> Option<(Work, f64)> {
        self.task.as_ref().map(|t| (t.work, t.done))
    }

    pub fn cancel(&self) {
        if let Some(task) = &self.task {
            task.cancel.cancel();
        }
    }

    /// Starts a project: `fit` and `seconds` set the length asked for, then the
    /// clips are analysed. False if a montage is being made.
    pub fn begin(&mut self, source: Source, (seconds, fit): (f64, Fit), wake: &Wake) -> bool {
        if self.is_exporting() {
            return false;
        }
        self.preset.output.target_duration = seconds.clamp(MIN_TARGET, MAX_TARGET);
        self.fit = fit;
        match source {
            Source::Folder(folder) => self.open(folder, wake),
            Source::List(files) => self.open_list(files, wake),
        }
        true
    }

    fn is_exporting(&self) -> bool {
        self.working().is_some_and(|(w, _)| w == Work::Exporting)
    }

    /// Opens a folder and analyses the clips at its root.
    pub fn open(&mut self, folder: PathBuf, wake: &Wake) {
        if self.is_exporting() {
            return;
        }
        self.notice = None;
        self.list = None;
        self.folder = Some(folder);
        self.rescan(wake);
    }

    /// Opens clips chosen one by one; they are taken in the order given.
    pub fn open_list(&mut self, files: Vec<PathBuf>, wake: &Wake) {
        if self.is_exporting() {
            return;
        }
        self.notice = None;
        match check_list(files) {
            Ok(files) => {
                self.folder = files
                    .first()
                    .and_then(|f| f.parent())
                    .map(Path::to_path_buf);
                self.list = Some(files);
                self.rescan(wake);
            }
            Err(error) => self.fail(error),
        }
    }

    pub fn rescan(&mut self, wake: &Wake) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.scan = None;
        self.undo.clear();
        self.redo.clear();
        self.number = next_number(&self.dirs);
        // Clips already filed away are no longer in the list.
        if let Some(list) = &mut self.list {
            list.retain(|f| f.is_file());
        }
        let source = match &self.list {
            Some(files) => Source::List(files.clone()),
            None => Source::Folder(folder.clone()),
        };
        let (dirs, preset, fit) = (self.dirs.clone(), self.preset.clone(), self.fit);
        self.start(Work::Scanning, wake, move |send, cancel, wake| {
            Message::Scanned(scan(&source, &dirs, (&preset, fit), cancel, send, wake))
        });
    }

    /// Moves the clip at row `from` of the listing to row `to`, and plans again.
    /// The order is kept for the clips of a list.
    pub fn move_clip(&mut self, from: usize, to: usize) {
        if self.task.is_some() {
            return;
        }
        let Some(scan) = &mut self.scan else { return };
        let mut rows = scan.listing();
        if from >= rows.len() || to >= rows.len() || from == to {
            return;
        }
        let clip = rows.remove(from);
        rows.insert(to, clip);
        scan.order = rows;
        scan.replan(&self.preset, self.fit);
        self.notice = None;
        if let Some(list) = &mut self.list {
            let mut moved: Vec<PathBuf> = scan
                .order
                .iter()
                .map(|&i| scan.clips[i].path.clone())
                .collect();
            // Files that could not be read keep their place at the end.
            let unread: Vec<PathBuf> = list
                .iter()
                .filter(|f| !moved.contains(f))
                .cloned()
                .collect();
            moved.extend(unread);
            *list = moved;
        }
    }

    /// Makes the planned montage and files its clips away.
    pub fn make(&mut self, wake: &Wake) {
        if self.task.is_some() {
            return;
        }
        let (Some(folder), Some(scan)) = (self.folder.clone(), self.scan.clone()) else {
            return;
        };
        self.notice = None;
        let (save, output) = (self.dirs.montage_counter(), self.preset.output.clone());
        self.start(Work::Exporting, wake, move |send, cancel, wake| {
            let run = || {
                let tools = Tools::locate(None)?;
                let job = Job {
                    tools: &tools,
                    clips: &scan.clips,
                    timeline: &scan.timeline,
                    output: &output,
                    perf: &PerfParams::default(),
                    folder: &folder,
                    save: &save,
                };
                montage::create(job, cancel, &|p| {
                    // A closed window no longer listens.
                    let _ = send.send(Message::Progress(p.fraction));
                    wake();
                })
            };
            Message::Made(run().map_err(|e| french(&e)))
        });
    }

    /// The target length of the montage, in seconds.
    pub fn target(&self) -> f64 {
        self.preset.output.target_duration
    }

    /// Asks for a montage of `seconds`, at most or about; plans it again.
    pub fn set_length(&mut self, seconds: f64, fit: Fit) {
        if self.task.is_some() {
            return;
        }
        let seconds = if seconds.is_finite() {
            seconds.clamp(MIN_TARGET, MAX_TARGET)
        } else {
            return;
        };
        self.preset.output.target_duration = seconds;
        self.fit = fit;
        if let Some(scan) = &mut self.scan {
            scan.replan(&self.preset, self.fit);
        }
        self.notice = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Corrects clip `index`. False if nothing changed.
    pub fn change(&mut self, index: usize, edits: Edits) -> bool {
        self.change_many(vec![(index, edits)])
    }

    /// Corrects several clips as one step, undone together.
    pub fn change_many(&mut self, changes: Step) -> bool {
        let former = self.put_all(changes);
        if former.is_empty() {
            return false;
        }
        self.undo.push(former);
        self.redo.clear();
        true
    }

    /// The first clip concerned.
    pub fn undo(&mut self) -> Option<usize> {
        let step = self.undo.pop()?;
        let former = self.put_all(step.clone());
        let Some(&(index, _)) = former.first() else {
            self.undo.push(step);
            return None;
        };
        self.redo.push(former);
        Some(index)
    }

    pub fn redo(&mut self) -> Option<usize> {
        let step = self.redo.pop()?;
        let former = self.put_all(step.clone());
        let Some(&(index, _)) = former.first() else {
            self.redo.push(step);
            return None;
        };
        self.undo.push(former);
        Some(index)
    }

    /// Puts each state in place; returns the former ones of those that changed.
    fn put_all(&mut self, changes: Step) -> Step {
        changes
            .into_iter()
            .filter_map(|(index, edits)| self.put(index, edits).map(|former| (index, former)))
            .collect()
    }

    /// Saves the corrections of a clip and plans again; returns the former ones.
    fn put(&mut self, index: usize, edits: Edits) -> Option<Edits> {
        // While the clips are being read or moved, their files are left alone.
        if self.task.is_some() {
            return None;
        }
        let scan = self.scan.as_mut()?;
        if scan.edits.get(index)? == &edits {
            return None;
        }
        if let Err(error) = edits.save(&scan.clips[index].path) {
            self.fail(format!("Correction non enregistrée : {}", french(&error)));
            return None;
        }
        let former = std::mem::replace(&mut scan.edits[index], edits);
        scan.clips[index].volume = scan.edits[index].volume();
        scan.replan(&self.preset, self.fit);
        self.notice = None;
        Some(former)
    }

    fn start(
        &mut self,
        work: Work,
        wake: &Wake,
        run: impl FnOnce(&Sender<Message>, &CancelToken, &Wake) -> Message + Send + 'static,
    ) {
        // Ends the previous work before starting.
        self.task = None;
        let (send, inbox) = channel();
        let cancel = CancelToken::default();
        let (token, wake) = (cancel.clone(), Arc::clone(wake));
        let thread = std::thread::spawn(move || {
            let last = run(&send, &token, &wake);
            let _ = send.send(last);
            wake();
        });
        self.task = Some(Task {
            work,
            done: 0.0,
            inbox,
            cancel,
            thread: Some(thread),
        });
    }

    /// Takes in what the thread sent. To call before drawing.
    pub fn receive(&mut self, wake: &Wake) {
        loop {
            let Some(task) = &mut self.task else { return };
            match task.inbox.try_recv() {
                Ok(Message::Progress(done)) => task.done = task.done.max(done),
                Ok(Message::Scanned(result)) => {
                    let cancelled = task.cancel.is_cancelled();
                    self.task = None;
                    match result {
                        Ok(scan) if !cancelled => self.scan = Some(scan),
                        Ok(_) => self.fail("Analyse annulée.".to_owned()),
                        Err(error) => self.fail(format!("Analyse impossible : {error}")),
                    }
                }
                Ok(Message::Made(result)) => {
                    self.task = None;
                    match result {
                        Ok(montage) => {
                            self.notice = Some(report(&montage));
                            self.rescan(wake);
                        }
                        Err(error) => self.fail(format!("Montage non créé : {error}")),
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.task = None;
                    self.fail("Le travail s'est arrêté de façon inattendue.".to_owned());
                }
            }
        }
    }

    fn fail(&mut self, text: String) {
        self.notice = Some(Notice { text, error: true });
    }
}

fn next_number(dirs: &AppDirs) -> Result<u64, String> {
    montage::last_number(&dirs.montage_counter())
        .map(|n| n.saturating_add(1))
        .map_err(|e| french(&e))
}

/// The errors a montage is likely to meet, in the language of the window.
fn french(error: &Error) -> String {
    match error {
        Error::OutputExists(path) => format!(
            "{} existe déjà. Renommez-le ou déplacez-le : rien n'est jamais remplacé.",
            path.display()
        ),
        Error::DamagedCounter(path) => format!(
            "{} ne contient pas de numéro. Écrivez-y le dernier numéro utilisé.",
            path.display()
        ),
        Error::DamagedEdits(path) => format!(
            "corrections inutilisables dans {} : réparez ou supprimez ce fichier.",
            path.display()
        ),
        Error::MontageRunning => "Un autre montage est déjà en cours.".to_owned(),
        Error::Cancelled => "annulé.".to_owned(),
        other => other.to_string(),
    }
}

fn report(montage: &Montage) -> Notice {
    let mut text = format!(
        "Montage n° {} créé : {}. Clips déplacés : {}.",
        montage.number,
        montage.video.display(),
        montage.moved
    );
    if let Some((path, reason)) = montage.not_moved.first() {
        text = format!(
            "{text} Non déplacés : {} (dont {} : {reason}).",
            montage.not_moved.len(),
            path.display()
        );
    }
    Notice {
        text,
        error: !montage.not_moved.is_empty(),
    }
}

fn scan(
    source: &Source,
    dirs: &AppDirs,
    (preset, fit): (&Preset, Fit),
    cancel: &CancelToken,
    send: &Sender<Message>,
    wake: &Wake,
) -> Result<Scan, String> {
    let text = |e: mvsd_autocut_core::Error| e.to_string();
    let tools = Tools::locate(None).map_err(text)?;
    let paths = match source {
        Source::Folder(folder) => {
            // Its videos are montages already: taking them again would file them away.
            if folder
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(montage::OUTPUT_FOLDER))
            {
                return Err(format!(
                    "« {} » contient les montages : choisissez le dossier des clips.",
                    montage::OUTPUT_FOLDER
                ));
            }
            // Only the root of the folder: filed away clips are never taken again.
            list_videos(folder).map_err(text)?
        }
        Source::List(files) => files.clone(),
    };
    let hwaccel = PerfParams::default().hwaccel;
    let detector = Detector::new(tools.clone(), preset.detect.clone(), hwaccel).map_err(text)?;
    let cache = Cache::new(&dirs.cache);
    // Two months: long enough for clips waiting for their turn.
    cache.prune(Duration::from_secs(60 * 24 * 3600));
    let finished = AtomicU32::new(0);
    let total = u32::try_from(paths.len()).unwrap_or(u32::MAX).max(1);
    let results = analyze_all(
        &detector,
        &tools,
        &paths,
        Some(&cache),
        0,
        cancel,
        &|event| {
            if let Event::Done(..) = event {
                let n = finished.fetch_add(1, Ordering::Relaxed) + 1;
                let _ = send.send(Message::Progress(f64::from(n) / f64::from(total)));
                wake();
            }
        },
    );
    let mut found = Vec::new();
    let mut failures = Vec::new();
    for (path, result) in paths.into_iter().zip(results) {
        match result {
            Ok(pair) => found.push(pair),
            Err(error) => failures.push((path, error.to_string())),
        }
    }
    // A list keeps the order it was given in.
    let drawn = matches!(source, Source::Folder(_));
    if drawn {
        found.sort_by(|a, b| compare_clips(&a.0, &b.0, preset.cut.order));
    }
    let mut scan = Scan {
        clips: Vec::new(),
        curves: Vec::new(),
        detected: Vec::new(),
        edits: Vec::new(),
        order: Vec::new(),
        failures,
        timeline: Timeline::default(),
    };
    for (mut clip, analysis) in found {
        match Edits::load(&clip.path) {
            Ok(edits) => {
                clip.volume = edits.volume();
                let kills = analysis.kills(&preset.detect);
                scan.detected.push(kills.iter().map(|k| k.time).collect());
                scan.edits.push(edits);
                scan.curves.push(analysis.curve);
                scan.clips.push(clip);
            }
            Err(error) => scan.failures.push((clip.path, french(&error))),
        }
    }
    // A new draw at every analysis; a list is taken as it comes.
    scan.order = if drawn {
        let shuffle = RandomState::new().hash_one(0_u8);
        montage::draw_order(scan.clips.len(), shuffle)
    } else {
        (0..scan.clips.len()).collect()
    };
    scan.replan(preset, fit);
    Ok(scan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn finish(session: &mut Session, wake: &Wake) {
        let limit = Instant::now() + Duration::from_secs(300);
        while session.working().is_some() {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(20));
            session.receive(wake);
        }
    }

    #[test]
    fn a_list_keeps_existing_distinct_videos_once() {
        let dir = tempfile::tempdir().unwrap();
        let make = |sub: &str, name: &str| {
            let folder = dir.path().join(sub);
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(name);
            std::fs::write(&path, "x").unwrap();
            path
        };
        let (a, b) = (make("one", "a.mp4"), make("one", "B.MKV"));
        let (note, done) = (
            make("one", "notes.txt"),
            make(montage::OUTPUT_FOLDER, "1.mp4"),
        );
        let gone = dir.path().join("one").join("gone.mp4");
        let kept = check_list(vec![b.clone(), note, a.clone(), done, gone, b.clone()]).unwrap();
        // Order as given, once each, nothing that is not a clip to cut.
        assert_eq!(kept, [b, a.clone()]);
        let twin = make("two", "A.mp4");
        assert!(
            check_list(vec![a, twin])
                .unwrap_err()
                .contains("s'appellent")
        );
        assert!(check_list(Vec::new()).is_err());
    }

    #[test]
    fn rows_can_be_moved_and_a_list_remembers_its_order() {
        use mvsd_autocut_core::model::MediaInfo;
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(AppDirs {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        });
        let clip = |name: &str| ClipInfo {
            path: dir.path().join(name),
            media: MediaInfo {
                duration: 100.0,
                fps: 30.0,
                width: 16,
                height: 9,
                rotation: 0,
                has_audio: false,
            },
            created: std::time::SystemTime::UNIX_EPOCH,
            volume: 1.0,
        };
        let clips = vec![clip("a.mp4"), clip("b.mp4"), clip("c.mp4"), clip("d.mp4")];
        session.preset.output.target_duration = 20.0;
        session.fit = Fit::Around;
        session.list = Some(clips.iter().map(|c| c.path.clone()).collect());
        let mut scan = Scan {
            detected: vec![vec![10.0]; 4],
            edits: vec![Edits::default(); 4],
            curves: vec![
                ScoreCurve {
                    scan_fps: 10,
                    scores: Vec::new()
                };
                4
            ],
            order: vec![0, 1, 2, 3],
            failures: Vec::new(),
            timeline: Timeline::default(),
            clips,
        };
        scan.replan(&session.preset, session.fit);
        let used = |s: &Scan| (0..4).filter(|&i| s.used(i)).count();
        session.scan = Some(scan);
        let rows = |s: &Session| s.scan.as_ref().unwrap().listing();
        assert_eq!(rows(&session)[0], 0);
        let before = used(session.scan.as_ref().unwrap());
        // The last clip goes first: it is now the first played, and the list follows.
        session.move_clip(3, 0);
        assert_eq!(rows(&session), [3, 0, 1, 2]);
        assert!(session.scan.as_ref().unwrap().used(3));
        assert_eq!(used(session.scan.as_ref().unwrap()), before);
        let names: Vec<_> = session
            .list
            .as_ref()
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["d.mp4", "a.mp4", "b.mp4", "c.mp4"]);
        // Out of range or in place: nothing moves.
        session.move_clip(9, 0);
        session.move_clip(1, 1);
        assert_eq!(rows(&session), [3, 0, 1, 2]);
    }

    /// The whole path of the window, on a copy of the reference video.
    #[test]
    fn a_folder_becomes_a_numbered_montage_and_is_left_without_its_clips() {
        let reference =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/edit_example.mp4");
        if !reference.exists() {
            eprintln!("skipped: the reference video is absent");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clips");
        std::fs::create_dir(&folder).unwrap();
        std::fs::copy(&reference, folder.join("un.mp4")).unwrap();
        std::fs::write(folder.join("cassé.mp4"), "not a video").unwrap();
        let mut session = Session::new(AppDirs {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        });
        let wake: Wake = Arc::new(|| {});

        session.open(folder.clone(), &wake);
        finish(&mut session, &wake);
        let scan = session.scan.as_ref().unwrap();
        assert_eq!((scan.clips.len(), scan.failures.len()), (1, 1));
        assert!(scan.used(0) && scan.duration() > 30.0);

        // A correction is kept on disk, changes the plan and can be taken back.
        let planned = session.scan.as_ref().unwrap().duration();
        let sidecar = Edits::sidecar(&folder.join("un.mp4"));
        let mut edits = Edits::default();
        let scan = session.scan.as_ref().unwrap();
        edits.remove_kill(0, &scan.detected[0]);
        edits.remove_kill(0, &scan.detected[0]);
        assert!(session.change(0, edits));
        assert!(sidecar.exists());
        assert!(session.scan.as_ref().unwrap().duration() < planned);
        assert_eq!(session.undo(), Some(0));
        assert!(!sidecar.exists() && !session.can_undo());
        assert!((session.scan.as_ref().unwrap().duration() - planned).abs() < 1e-9);
        assert_eq!(session.redo(), Some(0));
        assert!(sidecar.exists());

        session.make(&wake);
        finish(&mut session, &wake);
        assert!(folder.join("1").join("un.mp4.autocut.json").exists() && !sidecar.exists());
        assert!(folder.join("sortie").join("1.mp4").exists());
        assert!(folder.join("1").join("un.mp4").exists());
        assert!(folder.join("cassé.mp4").exists());
        assert_eq!(session.number, Ok(2));
        assert_eq!(session.scan.as_ref().unwrap().clips.len(), 0);
        assert!(!session.notice.as_ref().unwrap().error);

        session.open(folder.join("sortie"), &wake);
        finish(&mut session, &wake);
        assert!(session.scan.is_none() && session.notice.as_ref().unwrap().error);
    }
}
