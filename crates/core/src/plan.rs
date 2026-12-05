//! From kill instants to the videos to produce. Pure: no input or output.

use crate::model::{Segment, Timeline, VideoPlan};
use crate::params::{CutParams, OutputMode, OutputParams};

/// Absorbs the rounding of subtractions such as `6.2 - 1.2`.
const EPSILON: f64 = 1e-9;
/// A segment shorter than this (no pre-roll nor post-roll) is widened to it.
pub const MIN_SEGMENT: f64 = 0.1;

/// What the planner needs to know about one clip.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipKills {
    pub duration: f64,
    pub kills: Vec<f64>,
    /// Passages set by hand, `(start, end)` sorted and disjoint: they replace those
    /// the kills would give. An empty list leaves the clip out.
    pub cuts: Option<Vec<(f64, f64)>>,
}

/// Plans the videos for `clips`, given in playback order. Parameters are assumed
/// valid. `Segment::clip` indexes into `clips`.
#[must_use]
pub fn plan(clips: &[ClipKills], cut: &CutParams, output: &OutputParams) -> Timeline {
    let mut all = Vec::new();
    let mut clips_without_kills = Vec::new();
    for (index, clip) in clips.iter().enumerate() {
        let segments = segments_of(index, clip, cut);
        match segments {
            Some(segments) => all.extend(segments),
            None => clips_without_kills.push(index),
        }
    }
    let limit = output.target_duration + output.tolerance + EPSILON;
    let videos = match output.mode {
        OutputMode::Split => split(all, limit),
        OutputMode::Best => single(best(all, output.target_duration, limit)),
        OutputMode::All => single(all),
    };
    Timeline {
        videos,
        clips_without_kills,
    }
}

/// The kept segments of one clip, or `None` if it has no usable kill.
pub(crate) fn segments_of(index: usize, clip: &ClipKills, cut: &CutParams) -> Option<Vec<Segment>> {
    let duration = clip.duration;
    if !(duration.is_finite() && duration > 0.0) {
        return None;
    }
    let mut kills: Vec<f64> = clip
        .kills
        .iter()
        .copied()
        .filter(|k| k.is_finite())
        .map(|k| k.clamp(0.0, duration))
        .collect();
    kills.sort_by(f64::total_cmp);
    if let Some(cuts) = &clip.cuts {
        return Some(by_hand(index, duration, cuts, &kills));
    }
    if kills.is_empty() {
        return None;
    }

    let mut segments: Vec<Segment> = Vec::new();
    for group in kills.chunk_by(|a, b| b - a <= cut.max_gap + EPSILON) {
        let (first, last) = (group[0], group[group.len() - 1]);
        let mut start = (first - cut.pre_roll).max(0.0);
        let mut end = (last + cut.post_roll).min(duration);
        if end - start < MIN_SEGMENT {
            end = (start + MIN_SEGMENT).min(duration);
            start = (end - MIN_SEGMENT).max(0.0);
        }
        match segments.last_mut() {
            Some(previous)
                if start <= previous.end || start - previous.end < cut.merge_gap - EPSILON =>
            {
                previous.end = previous.end.max(end);
                previous.kills.extend_from_slice(group);
            }
            _ => segments.push(Segment {
                clip: index,
                start,
                end,
                kills: group.to_vec(),
            }),
        }
    }
    segments.retain(|s| s.kills.len() >= cut.min_kills_per_segment as usize);
    Some(segments)
}

/// The passages set by hand, kept within the clip. Those that touch, as after a
/// cut in two, make one: nothing is missing between them.
fn by_hand(index: usize, duration: f64, cuts: &[(f64, f64)], kills: &[f64]) -> Vec<Segment> {
    let mut joined: Vec<(f64, f64)> = Vec::new();
    for &(start, end) in cuts {
        match joined.last_mut() {
            Some(previous) if start - previous.1 <= EPSILON => previous.1 = previous.1.max(end),
            _ => joined.push((start, end)),
        }
    }
    joined
        .into_iter()
        .filter_map(|(start, end)| {
            let (start, end) = (start.max(0.0), end.min(duration));
            (end - start >= MIN_SEGMENT - EPSILON).then(|| Segment {
                clip: index,
                start,
                end,
                kills: kills
                    .iter()
                    .copied()
                    .filter(|&k| start <= k && k <= end)
                    .collect(),
            })
        })
        .collect()
}

fn single(segments: Vec<Segment>) -> Vec<VideoPlan> {
    if segments.is_empty() {
        Vec::new()
    } else {
        vec![VideoPlan { segments }]
    }
}

/// Fills one video after the other; a segment is never cut in two, so one longer
/// than the limit gets a video of its own.
fn split(segments: Vec<Segment>, limit: f64) -> Vec<VideoPlan> {
    let mut videos: Vec<VideoPlan> = Vec::new();
    let mut length = 0.0;
    for segment in segments {
        let duration = segment.duration();
        match videos.last_mut() {
            Some(video) if length + duration <= limit => {
                video.segments.push(segment);
                length += duration;
            }
            _ => {
                length = duration;
                videos.push(VideoPlan {
                    segments: vec![segment],
                });
            }
        }
    }
    videos
}

/// Takes segments from the best down until the target is reached, skipping those
/// that would exceed the limit, then restores the original order. If even the
/// shortest is too long, the best one is kept alone.
fn best(segments: Vec<Segment>, target: f64, limit: f64) -> Vec<Segment> {
    // Counts of kills are tiny.
    #[allow(clippy::cast_precision_loss)]
    let density = |s: &Segment| s.kills.len() as f64 / s.duration().max(MIN_SEGMENT);
    let mut ranked: Vec<usize> = (0..segments.len()).collect();
    // Stable: among equals, the earlier segment wins.
    ranked.sort_by(|&a, &b| {
        let (a, b) = (&segments[a], &segments[b]);
        (b.kills.len().cmp(&a.kills.len())).then_with(|| density(b).total_cmp(&density(a)))
    });
    let mut keep = vec![false; segments.len()];
    let mut length = 0.0;
    for &i in &ranked {
        if length >= target - EPSILON {
            break;
        }
        let duration = segments[i].duration();
        if length + duration <= limit {
            keep[i] = true;
            length += duration;
        }
    }
    if !keep.contains(&true)
        && let Some(&first) = ranked.first()
    {
        keep[first] = true;
    }
    segments
        .into_iter()
        .zip(keep)
        .filter_map(|(segment, keep)| keep.then_some(segment))
        .collect()
}

#[cfg(test)]
#[allow(clippy::float_cmp, clippy::needless_pass_by_value)]
mod tests {
    use super::*;

    fn clip(duration: f64, kills: &[f64]) -> ClipKills {
        ClipKills {
            cuts: None,
            duration,
            kills: kills.to_vec(),
        }
    }

    fn run(clips: &[ClipKills], cut: CutParams, mode: OutputMode) -> Timeline {
        let output = OutputParams {
            mode,
            ..OutputParams::default()
        };
        plan(clips, &cut, &output)
    }

    /// `(clip, start, end, kills)` of every segment of every video, rounded.
    fn spans(timeline: &Timeline) -> Vec<Vec<(usize, f64, f64, usize)>> {
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        timeline
            .videos
            .iter()
            .map(|v| {
                v.segments
                    .iter()
                    .map(|s| (s.clip, round(s.start), round(s.end), s.kills.len()))
                    .collect()
            })
            .collect()
    }

    fn one(clips: &[ClipKills], cut: CutParams) -> Vec<(usize, f64, f64, usize)> {
        spans(&run(clips, cut, OutputMode::All)).concat()
    }

    #[test]
    fn nothing_in_nothing_out() {
        let t = run(&[], CutParams::default(), OutputMode::Split);
        assert_eq!(t, Timeline::default());
        let clips = [clip(10.0, &[]), clip(0.0, &[1.0]), clip(10.0, &[f64::NAN])];
        for mode in [OutputMode::Split, OutputMode::Best, OutputMode::All] {
            let t = run(&clips, CutParams::default(), mode);
            assert_eq!(t.videos.len(), 0);
            assert_eq!(t.clips_without_kills, [0, 1, 2]);
        }
    }

    #[test]
    fn rolls_are_clamped_to_the_clip() {
        let cut = CutParams::default;
        assert_eq!(one(&[clip(20.0, &[0.5])], cut()), [(0, 0.0, 1.2, 1)]);
        assert_eq!(one(&[clip(20.0, &[19.9])], cut()), [(0, 17.9, 20.0, 1)]);
        assert_eq!(one(&[clip(1.5, &[1.0])], cut()), [(0, 0.0, 1.5, 1)]);
    }

    #[test]
    fn a_gap_equal_to_max_gap_stays_in_the_segment() {
        let cut = CutParams::default;
        // 6.2 - 1.2 is slightly above 5.0 in binary floating point.
        assert_eq!(one(&[clip(30.0, &[6.2, 1.2])], cut()), [(0, 0.0, 6.9, 2)]);
        assert_eq!(
            one(&[clip(30.0, &[3.0, 8.01])], cut()),
            [(0, 1.0, 3.7, 1), (0, 6.01, 8.71, 1)]
        );
    }

    #[test]
    fn close_segments_are_merged() {
        let cut = |merge_gap| CutParams {
            max_gap: 1.0,
            merge_gap,
            ..CutParams::default()
        };
        // Segments [1.0, 3.7] and [3.9, 6.6]: 0.2 apart.
        let clips = [clip(30.0, &[3.0, 5.9])];
        assert_eq!(one(&clips, cut(0.3)), [(0, 1.0, 6.6, 2)]);
        assert_eq!(one(&clips, cut(0.2)).len(), 2);
        // Overlapping segments merge whatever the merge gap.
        assert_eq!(
            one(&[clip(30.0, &[3.0, 5.0])], cut(0.0)),
            [(0, 1.0, 5.7, 2)]
        );
    }

    #[test]
    fn small_segments_are_dropped_on_request() {
        let cut = CutParams {
            min_kills_per_segment: 2,
            ..CutParams::default()
        };
        let t = run(&[clip(60.0, &[5.0, 30.0, 31.0])], cut, OutputMode::All);
        assert_eq!(spans(&t), [[(0, 28.0, 31.7, 2)]]);
        assert_eq!(t.clips_without_kills.len(), 0);
    }

    #[test]
    fn empty_rolls_still_give_a_visible_segment() {
        let cut = CutParams {
            pre_roll: 0.0,
            post_roll: 0.0,
            ..CutParams::default()
        };
        assert_eq!(
            one(&[clip(10.0, &[10.0])], cut.clone()),
            [(0, 9.9, 10.0, 1)]
        );
        assert_eq!(one(&[clip(10.0, &[4.0])], cut), [(0, 4.0, 4.1, 1)]);
    }

    /// Clips of one kill each, kept whole: a segment lasts as long as its clip.
    fn blocks(durations: &[f64]) -> Vec<ClipKills> {
        durations.iter().map(|&d| clip(d, &[d / 2.0])).collect()
    }

    fn whole() -> CutParams {
        CutParams {
            pre_roll: 30.0,
            post_roll: 30.0,
            ..CutParams::default()
        }
    }

    fn clips_of(timeline: &Timeline) -> Vec<Vec<usize>> {
        timeline
            .videos
            .iter()
            .map(|v| v.segments.iter().map(|s| s.clip).collect())
            .collect()
    }

    #[test]
    fn split_starts_a_video_when_the_limit_would_be_passed() {
        let clips = blocks(&[30.0, 30.0, 10.0, 5.0, 60.0, 20.0]);
        let t = run(&clips, whole(), OutputMode::Split);
        assert_eq!(clips_of(&t), [vec![0, 1, 2], vec![3, 4], vec![5]]);
        let mut short = whole();
        short.pre_roll = 20.0;
        let output = OutputParams {
            target_duration: 10.0,
            tolerance: 0.0,
            ..OutputParams::default()
        };
        let t = plan(&blocks(&[40.0, 4.0]), &short, &output);
        assert_eq!(clips_of(&t), [vec![0], vec![1]]);
    }

    #[test]
    fn best_keeps_the_richest_segments_in_order() {
        let clips = [
            clip(30.0, &[15.0]),
            clip(30.0, &[14.0, 15.0, 16.0]),
            clip(20.0, &[10.0]),
            clip(30.0, &[14.0, 16.0]),
        ];
        let t = run(&clips, whole(), OutputMode::Best);
        // Clips 1 and 3 first (60 s): the target is reached.
        assert_eq!(clips_of(&t), [vec![1, 3]]);
        // Equal counts: the denser clip 2 precedes clip 0.
        let t = run(&clips[..3], whole(), OutputMode::Best);
        assert_eq!(clips_of(&t), [vec![1, 2]]);
    }

    #[test]
    fn best_keeps_something_even_if_all_is_too_long() {
        let output = OutputParams {
            mode: OutputMode::Best,
            target_duration: 10.0,
            tolerance: 0.0,
            ..OutputParams::default()
        };
        let t = plan(&blocks(&[40.0, 50.0]), &whole(), &output);
        assert_eq!(clips_of(&t), [vec![0]]);
    }

    #[test]
    fn passages_set_by_hand_replace_those_of_the_kills() {
        let by_hand = |cuts: Vec<(f64, f64)>| ClipKills {
            cuts: Some(cuts),
            ..clip(20.0, &[5.0, 15.0])
        };
        let clips = [by_hand(vec![(1.0, 2.0), (14.0, 99.0)]), by_hand(vec![])];
        let timeline = plan(&clips, &CutParams::default(), &OutputParams::default());
        let found: Vec<_> = timeline.videos[0]
            .segments
            .iter()
            .map(|s| (s.clip, s.start, s.end, s.kills.len()))
            .collect();
        assert_eq!(found, [(0, 1.0, 2.0, 0), (0, 14.0, 20.0, 1)]);
        assert_eq!(timeline.clips_without_kills, [0_usize; 0]);

        let split = [by_hand(vec![(1.0, 5.0), (5.0, 8.0), (9.0, 10.0)])];
        let timeline = plan(&split, &CutParams::default(), &OutputParams::default());
        let found: Vec<_> = timeline.videos[0]
            .segments
            .iter()
            .map(|s| (s.start, s.end, s.kills.len()))
            .collect();
        assert_eq!(found, [(1.0, 8.0, 1), (9.0, 10.0, 0)]);
    }
}
