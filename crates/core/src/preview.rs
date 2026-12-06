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

/// Rate of the sound handed to the player, in two channels.
pub const AUDIO_RATE: u32 = 48_000;
/// Samples per channel in one chunk of sound: 50 ms.
const CHUNK_FRAMES: usize = 2400;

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

/// Hands the sound of `clip` from `from` to `until` seconds, as interleaved
/// stereo samples at `AUDIO_RATE`, to `on_chunk`. The volume of the clip is
/// applied, and `speed` changes the pace without the pitch.
///
/// # Errors
/// Returns an error if the sound cannot be decoded there or the work is cancelled.
pub fn audio(
    tools: &Tools,
    clip: &ClipInfo,
    (from, until): (f64, f64),
    speed: f64,
    cancel: &CancelToken,
    mut on_chunk: impl FnMut(&[f32]),
) -> Result<()> {
    let absolute = std::path::absolute(&clip.path).map_err(Error::io(&clip.path))?;
    let mut command = ffmpeg::command(&tools.ffmpeg);
    command.args(["-v", "error", "-nostdin", "-ss", &from.max(0.0).to_string()]);
    command.args(["-t", &(until - from).max(0.1).to_string()]);
    command.args(ffmpeg::INPUT_GUARD).arg("-i").arg(absolute);
    command.args(["-map", "0:a:0", "-vn", "-sn", "-dn"]);
    let mut filters: Vec<String> = clip.volume_filter().into_iter().collect();
    // `atempo` does not go under one half in one step.
    let mut left = speed.clamp(0.25, 4.0);
    while left < 0.5 {
        filters.push("atempo=0.5".to_owned());
        left /= 0.5;
    }
    if (left - 1.0).abs() > 1e-9 {
        filters.push(format!("atempo={left}"));
    }
    if !filters.is_empty() {
        command.arg("-af").arg(filters.join(","));
    }
    command.args(["-ac", "2", "-ar", &AUDIO_RATE.to_string()]);
    command.args(["-f", "f32le", "pipe:1"]);
    let mut samples = Vec::with_capacity(CHUNK_FRAMES * 2);
    ffmpeg::stream_frames(command, &clip.path, CHUNK_FRAMES * 2 * 4, cancel, |bytes| {
        samples.clear();
        samples.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b)),
        );
        on_chunk(&samples);
    })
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
