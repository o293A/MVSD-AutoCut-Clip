//! Kill detection: ffmpeg extracts the search area, the icon is matched in each
//! sample, hysteresis finds the rises and a second pass refines their instants.

pub mod hysteresis;
pub mod ncc;
pub mod roi;
pub mod template;

use std::collections::BTreeMap;
use std::path::Path;

use rayon::prelude::*;

use crate::cache::Cache;
use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::ffmpeg::{self, Tools, stream_frames};
use crate::model::{ClipInfo, Kill, ScoreCurve};
use crate::parallel;
use crate::params::DetectParams;
use ncc::{Matcher, Template};
use roi::Crop;

/// Bump whenever a change alters scores or refined instants: it empties the cache.
pub const ALGORITHM_VERSION: u32 = 2;
/// Half width of the window re-scanned around a rise, in seconds.
const REFINE_WINDOW: f64 = 0.3;
/// Score a native-rate frame must exceed to date a kill.
const REFINE_THRESHOLD: f64 = 0.6;
/// Windows re-scanned at once.
const REFINE_JOBS: usize = 8;
/// Frames scored together on the compute pool.
const BATCH: usize = 64;

/// What the analysis of one clip produced. It is independent of the thresholds,
/// so that changing them never needs the video again.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub curve: ScoreCurve,
    /// Refined instant of each rise already examined, by sample index.
    pub refined: BTreeMap<usize, f64>,
}

impl Analysis {
    /// The kills for these thresholds, instantly. A rise that was never refined
    /// keeps its sample instant until [`Detector::refine`] runs.
    #[must_use]
    pub fn kills(&self, params: &DetectParams) -> Vec<Kill> {
        let mut kills: Vec<Kill> = hysteresis::rises(&self.curve, params)
            .into_iter()
            .map(|i| Kill {
                time: self
                    .refined
                    .get(&i)
                    .copied()
                    .unwrap_or_else(|| sample_time(i, self.curve.scan_fps)),
                score: self.curve.scores[i],
                manual: false,
            })
            .collect();
        kills.sort_by(|a, b| a.time.total_cmp(&b.time));
        // `dedup_by` hands over (later, kept).
        kills.dedup_by(|later, kept| later.time - kept.time < params.min_kill_gap);
        kills
    }
}

fn sample_time(index: usize, scan_fps: u32) -> f64 {
    // Sample indices are far below 2^52.
    #[allow(clippy::cast_precision_loss)]
    let index = index as f64;
    index / f64::from(scan_fps)
}

/// The frame where the rise sampled at frame `at` begins: the last upward crossing
/// of the refinement threshold up to there. When the icon relaunches without
/// falling that low, the frame following the dip.
fn onset(scores: &[f64], at: usize) -> Option<usize> {
    let before = &scores[..scores.len().min(at + 1)];
    let above = |s: f64| s > REFINE_THRESHOLD;
    if let Some(i) = before.windows(2).rposition(|w| !above(w[0]) && above(w[1])) {
        return Some(i + 1);
    }
    let dip = (0..before.len()).min_by(|&a, &b| before[a].total_cmp(&before[b]))?;
    (dip..scores.len()).find(|&i| i > dip && above(scores[i]))
}

/// Detection settings turned into what the analysis needs.
#[derive(Debug)]
pub struct Detector {
    tools: Tools,
    params: DetectParams,
    templates: Vec<Template>,
    hwaccel: bool,
}

impl Detector {
    /// # Errors
    /// Returns an error if the parameters are invalid or the icon cannot be loaded.
    pub fn new(tools: Tools, params: DetectParams, hwaccel: bool) -> Result<Self> {
        params.validate()?;
        let templates = template::builtin(&params.template_scales)?;
        Ok(Self {
            tools,
            params,
            templates,
            hwaccel,
        })
    }

    #[must_use]
    pub fn params(&self) -> &DetectParams {
        &self.params
    }

    /// Scores a clip and refines its kills, going through the cache when given one.
    /// `progress` receives values from 0 to 1.
    ///
    /// # Errors
    /// Returns an error if the video cannot be decoded or the work is cancelled.
    /// A cache that cannot be written is only logged.
    pub fn analyze(
        &self,
        clip: &ClipInfo,
        cache: Option<&Cache>,
        cancel: &CancelToken,
        progress: &(dyn Fn(f64) + Sync),
    ) -> Result<Analysis> {
        let key = match cache {
            Some(_) => Some(Cache::key(clip, &self.params)?),
            None => None,
        };
        let cached = cache.zip(key.as_ref()).and_then(|(c, k)| c.load(k));
        let (mut analysis, mut changed) = if let Some(analysis) = cached {
            (analysis, false)
        } else {
            let curve = self.scan(clip, cancel, progress)?;
            let refined = BTreeMap::new();
            (Analysis { curve, refined }, true)
        };
        changed |= self.refine(clip, &mut analysis, cancel)?;
        if changed
            && let Some((cache, key)) = cache.zip(key.as_ref())
            && let Err(error) = cache.store(key, &analysis)
        {
            tracing::warn!(%error, "analysis not cached");
        }
        progress(1.0);
        Ok(analysis)
    }

    /// Dates, to the frame, the rises that have not been examined yet. Returns
    /// whether anything was added.
    ///
    /// # Errors
    /// Returns an error if the video cannot be decoded or the work is cancelled.
    pub fn refine(
        &self,
        clip: &ClipInfo,
        analysis: &mut Analysis,
        cancel: &CancelToken,
    ) -> Result<bool> {
        let missing: Vec<usize> = hysteresis::rises(&analysis.curve, &self.params)
            .into_iter()
            .filter(|i| !analysis.refined.contains_key(i))
            .collect();
        let found = parallel::map(missing.len(), REFINE_JOBS, |n| {
            let i = missing[n];
            let coarse = sample_time(i, analysis.curve.scan_fps);
            Ok((i, self.refine_one(clip, coarse, cancel)?))
        })
        .into_iter()
        .collect::<Result<Vec<(usize, f64)>>>()?;
        let changed = !found.is_empty();
        analysis.refined.extend(found);
        Ok(changed)
    }

    fn refine_one(&self, clip: &ClipInfo, coarse: f64, cancel: &CancelToken) -> Result<f64> {
        let start = (coarse - REFINE_WINDOW).max(0.0);
        let length = coarse + REFINE_WINDOW - start;
        let fps = clip.media.fps;
        let mut scores = Vec::new();
        // Starting a hardware decoder costs more than decoding so few frames.
        self.decode(clip, fps, Some((start, length)), false, cancel, |score| {
            scores.push(score);
        })?;
        // Frame indices of a 0.6 s window are tiny and non-negative.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let time = {
            let at = ((coarse - start) * fps).round() as usize;
            onset(&scores, at).map_or(coarse, |i| start + i as f64 / fps)
        };
        Ok(time)
    }

    fn scan(
        &self,
        clip: &ClipInfo,
        cancel: &CancelToken,
        progress: &(dyn Fn(f64) + Sync),
    ) -> Result<ScoreCurve> {
        let fps = f64::from(self.params.scan_fps);
        let expected = (clip.media.duration * fps).max(1.0);
        let scan = |hwaccel: bool| {
            let mut scores: Vec<f32> = Vec::new();
            self.decode(clip, fps, None, hwaccel, cancel, |score| {
                // The curve only needs single precision.
                #[allow(clippy::cast_possible_truncation)]
                scores.push(score as f32);
                #[allow(clippy::cast_precision_loss)]
                progress((scores.len() as f64 / expected).min(0.99));
            })
            .map(|()| scores)
        };
        let scores = match scan(self.hwaccel) {
            Err(Error::Ffmpeg { detail, .. }) if self.hwaccel => {
                tracing::warn!(%detail, "hardware decoding failed, retrying in software");
                scan(false)
            }
            other => other,
        }?;
        Ok(ScoreCurve {
            scan_fps: self.params.scan_fps,
            scores,
        })
    }

    /// Streams the search area at `fps` and hands the score of each frame to `sink`.
    /// Sample `i` is the frame shown at `start + i / fps`.
    fn decode(
        &self,
        clip: &ClipInfo,
        fps: f64,
        window: Option<(f64, f64)>,
        hwaccel: bool,
        cancel: &CancelToken,
        mut sink: impl FnMut(f64),
    ) -> Result<()> {
        let crop = Crop::new(self.params.roi, clip.media.width, clip.media.height);
        let (width, height) = (crop.out_width as usize, crop.out_height as usize);
        if self.templates.iter().all(|t| t.side() > width.min(height)) {
            return Err(Error::InvalidMedia {
                path: clip.path.clone(),
                reason: "frame too narrow for the kill icon".into(),
            });
        }
        let path: &Path = &clip.path;
        let absolute = std::path::absolute(path).map_err(Error::io(path))?;
        let mut command = ffmpeg::command(&self.tools.ffmpeg);
        command.args(["-v", "error", "-nostdin"]);
        if hwaccel {
            command.args(["-hwaccel", "auto"]);
        }
        if let Some((start, length)) = window {
            command.args(["-ss", &start.to_string(), "-t", &length.to_string()]);
        }
        command
            .args(ffmpeg::INPUT_GUARD)
            .arg("-i")
            .arg(absolute)
            .args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf"])
            .arg(format!(
                "fps={fps}:round=up:start_time=0,{}",
                crop.filters()
            ))
            .args(["-f", "rawvideo", "pipe:1"]);
        let frame_len = width * height;
        let mut batch = Vec::with_capacity(frame_len * BATCH);
        let mut flush = |batch: &mut Vec<u8>| {
            let scores: Vec<f64> = batch
                .par_chunks_exact(frame_len)
                .map_init(Matcher::default, |matcher, frame| {
                    matcher.best_score(width, frame, &self.templates)
                })
                .collect();
            scores.into_iter().for_each(&mut sink);
            batch.clear();
        };
        stream_frames(command, path, frame_len, cancel, |frame| {
            batch.extend_from_slice(frame);
            if batch.len() == frame_len * BATCH {
                flush(&mut batch);
            }
        })?;
        flush(&mut batch);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onset_is_the_last_crossing_or_follows_the_dip() {
        assert_eq!(onset(&[0.2, 0.65, 0.2, 0.3, 0.65, 0.8], 5), Some(4));
        assert_eq!(onset(&[0.97, 0.97, 0.66, 0.68, 0.8], 4), Some(3));
        // Above the threshold from the first frame, still rising.
        assert_eq!(onset(&[0.63, 0.65, 0.8], 2), Some(1));
        assert_eq!(onset(&[], 3), None);
    }

    #[test]
    fn kills_use_refined_instants_and_drop_duplicates() {
        let mut scores = vec![0.1_f32; 40];
        for i in [10, 20, 22] {
            scores[i] = 0.9;
        }
        let mut analysis = Analysis {
            curve: ScoreCurve {
                scan_fps: 10,
                scores,
            },
            refined: BTreeMap::new(),
        };
        let params = DetectParams::default();
        let times = |a: &Analysis, p: &DetectParams| -> Vec<f64> {
            a.kills(p).iter().map(|k| k.time).collect()
        };
        assert_eq!(times(&analysis, &params), [1.0, 2.0]);
        analysis.refined.insert(10, 0.9);
        analysis.refined.insert(22, 2.4);
        assert_eq!(times(&analysis, &params), [0.9, 2.0, 2.4]);
        let wide = DetectParams {
            min_kill_gap: 0.5,
            ..params
        };
        assert_eq!(times(&analysis, &wide), [0.9, 2.0]);
    }
}
