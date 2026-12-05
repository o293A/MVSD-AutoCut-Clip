//! From a score curve to kill instants. Pure functions.

use crate::model::ScoreCurve;
use crate::params::DetectParams;

/// Indices of the samples where a kill starts: the first one above the high
/// threshold since the score last fell below the low threshold.
#[must_use]
pub fn rises(curve: &ScoreCurve, params: &DetectParams) -> Vec<usize> {
    let mut armed = true;
    let mut found = Vec::new();
    for (i, &score) in curve.scores.iter().enumerate() {
        let score = f64::from(score);
        if score < params.low_threshold {
            armed = true;
        } else if armed && score > params.high_threshold {
            armed = false;
            found.push(i);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(scores: &[f32]) -> Vec<usize> {
        let curve = ScoreCurve {
            scan_fps: 10,
            scores: scores.to_vec(),
        };
        rises(&curve, &DetectParams::default())
    }

    #[test]
    fn one_kill_per_rise() {
        assert_eq!(run(&[]), [0_usize; 0]);
        assert_eq!(run(&[0.9, 0.9]), [0]);
        assert_eq!(run(&[0.2, 0.6, 0.65, 0.8, 0.9, 0.69, 0.8]), [3]);
        // The icon relaunches without disappearing.
        assert_eq!(run(&[0.97, 0.66, 0.9]), [0, 2]);
        assert_eq!(run(&[0.8, 0.4, 0.8, 0.2, 0.71]), [0, 2, 4]);
    }

    #[test]
    fn thresholds_are_strict() {
        assert_eq!(run(&[0.69, 0.70]), [0_usize; 0]);
        assert_eq!(run(&[0.8, 0.68, 0.8]), [0]);
    }
}
