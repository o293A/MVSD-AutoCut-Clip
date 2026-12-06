//! What each command does.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, anyhow, ensure};
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};
use mvsd_autocut_core::cache::Cache;
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::contact::{self, Shot};
use mvsd_autocut_core::detect::{Analysis, Detector};
use mvsd_autocut_core::edits::Edits;
use mvsd_autocut_core::export::Export;
use mvsd_autocut_core::ffmpeg::Tools;
use mvsd_autocut_core::library::{Event, analyze_all, compare_clips, list_videos};
use mvsd_autocut_core::model::{ClipInfo, Timeline};
use mvsd_autocut_core::params::PerfParams;
use mvsd_autocut_core::paths::AppDirs;
use mvsd_autocut_core::plan::{ClipKills, plan};
use mvsd_autocut_core::preset::{Preset, PresetStore};

use crate::args::{Command, ExportArgs, Input};
use crate::{ANALYSIS_FAILED, EXPORT_FAILED, USAGE_ERROR, report};

/// An error and the exit code it leads to.
pub struct Failure {
    pub code: u8,
    pub error: anyhow::Error,
}

trait OrExit<T> {
    fn or_exit(self, code: u8) -> Result<T, Failure>;
}

impl<T, E: Into<anyhow::Error>> OrExit<T> for Result<T, E> {
    fn or_exit(self, code: u8) -> Result<T, Failure> {
        self.map_err(|error| Failure {
            code,
            error: error.into(),
        })
    }
}

/// The analysed clips in playback order, and those that failed.
pub struct Session {
    pub clips: Vec<ClipInfo>,
    pub analyses: Vec<Analysis>,
    /// Manual corrections of each clip.
    pub edits: Vec<Edits>,
    pub failures: Vec<(PathBuf, String)>,
}

impl Session {
    pub fn kills(&self, preset: &Preset) -> Vec<ClipKills> {
        self.clips
            .iter()
            .zip(&self.analyses)
            .zip(&self.edits)
            .map(|((clip, analysis), edits)| {
                let detected: Vec<f64> = analysis
                    .kills(&preset.detect)
                    .iter()
                    .map(|k| k.time)
                    .collect();
                edits.apply(clip.media.duration, &detected)
            })
            .collect()
    }

    pub fn timeline(&self, preset: &Preset) -> Timeline {
        plan(&self.kills(preset), &preset.cut, &preset.output)
    }
}

/// Returns the exit code of a run that went to its end.
pub fn run(command: &Command, tools: &Tools, cancel: &CancelToken) -> Result<u8, Failure> {
    let input = match command {
        Command::Analyze { input }
        | Command::Plan { input, .. }
        | Command::Export { input, .. }
        | Command::Preview { input, .. } => input,
    };
    let mut preset = load_preset(&input.preset).or_exit(USAGE_ERROR)?;
    match command {
        Command::Plan { cut, .. } => cut.apply(&mut preset),
        Command::Export { cut, export, .. } => {
            cut.apply(&mut preset);
            export.apply(&mut preset);
        }
        Command::Analyze { .. } | Command::Preview { .. } => {}
    }
    // Checked before the analysis, so that a typo does not cost a long wait.
    preset.validate().or_exit(USAGE_ERROR)?;
    let perf = perf(command, input).or_exit(USAGE_ERROR)?;

    let started = Instant::now();
    let session = analyze(input, &preset, &perf, tools, cancel)?;
    let elapsed = started.elapsed().as_secs_f64();
    if cancel.is_cancelled() {
        return Err(anyhow!("cancelled")).or_exit(ANALYSIS_FAILED);
    }
    match command {
        Command::Analyze { .. } => {
            report::analysis(&session, &preset, elapsed, input.json).or_exit(USAGE_ERROR)?;
        }
        Command::Plan { .. } => {
            report::plan(&session, &preset, input.json).or_exit(USAGE_ERROR)?;
        }
        Command::Export { export, .. } => {
            write_videos(&session, &preset, &perf, export, input.json, tools, cancel)
                .or_exit(EXPORT_FAILED)?;
        }
        Command::Preview {
            output, overwrite, ..
        } => {
            write_sheet(
                &session, &preset, output, *overwrite, input.json, tools, cancel,
            )
            .or_exit(EXPORT_FAILED)?;
        }
    }
    Ok(if session.failures.is_empty() {
        0
    } else {
        ANALYSIS_FAILED
    })
}

fn perf(command: &Command, input: &Input) -> anyhow::Result<PerfParams> {
    let export_jobs = match command {
        Command::Export { export, .. } => export.jobs,
        _ => 0,
    };
    let perf = PerfParams {
        analysis_threads: input.threads,
        export_jobs,
        hwaccel: !input.no_hwaccel,
    };
    perf.validate()?;
    Ok(perf)
}

fn load_preset(name: &str) -> anyhow::Result<Preset> {
    // Built-ins must work even where no configuration folder exists.
    if let Some(preset) = Preset::builtins().into_iter().find(|p| p.name == name) {
        return Ok(preset);
    }
    let store = PresetStore::new(AppDirs::locate()?.presets());
    store
        .load(name)
        .with_context(|| format!("preset \"{name}\""))
}

/// A bar on the error output, hidden in JSON mode and outside a terminal.
fn progress_bars(hidden: bool) -> MultiProgress {
    let bars = MultiProgress::new();
    if hidden {
        bars.set_draw_target(ProgressDrawTarget::hidden());
    }
    bars
}

fn bar(bars: &MultiProgress, length: u64, template: &str) -> ProgressBar {
    let style =
        ProgressStyle::with_template(template).unwrap_or_else(|_| ProgressStyle::default_bar());
    bars.add(ProgressBar::new(length).with_style(style))
}

fn analyze(
    input: &Input,
    preset: &Preset,
    perf: &PerfParams,
    tools: &Tools,
    cancel: &CancelToken,
) -> Result<Session, Failure> {
    let paths = list_videos(&input.folder).or_exit(USAGE_ERROR)?;
    if paths.is_empty() {
        return Err(anyhow!("no video in {}", input.folder.display())).or_exit(USAGE_ERROR);
    }
    let cache = match &input.cache_dir {
        _ if input.no_cache => None,
        Some(dir) => Some(Cache::new(dir)),
        None => Some(Cache::new(
            AppDirs::locate()
                .context("use --no-cache")
                .or_exit(USAGE_ERROR)?
                .cache,
        )),
    };
    let detector = Detector::new(tools.clone(), preset.detect.clone(), perf.hwaccel)
        .or_exit(ANALYSIS_FAILED)?;
    let bars = progress_bars(input.json);
    let overall = bar(
        &bars,
        paths.len() as u64,
        "analysing {bar:30} {pos}/{len} clips  {elapsed}",
    );
    let results = analyze_all(
        &detector,
        tools,
        &paths,
        cache.as_ref(),
        perf.analysis_threads as usize,
        cancel,
        &|event| {
            if let Event::Done(..) = event {
                overall.inc(1);
            }
        },
    );
    overall.finish_and_clear();

    let mut found = Vec::new();
    let mut failures = Vec::new();
    for (path, result) in paths.into_iter().zip(results) {
        match result {
            Ok(pair) => found.push(pair),
            Err(error) => failures.push((path, error.to_string())),
        }
    }
    found.sort_by(|a, b| compare_clips(&a.0, &b.0, preset.cut.order));
    let mut session = Session {
        clips: Vec::new(),
        analyses: Vec::new(),
        edits: Vec::new(),
        failures,
    };
    for (mut clip, analysis) in found {
        match Edits::load(&clip.path) {
            Ok(edits) => {
                clip.volume = edits.volume();
                session.clips.push(clip);
                session.analyses.push(analysis);
                session.edits.push(edits);
            }
            Err(error) => session.failures.push((clip.path, error.to_string())),
        }
    }
    Ok(session)
}

/// Whether the existing files may be replaced: by option, or by asking.
fn confirm_overwrite(existing: &[&Path], overwrite: bool, json: bool) -> anyhow::Result<bool> {
    if overwrite || existing.is_empty() {
        return Ok(overwrite);
    }
    for path in existing {
        eprintln!("already exists: {}", path.display());
    }
    ensure!(
        !json && std::io::stdin().is_terminal(),
        "use --overwrite to replace existing files"
    );
    eprint!("Replace? [y/N] ");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let yes = matches!(
        answer.trim().to_lowercase().as_str(),
        "y" | "yes" | "o" | "oui"
    );
    ensure!(yes, "nothing written");
    Ok(true)
}

fn write_videos(
    session: &Session,
    preset: &Preset,
    perf: &PerfParams,
    args: &ExportArgs,
    json: bool,
    tools: &Tools,
    cancel: &CancelToken,
) -> anyhow::Result<()> {
    let timeline = session.timeline(preset);
    let export = Export::prepare(
        tools,
        &session.clips,
        &timeline,
        &preset.output,
        perf,
        &args.output,
    )?;
    let existing: Vec<&Path> = export
        .paths()
        .iter()
        .map(PathBuf::as_path)
        .filter(|p| p.exists())
        .collect();
    let overwrite = confirm_overwrite(&existing, args.overwrite, json)?;

    let bars = progress_bars(json);
    let videos: Vec<ProgressBar> = (1..=timeline.videos.len())
        .map(|n| {
            let video = bar(
                &bars,
                1000,
                "{prefix} {bar:30} {percent:>3}%  {msg}  eta {eta}",
            );
            video.set_prefix(format!("video {n:02}"));
            video
        })
        .collect();
    let started = Instant::now();
    let results = export.run(overwrite, cancel, &|progress| {
        let video = &videos[progress.video];
        // A fraction from 0 to 1.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        video.set_position((progress.fraction * 1000.0) as u64);
        video.set_message(format!("{:.1}x", progress.speed));
    });
    let elapsed = started.elapsed().as_secs_f64();
    for video in &videos {
        video.finish_and_clear();
    }
    report::export(session, &timeline, &export, &results, elapsed, json)?;
    ensure!(!cancel.is_cancelled(), "cancelled");
    let failed = results.iter().filter(|r| r.is_err()).count();
    ensure!(failed == 0, "{failed} video(s) failed");
    Ok(())
}

fn write_sheet(
    session: &Session,
    preset: &Preset,
    output: &Path,
    overwrite: bool,
    json: bool,
    tools: &Tools,
    cancel: &CancelToken,
) -> anyhow::Result<()> {
    let existing: &[&Path] = if output.exists() { &[output] } else { &[] };
    confirm_overwrite(existing, overwrite, json)?;
    let shots: Vec<Shot<'_>> = session
        .kills(preset)
        .iter()
        .zip(&session.clips)
        .enumerate()
        .flat_map(|(i, (found, clip))| {
            found.kills.iter().map(move |&time| Shot {
                number: i + 1,
                clip,
                time,
            })
        })
        .collect();
    contact::write(tools, &shots, output, cancel)?;
    report::sheet(session, &shots, output, json)
}
