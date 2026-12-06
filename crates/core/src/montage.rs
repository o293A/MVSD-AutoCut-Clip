//! One montage: about a minute of whole clips, named by a number that only goes
//! up, after which the clips used are filed away in a folder of the same number.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::edits::Edits;
use crate::error::{Error, Result};
use crate::export::{Export, Progress};
use crate::ffmpeg::Tools;
use crate::model::{ClipInfo, Timeline, VideoPlan};
use crate::params::{CutParams, OutputMode, OutputParams, PerfParams};
use crate::plan::{ClipKills, plan};

/// Folder of the finished videos, inside the clips folder.
pub const OUTPUT_FOLDER: &str = "sortie";

/// How the length of a montage relates to the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// About: clips are taken until the target is reached, the last one whole.
    #[default]
    Around,
    /// Never longer than the target, as a platform that cuts at a limit asks.
    AtMost,
}

/// What an exported segment may last more than planned: the picture is cut on
/// a frame of the output, and its pieces are joined.
const SEGMENT_MARGIN: f64 = 0.05;
/// What the whole file may last more than planned: the sound has a lead-in.
const FILE_MARGIN: f64 = 0.15;

/// The clips of the next montage, drawn at random until their kept parts (dead
/// time already cut) reach `target` seconds. With [`Fit::Around`] the clip that
/// crosses the target is kept whole; with [`Fit::AtMost`] only clips that still
/// fit are taken, with a margin so that the file itself never lasts longer. The
/// same `seed` gives the same draw.
#[must_use]
pub fn select(clips: &[ClipKills], cut: &CutParams, target: f64, fit: Fit, seed: u64) -> Timeline {
    select_in(clips, &draw_order(clips.len(), seed), cut, target, fit)
}

/// The order `seed` draws for `count` clips.
#[must_use]
pub fn draw_order(count: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_cached_key(|&i| {
        let mut hasher = DefaultHasher::new();
        (seed, i).hash(&mut hasher);
        hasher.finish()
    });
    order
}

/// Like [`select`], but the clips are taken in `order` (indices of `clips`, each
/// at most once; any other clip is left out) instead of being drawn.
#[must_use]
pub fn select_in(
    clips: &[ClipKills],
    order: &[usize],
    cut: &CutParams,
    target: f64,
    fit: Fit,
) -> Timeline {
    let order: Vec<usize> = order.iter().copied().filter(|&i| i < clips.len()).collect();
    let drawn: Vec<ClipKills> = order.iter().map(|&i| clips[i].clone()).collect();
    let everything = OutputParams {
        mode: OutputMode::All,
        ..OutputParams::default()
    };
    let mut timeline = plan(&drawn, cut, &everything);
    if let Some(video) = timeline.videos.first_mut() {
        match fit {
            Fit::Around => {
                let mut length = 0.0;
                let mut last = None;
                let kept = video.segments.iter().take_while(|segment| {
                    let keep = length < target - 1e-9 || last == Some(segment.clip);
                    length += segment.duration();
                    last = Some(segment.clip);
                    keep
                });
                let count = kept.count();
                video.segments.truncate(count);
            }
            Fit::AtMost => {
                let mut left = target - FILE_MARGIN;
                let mut kept = Vec::new();
                // The segments of a clip follow one another: a clip fits whole or not.
                for group in video.segments.chunk_by(|a, b| a.clip == b.clip) {
                    let length: f64 = group.iter().map(|s| s.duration() + SEGMENT_MARGIN).sum();
                    if length <= left + 1e-9 {
                        left -= length;
                        kept.extend_from_slice(group);
                    }
                }
                video.segments = kept;
            }
        }
        // Back to the indices of `clips`.
        for segment in &mut video.segments {
            segment.clip = order[segment.clip];
        }
    }
    for index in &mut timeline.clips_without_kills {
        *index = order[*index];
    }
    timeline.clips_without_kills.sort_unstable();
    timeline
}

/// The number of the last montage made. No save file means none yet; a damaged
/// one is an error, never a new start from 1.
///
/// # Errors
/// Returns an error if the file exists but cannot be read or holds no number.
pub fn last_number(save: &Path) -> Result<u64> {
    match fs::read_to_string(save) {
        Ok(text) => text
            .trim()
            .parse()
            .map_err(|_| Error::DamagedCounter(save.to_path_buf())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(Error::io(save)(e)),
    }
}

fn save_number(save: &Path, number: u64) -> Result<()> {
    let dir = save.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(Error::io(dir))?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(Error::io(dir))?;
    writeln!(file, "{number}")
        .and_then(|()| file.as_file().sync_all())
        .map_err(Error::io(save))?;
    file.persist(save).map_err(|e| Error::io(save)(e.error))?;
    Ok(())
}

/// Held for the whole of a montage, so that two windows cannot take one number.
fn lock(save: &Path) -> Result<fs::File> {
    let path = save.with_extension("lock");
    let dir = save.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(Error::io(dir))?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(Error::io(&path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(Error::MontageRunning),
        Err(fs::TryLockError::Error(e)) => Err(Error::io(&path)(e)),
    }
}

/// A finished montage.
#[derive(Debug)]
pub struct Montage {
    pub number: u64,
    pub video: PathBuf,
    /// Where the clips used were moved.
    pub archive: PathBuf,
    pub moved: usize,
    /// Clips that stayed in place, and why.
    pub not_moved: Vec<(PathBuf, String)>,
}

/// What a montage is made from.
#[derive(Debug, Clone, Copy)]
pub struct Job<'a> {
    pub tools: &'a Tools,
    pub clips: &'a [ClipInfo],
    /// As returned by [`select`]; `Segment::clip` indexes into `clips`.
    pub timeline: &'a Timeline,
    pub output: &'a OutputParams,
    pub perf: &'a PerfParams,
    /// The clips folder.
    pub folder: &'a Path,
    /// The file holding the number of the last montage.
    pub save: &'a Path,
}

/// Records `N`, writes `sortie/N.mp4`, then moves the clips used into `N/`. The
/// number is given back if no video comes out; a crash only leaves a gap.
/// Nothing is moved unless the video was written, and nothing is ever replaced.
///
/// # Errors
/// Returns an error if another montage is running, the number cannot be read or
/// saved, `N` is already taken in this folder, or the export fails.
pub fn create(
    job: Job<'_>,
    cancel: &CancelToken,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<Montage> {
    let Some(video) = job.timeline.videos.first() else {
        return Err(Error::NothingToExport);
    };
    let _lock = lock(job.save)?;
    let previous = last_number(job.save)?;
    let number = previous
        .checked_add(1)
        .ok_or_else(|| Error::DamagedCounter(job.save.to_path_buf()))?;
    let archive = job.folder.join(number.to_string());
    let dir = job.folder.join(OUTPUT_FOLDER);
    let target = dir.join(format!("{number}.mp4"));
    if target.exists() {
        return Err(Error::OutputExists(target));
    }
    // Fails on an existing folder, so no move can replace a file; and a folder
    // that cannot be made is found out before any work.
    fs::create_dir(&archive).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            Error::OutputExists(archive.clone())
        } else {
            Error::io(&archive)(e)
        }
    })?;
    let written = save_number(job.save, number).and_then(|()| {
        write_video(&job, video, number, &dir, cancel, progress).inspect_err(|_| {
            if let Err(error) = save_number(job.save, previous) {
                tracing::warn!(%error, number, "number not given back");
            }
        })
    });
    let written = match written {
        Ok(path) => path,
        Err(error) => {
            // Still empty; if it cannot be removed it only stays there.
            let _ = fs::remove_dir(&archive);
            return Err(error);
        }
    };

    let mut used: Vec<usize> = video.segments.iter().map(|s| s.clip).collect();
    used.dedup();
    let mut moved = 0;
    let mut not_moved = Vec::new();
    for clip in used {
        let source = &job.clips[clip].path;
        let result = source
            .file_name()
            .ok_or_else(|| "no file name".to_owned())
            .and_then(|name| fs::rename(source, archive.join(name)).map_err(|e| e.to_string()));
        // The corrections follow their clip.
        let sidecar = Edits::sidecar(source);
        if result.is_ok()
            && let Some(name) = sidecar.file_name()
            && sidecar.is_file()
            && let Err(error) = fs::rename(&sidecar, archive.join(name))
        {
            tracing::warn!(%error, ?sidecar, "corrections not moved");
        }
        match result {
            Ok(()) => moved += 1,
            Err(reason) => not_moved.push((source.clone(), reason)),
        }
    }
    Ok(Montage {
        number,
        video: written,
        archive,
        moved,
        not_moved,
    })
}

fn write_video(
    job: &Job<'_>,
    video: &VideoPlan,
    number: u64,
    dir: &Path,
    cancel: &CancelToken,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<PathBuf> {
    let timeline = Timeline {
        videos: vec![video.clone()],
        ..Timeline::default()
    };
    let output = OutputParams {
        name_template: number.to_string(),
        ..job.output.clone()
    };
    let export = Export::prepare(job.tools, job.clips, &timeline, &output, job.perf, dir)?;
    export
        .run(false, cancel, progress)
        .pop()
        .unwrap_or(Err(Error::NothingToExport))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Segment;

    fn clip(kills: &[f64]) -> ClipKills {
        ClipKills {
            cuts: None,
            duration: 100.0,
            kills: kills.to_vec(),
        }
    }

    #[test]
    fn clips_given_in_an_order_are_played_in_that_order() {
        let cut = CutParams {
            pre_roll: 5.0,
            post_roll: 5.0,
            max_gap: 1.0,
            ..CutParams::default()
        };
        let clips = [clip(&[10.0]), clip(&[]), clip(&[10.0]), clip(&[10.0])];
        let played = |order: &[usize], target| {
            let timeline = select_in(&clips, order, &cut, target, Fit::Around);
            timeline
                .videos
                .first()
                .map_or_else(Vec::new, |v| v.segments.iter().map(|s| s.clip).collect())
        };
        assert_eq!(played(&[3, 1, 0, 2], 1000.0), [3, 0, 2]);
        assert_eq!(played(&[2, 3, 0, 1], 1000.0), [2, 3, 0]);
        // The target stops the list where it is reached; the rest waits.
        assert_eq!(played(&[2, 3, 0], 10.0), [2]);
        // A clip that is not in the order is left out, and bad indices are ignored.
        assert_eq!(played(&[0, 9], 1000.0), [0]);
        // The same seed gives the same draw as before.
        let drawn = draw_order(4, 7);
        let mut sorted = drawn.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, [0, 1, 2, 3]);
        let by_seed = select(&clips, &cut, 1000.0, Fit::Around, 7);
        let by_order = select_in(&clips, &drawn, &cut, 1000.0, Fit::Around);
        assert_eq!(by_seed.videos[0].segments, by_order.videos[0].segments);
    }

    #[test]
    fn clips_are_drawn_at_random_until_the_kept_parts_reach_the_target() {
        let cut = CutParams {
            pre_roll: 5.0,
            post_roll: 5.0,
            max_gap: 1.0,
            ..CutParams::default()
        };
        // Long clips of which little is kept: 10 s, or 20 s in two parts.
        let clips = [
            clip(&[10.0]),
            clip(&[]),
            clip(&[10.0, 50.0]),
            clip(&[10.0]),
            clip(&[30.0]),
        ];
        let mut draws = std::collections::BTreeSet::new();
        for seed in 0..50 {
            let timeline = select(&clips, &cut, 25.0, Fit::Around, seed);
            assert_eq!(timeline.clips_without_kills, [1]);
            let segments = &timeline.videos[0].segments;
            let mut order: Vec<usize> = segments.iter().map(|s| s.clip).collect();
            order.dedup();
            // The kept length counts, not that of the clips: more are taken until
            // it is reached, and none after.
            let length: f64 = segments.iter().map(Segment::duration).sum();
            let last = order[order.len() - 1];
            let before: f64 = segments
                .iter()
                .filter(|s| s.clip != last)
                .map(Segment::duration)
                .sum();
            assert!(length >= 25.0 && before < 25.0, "{seed}: {order:?}");
            // A clip is taken whole.
            assert_eq!(
                segments.iter().filter(|s| s.clip == 2).count() % 2,
                0,
                "{seed}"
            );
            draws.insert(order);
        }
        assert!(draws.len() > 5, "{draws:?}");
        let again = |fit| select(&clips, &cut, 25.0, fit, 3);
        assert_eq!(again(Fit::Around), again(Fit::Around));
        let everything = select(&clips, &cut, 600.0, Fit::Around, 1);
        assert_eq!(everything.videos[0].segments.len(), 5);
        assert_eq!(
            select(&[clip(&[])], &cut, 60.0, Fit::Around, 1)
                .videos
                .len(),
            0
        );
    }

    #[test]
    fn at_most_never_goes_over_and_takes_what_still_fits() {
        let cut = CutParams {
            pre_roll: 5.0,
            post_roll: 5.0,
            max_gap: 1.0,
            ..CutParams::default()
        };
        // Kept parts of 10 s, 20 s (two), 10 s and 10 s: 50 s in all.
        let clips = [
            clip(&[10.0]),
            clip(&[10.0, 50.0]),
            clip(&[10.0]),
            clip(&[30.0]),
        ];
        for target in [5.0, 10.0, 25.0, 35.0, 49.0, 60.0] {
            for seed in 0..40 {
                let timeline = select(&clips, &cut, target, Fit::AtMost, seed);
                let length: f64 = timeline
                    .videos
                    .first()
                    .map_or(0.0, |v| v.segments.iter().map(Segment::duration).sum());
                assert!(length <= target - FILE_MARGIN, "{target} {seed}: {length}");
                // Whole clips only, and the room left is smaller than any clip left out.
                if let Some(video) = timeline.videos.first() {
                    let taken: std::collections::BTreeSet<usize> =
                        video.segments.iter().map(|s| s.clip).collect();
                    for out in (0..clips.len()).filter(|i| !taken.contains(i)) {
                        let own: f64 = select(&clips[out..=out], &cut, 1e9, Fit::Around, 0).videos
                            [0]
                        .segments
                        .iter()
                        .map(Segment::duration)
                        .sum();
                        assert!(
                            length + own + 0.1 > target - FILE_MARGIN,
                            "{target} {seed}: clip {out} would fit"
                        );
                    }
                }
            }
        }
        // Nothing fits in less than the shortest clip.
        let none = select(&clips, &cut, 5.0, Fit::AtMost, 0);
        assert!(none.videos.iter().all(|v| v.segments.is_empty()));
    }

    #[test]
    fn only_one_montage_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("montages.txt");
        let held = lock(&save).unwrap();
        assert!(matches!(lock(&save), Err(Error::MontageRunning)));
        drop(held);
        lock(&save).unwrap();
    }

    #[test]
    fn the_number_only_goes_up_and_a_damaged_save_is_not_a_reset() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("config").join("montages.txt");
        assert_eq!(last_number(&save).unwrap(), 0);
        save_number(&save, 7).unwrap();
        save_number(&save, 8).unwrap();
        assert_eq!(last_number(&save).unwrap(), 8);
        fs::write(&save, "").unwrap();
        assert!(matches!(last_number(&save), Err(Error::DamagedCounter(_))));
    }
}
