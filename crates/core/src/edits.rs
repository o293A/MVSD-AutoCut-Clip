//! Manual corrections of one clip, kept next to it in `<clip>.autocut.json`.
//! They take precedence over detection.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::params::CutParams;
use crate::plan::{ClipKills, MIN_SEGMENT, segments_of};

const SUFFIX: &str = ".autocut.json";
const MAX_BYTES: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 1000;
/// Kills closer than this, in seconds, are one.
const SAME_KILL: f64 = 0.05;
/// Loudest a clip may be made, as a multiple of its recorded sound.
pub const MAX_VOLUME: f64 = 2.0;

/// A passage set by hand.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub start: f64,
    pub end: f64,
    pub enabled: bool,
}

/// What the user changed; `None` means "as detected" or "as planned".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Edits {
    pub kills: Option<Vec<f64>>,
    /// Sorted and disjoint.
    pub cuts: Option<Vec<Cut>>,
    /// Volume of the sound of the clip, from 0 to `MAX_VOLUME`; `None` is as recorded.
    pub volume: Option<f64>,
}

impl Edits {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kills.is_none() && self.cuts.is_none() && self.volume.is_none()
    }

    /// The volume in force, 1.0 being the sound as recorded.
    #[must_use]
    pub fn volume(&self) -> f64 {
        self.volume.unwrap_or(1.0)
    }

    /// Sets the volume, to the nearest percent within bounds.
    pub fn set_volume(&mut self, volume: f64) {
        let volume = if volume.is_finite() {
            (volume.clamp(0.0, MAX_VOLUME) * 100.0).round() / 100.0
        } else {
            1.0
        };
        self.volume = ((volume - 1.0).abs() > 1e-9).then_some(volume);
    }

    /// The kills in force, given those `detected`.
    #[must_use]
    pub fn kills<'a>(&'a self, detected: &'a [f64]) -> &'a [f64] {
        self.kills.as_deref().unwrap_or(detected)
    }

    /// What the planner is given.
    #[must_use]
    pub fn apply(&self, duration: f64, detected: &[f64]) -> ClipKills {
        ClipKills {
            duration,
            kills: self.kills(detected).to_vec(),
            cuts: self.cuts.as_ref().map(|cuts| {
                cuts.iter()
                    .filter(|c| c.enabled)
                    .map(|c| (c.start, c.end))
                    .collect()
            }),
        }
    }

    /// Every passage of the clip, disabled ones included.
    #[must_use]
    pub fn passages(&self, duration: f64, detected: &[f64], params: &CutParams) -> Vec<Cut> {
        if let Some(cuts) = &self.cuts {
            return cuts.clone();
        }
        planned(duration, self.kills(detected), params)
    }

    /// Adds a kill at `time`. Passages set by hand are kept; one is added if the
    /// kill falls outside all of them.
    pub fn add_kill(&mut self, time: f64, duration: f64, detected: &[f64], params: &CutParams) {
        let time = time.clamp(0.0, duration);
        let mut kills = self.kills(detected).to_vec();
        // A second click at the same place is not a second kill.
        if kills.iter().any(|k| (k - time).abs() < SAME_KILL) {
            return;
        }
        kills.push(time);
        kills.sort_by(f64::total_cmp);
        kills.truncate(MAX_ENTRIES);
        self.kills = Some(kills);
        if let Some(cuts) = &mut self.cuts
            && !cuts.iter().any(|c| c.start <= time && time <= c.end)
        {
            for mut new in planned(duration, &[time], params) {
                // Squeezed between its neighbours.
                for cut in cuts.iter() {
                    if cut.end <= time {
                        new.start = new.start.max(cut.end);
                    } else {
                        new.end = new.end.min(cut.start);
                    }
                }
                if new.end - new.start >= MIN_SEGMENT && cuts.len() < MAX_ENTRIES {
                    cuts.push(new);
                }
            }
            cuts.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
    }

    /// Removes kill `index` of the kills in force, and the hand-set passage that
    /// held no other.
    pub fn remove_kill(&mut self, index: usize, detected: &[f64]) {
        let mut kills = self.kills(detected).to_vec();
        if index >= kills.len() {
            return;
        }
        let gone = kills.remove(index);
        if let Some(cuts) = &mut self.cuts {
            cuts.retain(|c| {
                let held = c.start <= gone && gone <= c.end;
                !held || kills.iter().any(|&k| c.start <= k && k <= c.end)
            });
        }
        self.kills = Some(kills);
    }

    /// The file holding the corrections of `clip`.
    #[must_use]
    pub fn sidecar(clip: &Path) -> PathBuf {
        let mut name = OsString::from(clip.as_os_str());
        name.push(SUFFIX);
        PathBuf::from(name)
    }

    /// No file means no correction.
    ///
    /// # Errors
    /// Returns an error if the file exists but is unreadable, too large or invalid:
    /// it is then neither ignored nor overwritten.
    pub fn load(clip: &Path) -> Result<Self> {
        let path = Self::sidecar(clip);
        let damaged = || Error::DamagedEdits(path.clone());
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(Error::io(&path)(e)),
        };
        let mut text = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut text)
            .map_err(Error::io(&path))?;
        if text.len() as u64 > MAX_BYTES {
            return Err(damaged());
        }
        let edits: Self = serde_json::from_slice(&text).map_err(|_| damaged())?;
        if edits.valid() {
            Ok(edits)
        } else {
            Err(damaged())
        }
    }

    fn valid(&self) -> bool {
        let time = |t: f64| t.is_finite() && t >= 0.0;
        let kills = self.kills.as_deref().unwrap_or_default();
        let cuts = self.cuts.as_deref().unwrap_or_default();
        self.volume
            .is_none_or(|v| v.is_finite() && (0.0..=MAX_VOLUME).contains(&v))
            && kills.len() <= MAX_ENTRIES
            && cuts.len() <= MAX_ENTRIES
            && kills.iter().all(|&k| time(k))
            && cuts.iter().all(|c| time(c.start) && c.end > c.start)
            && cuts.iter().all(|c| c.end.is_finite())
            && cuts.windows(2).all(|w| w[0].end <= w[1].start)
    }

    /// Writes the file atomically; with no correction left, removes it.
    ///
    /// # Errors
    /// Returns an error if the corrections are invalid or cannot be written.
    pub fn save(&self, clip: &Path) -> Result<()> {
        let path = Self::sidecar(clip);
        if self.is_empty() {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::io(&path)(e)),
                _ => Ok(()),
            };
        }
        if !self.valid() {
            return Err(Error::DamagedEdits(path));
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        let text =
            serde_json::to_vec(self).map_err(|e| Error::io(&path)(std::io::Error::other(e)))?;
        let mut file = tempfile::Builder::new()
            .suffix(".part")
            .tempfile_in(dir)
            .map_err(Error::io(dir))?;
        file.write_all(&text).map_err(Error::io(&path))?;
        file.persist(&path).map_err(|e| Error::io(&path)(e.error))?;
        Ok(())
    }
}

/// The passages the planner makes of `kills`.
fn planned(duration: f64, kills: &[f64], params: &CutParams) -> Vec<Cut> {
    let clip = ClipKills {
        duration,
        kills: kills.to_vec(),
        cuts: None,
    };
    segments_of(0, &clip, params)
        .unwrap_or_default()
        .iter()
        .map(|s| Cut {
            start: s.start,
            end: s.end,
            enabled: true,
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    fn spans(cuts: &[Cut]) -> Vec<(f64, f64, bool)> {
        cuts.iter().map(|c| (c.start, c.end, c.enabled)).collect()
    }

    #[test]
    fn corrections_take_precedence_and_follow_the_kills() {
        let params = CutParams {
            pre_roll: 2.0,
            post_roll: 1.0,
            ..CutParams::default()
        };
        let detected = [10.0, 30.0];
        let mut edits = Edits::default();
        assert_eq!(edits.apply(60.0, &detected).kills, detected);
        assert_eq!(
            spans(&edits.passages(60.0, &detected, &params)),
            [(8.0, 11.0, true), (28.0, 31.0, true)]
        );

        edits.add_kill(50.0, 60.0, &detected, &params);
        assert_eq!(edits.kills(&detected), [10.0, 30.0, 50.0]);
        edits.add_kill(50.01, 60.0, &detected, &params);
        edits.remove_kill(0, &detected);
        assert_eq!(edits.kills(&detected), [30.0, 50.0]);
        edits.remove_kill(9, &detected);

        let mut cuts = edits.passages(60.0, &detected, &params);
        cuts[0].enabled = false;
        cuts[1] = Cut {
            start: 45.0,
            end: 55.0,
            enabled: true,
        };
        edits.cuts = Some(cuts);
        assert_eq!(edits.apply(60.0, &detected).cuts, Some(vec![(45.0, 55.0)]));
        // A kill outside every passage gets one, squeezed against its neighbour.
        edits.add_kill(56.0, 60.0, &detected, &params);
        assert_eq!(
            spans(&edits.passages(60.0, &detected, &params)),
            [(28.0, 31.0, false), (45.0, 55.0, true), (55.0, 57.0, true)]
        );
        // Removing the only kill of a passage removes it.
        edits.remove_kill(0, &detected);
        assert_eq!(edits.passages(60.0, &detected, &params).len(), 2);
    }

    #[test]
    fn volume_is_kept_within_bounds_and_one_means_nothing() {
        let mut edits = Edits::default();
        edits.set_volume(0.456);
        assert_eq!(edits.volume, Some(0.46));
        edits.set_volume(9.0);
        assert_eq!(edits.volume(), MAX_VOLUME);
        edits.set_volume(f64::NAN);
        assert!(edits.is_empty() && edits.volume() == 1.0);
        edits.set_volume(1.004);
        assert!(edits.is_empty());
        edits.set_volume(0.0);
        assert!(!edits.is_empty() && edits.volume() == 0.0);
    }

    #[test]
    fn saved_next_to_the_clip_and_a_damaged_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("l'été.mp4");
        assert_eq!(Edits::load(&clip).unwrap(), Edits::default());
        let edits = Edits {
            kills: Some(vec![1.5]),
            volume: Some(0.5),
            ..Edits::default()
        };
        edits.save(&clip).unwrap();
        assert!(dir.path().join("l'été.mp4.autocut.json").exists());
        assert_eq!(Edits::load(&clip).unwrap(), edits);
        Edits::default().save(&clip).unwrap();
        assert!(!Edits::sidecar(&clip).exists());
        for bad in [
            "{",
            r#"{"kills":[-1]}"#,
            r#"{"volume":3.5}"#,
            r#"{"volume":-1}"#,
            r#"{"other":1}"#,
            r#"{"cuts":[{"start":2,"end":1,"enabled":true}]}"#,
            r#"{"cuts":[{"start":0,"end":5,"enabled":true},{"start":4,"end":6,"enabled":true}]}"#,
        ] {
            fs::write(Edits::sidecar(&clip), bad).unwrap();
            assert!(
                matches!(Edits::load(&clip), Err(Error::DamagedEdits(_))),
                "{bad}"
            );
        }
    }
}
