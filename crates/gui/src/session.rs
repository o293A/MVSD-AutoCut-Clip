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
use mvsd_autocut_core::library::{Event, analyze_all, compare_clips, list_videos};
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
    /// What the random choice of this analysis started from.
    draw: u64,
    pub failures: Vec<(PathBuf, String)>,
    pub timeline: Timeline,
}

impl Scan {
    /// The kills in force in clip `index`.
    pub fn kills(&self, index: usize) -> &[f64] {
        self.edits[index].kills(&self.detected[index])
    }

    /// Plans the montage again, with the same random order.
    fn replan(&mut self, preset: &Preset, fit: Fit) {
        let kills: Vec<ClipKills> = self
            .clips
            .iter()
            .zip(&self.detected)
            .zip(&self.edits)
            .map(|((clip, detected), edits)| edits.apply(clip.media.duration, detected))
            .collect();
        let target = preset.output.target_duration;
        self.timeline = montage::select(&kills, &preset.cut, target, fit, self.draw);
    }

    /// Length of the planned montage, in seconds.
    pub fn duration(&self) -> f64 {
        self.timeline
            .videos
            .first()
            .map_or(0.0, VideoPlan::duration)
    }

    /// Clip indices as listed: those of the montage first, in playing order.
    pub fn listing(&self) -> Vec<usize> {
        let mut order: Vec<usize> = self
            .timeline
            .videos
            .iter()
            .flat_map(|v| v.segments.iter().map(|s| s.clip))
            .collect();
        order.dedup();
        order.extend((0..self.clips.len()).filter(|&i| !self.used(i)));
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
    pub folder: Option<PathBuf>,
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

    /// Opens a folder and analyses the clips at its root.
    pub fn open(&mut self, folder: PathBuf, wake: &Wake) {
        if self.working().is_some_and(|(w, _)| w == Work::Exporting) {
            return;
        }
        self.notice = None;
        self.folder = Some(folder);
        self.rescan(wake);
    }

    pub fn rescan(&mut self, wake: &Wake) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.scan = None;
        self.undo.clear();
        self.redo.clear();
        self.number = next_number(&self.dirs);
        let (dirs, preset, fit) = (self.dirs.clone(), self.preset.clone(), self.fit);
        self.start(Work::Scanning, wake, move |send, cancel, wake| {
            Message::Scanned(scan(&folder, &dirs, (&preset, fit), cancel, send, wake))
        });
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
    folder: &Path,
    dirs: &AppDirs,
    (preset, fit): (&Preset, Fit),
    cancel: &CancelToken,
    send: &Sender<Message>,
    wake: &Wake,
) -> Result<Scan, String> {
    let text = |e: mvsd_autocut_core::Error| e.to_string();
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
    let tools = Tools::locate(None).map_err(text)?;
    // Only the root of the folder: filed away clips are never taken again.
    let paths = list_videos(folder).map_err(text)?;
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
    found.sort_by(|a, b| compare_clips(&a.0, &b.0, preset.cut.order));
    let mut scan = Scan {
        clips: Vec::new(),
        curves: Vec::new(),
        detected: Vec::new(),
        edits: Vec::new(),
        // A new draw at every analysis.
        draw: RandomState::new().hash_one(folder),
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
