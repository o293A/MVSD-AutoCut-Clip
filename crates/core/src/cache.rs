//! Analyses kept on disk as compressed JSON, one file per clip and settings.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};

use crate::detect::{ALGORITHM_VERSION, Analysis, template};
use crate::error::{Error, Result};
use crate::model::{ClipInfo, ScoreCurve};
use crate::params::DetectParams;

/// Upper bound of a decompressed entry: about ten hours of video at 30 samples/s.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const SUFFIX: &str = ".json.gz";

#[derive(Serialize, Deserialize)]
struct Entry {
    scan_fps: u32,
    scores: Vec<f32>,
    refined: BTreeMap<usize, f64>,
}

#[derive(Debug, Clone)]
pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Identifies a clip (path, size, modification time) and everything that
    /// shapes its scores. Thresholds are left out on purpose.
    ///
    /// # Errors
    /// Returns an error if the clip cannot be examined.
    pub fn key(clip: &ClipInfo, params: &DetectParams) -> Result<String> {
        let path = std::path::absolute(&clip.path).map_err(Error::io(&clip.path))?;
        let meta = fs::metadata(&path).map_err(Error::io(&path))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let roi = params.roi;
        let settings = format!(
            "{ALGORITHM_VERSION} {} {modified} {} {:?} {} {} {}",
            meta.len(),
            params.scan_fps,
            params.template_scales,
            roi.half_width,
            roi.top,
            roi.bottom,
        );
        let mut hash = blake3::Hasher::new();
        hash.update(path.as_os_str().as_encoded_bytes());
        hash.update(&[0]);
        hash.update(settings.as_bytes());
        hash.update(template::BUILTIN_PNG);
        Ok(hash.finalize().to_hex().to_string())
    }

    fn path_of(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}{SUFFIX}"))
    }

    /// The stored analysis; a missing or damaged entry is simply absent.
    #[must_use]
    pub fn load(&self, key: &str) -> Option<Analysis> {
        let file = fs::File::open(self.path_of(key)).ok()?;
        let mut json = Vec::new();
        GzDecoder::new(file)
            .take(MAX_BYTES)
            .read_to_end(&mut json)
            .ok()?;
        let entry: Entry = serde_json::from_slice(&json).ok()?;
        Some(Analysis {
            curve: ScoreCurve {
                scan_fps: entry.scan_fps,
                scores: entry.scores,
            },
            refined: entry.refined,
        })
    }

    /// Writes an entry atomically.
    ///
    /// # Errors
    /// Returns an error if the cache folder cannot be written.
    pub fn store(&self, key: &str, analysis: &Analysis) -> Result<()> {
        let path = self.path_of(key);
        fs::create_dir_all(&self.dir).map_err(Error::io(&self.dir))?;
        let entry = Entry {
            scan_fps: analysis.curve.scan_fps,
            scores: analysis.curve.scores.clone(),
            refined: analysis.refined.clone(),
        };
        let json =
            serde_json::to_vec(&entry).map_err(|e| Error::io(&path)(std::io::Error::other(e)))?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).map_err(Error::io(&self.dir))?;
        let mut encoder = GzEncoder::new(&mut tmp, Compression::fast());
        encoder.write_all(&json).map_err(Error::io(&path))?;
        encoder.finish().map_err(Error::io(&path))?;
        tmp.persist(&path).map_err(|e| Error::io(&path)(e.error))?;
        Ok(())
    }

    /// Removes the entries written more than `age` ago: clips are filed away
    /// after their montage, and their analysis is never asked for again. Entries
    /// that cannot be examined or removed are left; this is only housekeeping.
    pub fn prune(&self, age: Duration) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d > age));
            if old && is_entry(&path) {
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Removes the entries, and nothing else that the folder may hold.
    ///
    /// # Errors
    /// Returns an error if an entry cannot be removed.
    pub fn clear(&self) -> Result<()> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(Error::io(&self.dir)(e)),
        };
        for entry in entries {
            let path = entry.map_err(Error::io(&self.dir))?.path();
            if is_entry(&path) {
                fs::remove_file(&path).map_err(Error::io(&path))?;
            }
        }
        Ok(())
    }
}

fn is_entry(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(SUFFIX))
        .is_some_and(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaInfo;
    use std::time::SystemTime;

    fn clip(path: PathBuf) -> ClipInfo {
        ClipInfo {
            path,
            media: MediaInfo {
                duration: 1.0,
                fps: 30.0,
                width: 1920,
                height: 1080,
                rotation: 0,
                has_audio: false,
            },
            created: SystemTime::UNIX_EPOCH,
            volume: 1.0,
        }
    }

    #[test]
    fn key_ignores_thresholds_but_not_the_file_or_sampling() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        fs::write(&path, "1").unwrap();
        let clip = clip(path.clone());
        let base = DetectParams::default();
        let key = Cache::key(&clip, &base).unwrap();
        let thresholds = DetectParams {
            high_threshold: 0.8,
            low_threshold: 0.4,
            min_kill_gap: 1.0,
            ..base.clone()
        };
        assert_eq!(Cache::key(&clip, &thresholds).unwrap(), key);
        let sampling = DetectParams {
            scan_fps: 15,
            ..base.clone()
        };
        assert_ne!(Cache::key(&clip, &sampling).unwrap(), key);
        fs::write(&path, "22").unwrap();
        assert_ne!(Cache::key(&clip, &base).unwrap(), key);
    }

    #[test]
    fn round_trip_damage_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().join("cache"));
        cache.clear().unwrap();
        let analysis = Analysis {
            curve: ScoreCurve {
                scan_fps: 10,
                scores: vec![0.25, 0.9],
            },
            refined: BTreeMap::from([(1, 0.1)]),
        };
        let key = "a".repeat(64);
        assert_eq!(cache.load(&key), None);
        cache.store(&key, &analysis).unwrap();
        assert_eq!(cache.load(&key), Some(analysis.clone()));
        fs::write(cache.path_of(&key), "damaged").unwrap();
        assert_eq!(cache.load(&key), None);
        let other = cache.dir.join("keep.txt");
        fs::write(&other, "x").unwrap();
        // Recent entries stay, old ones go, other files are never touched.
        cache.store(&key, &analysis).unwrap();
        cache.prune(Duration::from_secs(3600));
        assert!(cache.path_of(&key).exists());
        cache.prune(Duration::ZERO);
        assert!(!cache.path_of(&key).exists() && other.exists());
        cache.store(&key, &analysis).unwrap();
        cache.clear().unwrap();
        assert!(other.exists() && !cache.path_of(&key).exists());
    }
}
