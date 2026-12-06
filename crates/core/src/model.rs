//! Data shared by detection, planning, export and the interfaces. Times are in seconds.

use std::path::PathBuf;
use std::time::SystemTime;

/// What `ffprobe` tells us about a video file.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub duration: f64,
    pub fps: f64,
    /// Displayed width, rotation already applied.
    pub width: u32,
    /// Displayed height, rotation already applied.
    pub height: u32,
    /// Rotation stored in the file: 0, 90, 180 or 270.
    pub rotation: u16,
    pub has_audio: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClipInfo {
    pub path: PathBuf,
    pub media: MediaInfo,
    /// File creation date, or modification date where the system has none.
    pub created: SystemTime,
    /// Gain of the sound of the clip: 1.0 as recorded, 0.0 silent.
    pub volume: f64,
}

impl ClipInfo {
    /// The ffmpeg filter that gives the sound its volume, if it needs one.
    #[must_use]
    pub fn volume_filter(&self) -> Option<String> {
        crate::ffmpeg::volume_filter(self.volume)
    }
}

/// Best template matching score of each sample; sample `i` is at `i / scan_fps`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreCurve {
    pub scan_fps: u32,
    pub scores: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kill {
    pub time: f64,
    pub score: f32,
    pub manual: bool,
}

/// A kept range of one source clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Index of the source clip in the ordered clip list.
    pub clip: usize,
    pub start: f64,
    pub end: f64,
    pub kills: Vec<f64>,
}

impl Segment {
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.end - self.start
    }
}

/// One output video.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoPlan {
    pub segments: Vec<Segment>,
}

impl VideoPlan {
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(Segment::duration).sum()
    }

    #[must_use]
    pub fn kill_count(&self) -> usize {
        self.segments.iter().map(|s| s.kills.len()).sum()
    }
}

/// Result of planning: the videos to produce and the clips left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timeline {
    pub videos: Vec<VideoPlan>,
    pub clips_without_kills: Vec<usize>,
}
