//! Small RGB frames of a clip, for the player.

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::ffmpeg::{self, Tools};
use crate::model::{ClipInfo, MediaInfo};

/// The most a preview may cost.
#[derive(Debug, Clone, Copy)]
pub struct Quality {
    width: u32,
    height: u32,
    fps: f64,
}

/// For the player in the window: smoother is not worth the copies.
pub const SMALL: Quality = Quality {
    width: 960,
    height: 540,
    fps: 30.0,
};

/// For the whole screen.
pub const FULL: Quality = Quality {
    width: 1920,
    height: 1080,
    fps: 60.0,
};

/// Even sides that fit the preview, keeping the shape of the video.
#[must_use]
pub fn size(media: &MediaInfo, quality: Quality) -> (u32, u32) {
    let scale = (f64::from(quality.width) / f64::from(media.width))
        .min(f64::from(quality.height) / f64::from(media.height))
        .min(1.0);
    // Positive and at most the maximum.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let side = |v: u32| ((f64::from(v) * scale).round() as u32 & !1).max(2);
    (side(media.width), side(media.height))
}

/// Rate of the preview.
#[must_use]
pub fn fps(media: &MediaInfo, quality: Quality) -> f64 {
    media.fps.clamp(1.0, quality.fps)
}

/// Hands the frames of `clip` from `from` seconds on, `size` pixels of 3 bytes
/// each, to `on_frame` until `until`; without an end, only the first one.
/// Frame `n` is shown at `from + n / fps`.
///
/// # Errors
/// Returns an error if the video cannot be decoded there or the work is cancelled.
pub fn frames(
    tools: &Tools,
    clip: &ClipInfo,
    quality: Quality,
    from: f64,
    until: Option<f64>,
    cancel: &CancelToken,
    on_frame: impl FnMut(&[u8]),
) -> Result<()> {
    let (width, height) = size(&clip.media, quality);
    let rate = fps(&clip.media, quality);
    let from = from.max(0.0);
    let absolute = std::path::absolute(&clip.path).map_err(Error::io(&clip.path))?;
    let mut command = ffmpeg::command(&tools.ffmpeg);
    command.args(["-v", "error", "-nostdin", "-ss", &from.to_string()]);
    if let Some(until) = until {
        command.args(["-t", &(until - from).max(1.0 / rate).to_string()]);
    }
    command.args(ffmpeg::INPUT_GUARD).arg("-i").arg(absolute);
    command.args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf"]);
    let resize = format!("scale={width}:{height},format=rgb24");
    if until.is_none() {
        command.arg(resize).args(["-frames:v", "1"]);
    } else {
        command.arg(format!("fps={rate}:round=up:start_time=0,{resize}"));
    }
    command.args(["-f", "rawvideo", "pipe:1"]);
    let length = width as usize * height as usize * 3;
    ffmpeg::stream_frames(command, &clip.path, length, cancel, on_frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_the_shape_and_never_enlarges() {
        let media = |width, height, fps| MediaInfo {
            duration: 1.0,
            fps,
            width,
            height,
            rotation: 0,
            has_audio: false,
        };
        assert_eq!(size(&media(1920, 1080, 60.0), SMALL), (960, 540));
        assert_eq!(size(&media(1080, 1920, 60.0), SMALL), (304, 540));
        assert_eq!(size(&media(320, 241, 60.0), SMALL), (320, 240));
        assert_eq!(size(&media(2560, 1440, 60.0), FULL), (1920, 1080));
        assert!((fps(&media(2, 2, 60.0), SMALL) - 30.0).abs() < 1e-9);
        assert!((fps(&media(2, 2, 144.0), FULL) - 60.0).abs() < 1e-9);
    }
}
