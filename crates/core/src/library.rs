//! A folder of clips: listing, probing and analysing them side by side.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::cache::Cache;
use crate::cancel::CancelToken;
use crate::detect::{Analysis, Detector};
use crate::error::{Error, Result};
use crate::ffmpeg::{Tools, probe};
use crate::model::ClipInfo;
use crate::parallel;
use crate::params::ClipOrder;

const EXTENSIONS: [&str; 5] = ["mp4", "mov", "mkv", "webm", "avi"];

/// Whether the name of `path` ends like a video the program reads.
#[must_use]
pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// The video files directly inside `dir`, sorted by name.
///
/// # Errors
/// Returns an error if the folder cannot be read.
pub fn list_videos(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut videos = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(Error::io(dir))? {
        let path = entry.map_err(Error::io(dir))?.path();
        if is_video(&path) && path.is_file() {
            videos.push(path);
        }
    }
    videos.sort();
    Ok(videos)
}

/// # Errors
/// Returns an error if the file cannot be examined or is not a usable video.
pub fn open_clip(tools: &Tools, path: &Path) -> Result<ClipInfo> {
    let media = probe(tools, path)?;
    let created = std::fs::metadata(path)
        .and_then(|m| m.created().or_else(|_| m.modified()))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    Ok(ClipInfo {
        path: path.to_path_buf(),
        media,
        created,
        volume: 1.0,
    })
}

/// Playback order of two clips. `Manual` keeps the order given, under a stable sort.
#[must_use]
pub fn compare_clips(a: &ClipInfo, b: &ClipInfo, order: ClipOrder) -> Ordering {
    let name = |c: &ClipInfo| {
        c.path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
    };
    match order {
        ClipOrder::Date => a
            .created
            .cmp(&b.created)
            .then_with(|| name(a).cmp(&name(b))),
        ClipOrder::Name => name(a).cmp(&name(b)),
        ClipOrder::Manual => Ordering::Equal,
    }
}

/// Progress of one clip of a batch.
#[derive(Debug)]
pub enum Event<'a> {
    Progress(usize, f64),
    Done(usize, &'a Result<(ClipInfo, Analysis)>),
}

/// Analyses clips in parallel, `threads` at a time (0 for automatic). A clip that
/// fails only fails itself; results keep the order of `paths`.
#[must_use]
pub fn analyze_all(
    detector: &Detector,
    tools: &Tools,
    paths: &[PathBuf],
    cache: Option<&Cache>,
    threads: usize,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event<'_>) + Sync),
) -> Vec<Result<(ClipInfo, Analysis)>> {
    // Each job also runs a multithreaded ffmpeg, hence fewer jobs than cores.
    let automatic = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(2));
    let threads = if threads == 0 { automatic } else { threads };
    parallel::map(paths.len(), threads, |i| {
        // Checked first: probing hundreds of clips would delay a cancellation.
        let opened = if cancel.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            open_clip(tools, &paths[i])
        };
        let result = opened.and_then(|clip| {
            let analysis = detector.analyze(&clip, cache, cancel, &|p| {
                on_event(Event::Progress(i, p));
            })?;
            Ok((clip, analysis))
        });
        on_event(Event::Done(i, &result));
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaInfo;
    use std::time::Duration;

    #[test]
    fn a_cancelled_batch_does_not_even_open_the_clips() {
        let tools = Tools::locate(None).unwrap();
        let detector =
            Detector::new(tools.clone(), crate::params::DetectParams::default(), false).unwrap();
        let cancel = CancelToken::default();
        cancel.cancel();
        let paths = [PathBuf::from("absent.mp4")];
        let results = analyze_all(&detector, &tools, &paths, None, 1, &cancel, &|_| {});
        assert!(matches!(results[0], Err(Error::Cancelled)));
    }

    #[test]
    fn clips_sort_by_date_then_name() {
        let clip = |name: &str, seconds| ClipInfo {
            path: PathBuf::from(name),
            media: MediaInfo {
                duration: 1.0,
                fps: 30.0,
                width: 1,
                height: 1,
                rotation: 0,
                has_audio: false,
            },
            created: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            volume: 1.0,
        };
        let sorted = |order| {
            let mut clips = [clip("c", 1), clip("B", 2), clip("a", 2)];
            clips.sort_by(|a, b| compare_clips(a, b, order));
            clips.map(|c| c.path.display().to_string()).join("")
        };
        assert_eq!(sorted(ClipOrder::Date), "caB");
        assert_eq!(sorted(ClipOrder::Name), "aBc");
        assert_eq!(sorted(ClipOrder::Manual), "cBa");
    }
}
