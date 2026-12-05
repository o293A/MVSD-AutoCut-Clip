//! Properties the planner holds for any kills and any valid parameters.
#![allow(clippy::unwrap_used)]

use mvsd_autocut_core::model::{Segment, Timeline};
use mvsd_autocut_core::params::{CutParams, OutputMode, OutputParams};
use mvsd_autocut_core::plan::{ClipKills, plan};
use proptest::prelude::*;

fn clip() -> impl Strategy<Value = ClipKills> {
    (0.05_f64..300.0).prop_flat_map(|duration| {
        proptest::collection::vec(0.0..=duration, 0..25).prop_map(move |kills| ClipKills {
            duration,
            kills,
            cuts: None,
        })
    })
}

fn cut() -> impl Strategy<Value = CutParams> {
    (
        0.0_f64..=30.0,
        0.0_f64..=30.0,
        0.0_f64..=120.0,
        0.0_f64..=30.0,
    )
        .prop_map(|(pre_roll, post_roll, max_gap, merge_gap)| CutParams {
            pre_roll,
            post_roll,
            max_gap,
            merge_gap,
            ..CutParams::default()
        })
}

fn output() -> impl Strategy<Value = OutputParams> {
    (5.0_f64..300.0, 0.0_f64..1.0).prop_map(|(target_duration, share)| OutputParams {
        target_duration,
        tolerance: share * target_duration * 0.99,
        ..OutputParams::default()
    })
}

fn segments(timeline: &Timeline) -> Vec<Segment> {
    timeline
        .videos
        .iter()
        .flat_map(|v| v.segments.clone())
        .collect()
}

proptest! {
    #[test]
    fn segments_are_sorted_disjoint_in_bounds_and_hold_each_kill_once(
        clips in proptest::collection::vec(clip(), 0..6),
        cut in cut(),
        output in output(),
    ) {
        prop_assert!(cut.validate().is_ok() && output.validate().is_ok());
        let all = plan(&clips, &cut, &OutputParams { mode: OutputMode::All, ..output.clone() });
        let found = segments(&all);
        for s in &found {
            prop_assert!(s.start >= 0.0 && s.start < s.end && s.end <= clips[s.clip].duration);
            prop_assert!(s.kills.iter().all(|&k| s.start <= k && k <= s.end), "{s:?}");
        }
        for pair in found.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            prop_assert!(a.clip < b.clip || (a.clip == b.clip && a.end < b.start), "{a:?} {b:?}");
        }
        for (i, clip) in clips.iter().enumerate() {
            let mut expected = clip.kills.clone();
            expected.sort_by(f64::total_cmp);
            let held: Vec<f64> = found
                .iter()
                .filter(|s| s.clip == i)
                .flat_map(|s| s.kills.clone())
                .collect();
            prop_assert_eq!(held, expected);
            prop_assert_eq!(all.clips_without_kills.contains(&i), clip.kills.is_empty());
        }

        let limit = output.target_duration + output.tolerance + 1e-6;
        let split = plan(&clips, &cut, &OutputParams { mode: OutputMode::Split, ..output.clone() });
        prop_assert_eq!(segments(&split), found.clone());
        for (n, video) in split.videos.iter().enumerate() {
            prop_assert!(video.duration() <= limit || video.segments.len() == 1);
            if let Some(next) = split.videos.get(n + 1) {
                prop_assert!(video.duration() + next.segments[0].duration() > limit - 2e-6);
            }
        }

        let best = plan(&clips, &cut, &OutputParams { mode: OutputMode::Best, ..output.clone() });
        prop_assert_eq!(best.videos.len(), usize::from(!found.is_empty()));
        for video in &best.videos {
            prop_assert!(video.duration() <= limit || video.segments.len() == 1);
            // A subsequence of all segments, in the same order.
            let mut rest = found.iter();
            prop_assert!(video.segments.iter().all(|s| rest.any(|r| r == s)));
        }
    }
}
