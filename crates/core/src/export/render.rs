//! ffmpeg commands: one re-encoded piece per segment, then their assembly.
//!
//! Pieces carry uncompressed audio: separately encoded AAC pieces would each add
//! encoder padding and drift out of sync. The audio is encoded once, when the
//! pieces are joined and the video is copied.

use std::path::Path;
use std::process::Command;

use super::encoder;
use crate::error::{Error, Result};
use crate::ffmpeg::{self, Tools};
use crate::model::{ClipInfo, Segment};
use crate::params::{AspectFormat, Encoder, FrameRate, OutputParams, Resolution};

/// Length of the audio fade at each cut, in seconds.
const FADE: f64 = 0.02;
const SAMPLE_RATE: u32 = 48_000;

/// What every piece of an export shares, so that they can be joined by copy.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub vertical: bool,
    pub audio: bool,
}

impl Frame {
    /// `clips` are those that take part in the export.
    #[must_use]
    pub fn new(clips: &[&ClipInfo], output: &OutputParams) -> Self {
        let largest = clips
            .iter()
            .max_by_key(|c| u64::from(c.media.width) * u64::from(c.media.height))
            .map_or((1920, 1080), |c| (c.media.width, c.media.height));
        let vertical = output.format == AspectFormat::Vertical;
        let (width, height) = match output.resolution {
            Resolution::P720 => (1280, 720),
            Resolution::P1440 => (2560, 1440),
            Resolution::P1080 => (1920, 1080),
            Resolution::Source if vertical => (1920, 1080),
            // H.264 in 4:2:0 needs even sides.
            Resolution::Source => ((largest.0 & !1).max(2), (largest.1 & !1).max(2)),
        };
        let (width, height) = if vertical {
            (height, width)
        } else {
            (width, height)
        };
        let fps = match output.fps {
            FrameRate::F30 => 30.0,
            FrameRate::F60 => 60.0,
            FrameRate::Source => clips.iter().map(|c| c.media.fps).fold(0.0, f64::max),
        };
        Self {
            width,
            height,
            // A broken file may announce an absurd rate.
            fps: if fps >= 1.0 { fps.min(240.0) } else { 30.0 },
            vertical,
            audio: !output.mute && clips.iter().any(|c| c.media.has_audio),
        }
    }

    /// Whole number of frames of a segment: at least one.
    #[must_use]
    pub fn frames(&self, segment: &Segment) -> u64 {
        // Durations are positive and short; `as` saturates.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frames = (segment.duration() * self.fps).round() as u64;
        frames.max(1)
    }

    /// The video filter graph from input 0 to `[v]`.
    fn video_graph(&self, pixel_format: &str) -> String {
        let (w, h) = (self.width, self.height);
        let fit =
            format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2");
        // The last frame is repeated if the source ends a little early.
        let end = format!(
            "setsar=1,fps={},tpad=stop_mode=clone:stop_duration=1,format={pixel_format}[v]",
            self.fps
        );
        if self.vertical {
            // The background is blurred at quarter size: much cheaper, same look.
            let (sw, sh) = ((w / 4) & !3, (h / 4) & !3);
            format!(
                "[0:V:0]format=yuv420p,split[a][b];\
                 [a]scale={sw}:{sh}:force_original_aspect_ratio=increase:force_divisible_by=2,crop={sw}:{sh},\
                 boxblur=6:2,scale={w}:{h}[bg];\
                 [b]{fit}[fg];\
                 [bg][fg]overlay=(W-w)/2:(H-h)/2,{end}"
            )
        } else {
            format!("[0:V:0]{fit},pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black,{end}")
        }
    }
}

fn input(command: &mut Command, path: &Path) -> Result<()> {
    // Absolute: neither an option nor a protocol.
    let absolute = std::path::absolute(path).map_err(Error::io(path))?;
    command.args(ffmpeg::INPUT_GUARD).arg("-i").arg(absolute);
    Ok(())
}

/// The command encoding one segment into `piece`, reporting progress on stdout.
///
/// # Errors
/// Returns an error if a path cannot be made absolute.
pub fn piece_command(
    tools: &Tools,
    clip: &ClipInfo,
    segment: &Segment,
    frame: &Frame,
    codec: (Encoder, &OutputParams),
    hwaccel: bool,
    piece: &Path,
) -> Result<Command> {
    let (encoder, output) = codec;
    let frames = frame.frames(segment);
    // Frame counts of a segment are far below 2^52.
    #[allow(clippy::cast_precision_loss)]
    let length = frames as f64 / frame.fps;

    let mut command = ffmpeg::command(&tools.ffmpeg);
    command.args(["-v", "error", "-nostdin", "-nostats", "-progress", "pipe:1"]);
    if hwaccel {
        command.args(["-hwaccel", "auto"]);
    }
    command.args(["-ss", &segment.start.to_string()]);
    command.args(["-t", &(length + 1.0).to_string()]);
    input(&mut command, &clip.path)?;
    let silence = frame.audio && !clip.media.has_audio;
    if silence {
        command.args(["-f", "lavfi", "-i"]);
        command.arg(format!("anullsrc=r={SAMPLE_RATE}:cl=stereo"));
    }

    let mut graph = frame.video_graph(encoder::pixel_format(encoder));
    if frame.audio {
        let source = if silence { "1:a:0" } else { "0:a:0" };
        // Exactly as long as the video, with short fades against clicks.
        // Silence needs no gain.
        let gain = clip
            .volume_filter()
            .filter(|_| !silence)
            .map_or_else(String::new, |filter| format!("{filter},"));
        let audio_graph = format!(
            ";[{source}]aresample={SAMPLE_RATE},apad,atrim=end={length},asetpts=PTS-STARTPTS,\
             {gain}afade=t=in:d={FADE},afade=t=out:st={}:d={FADE}[a]",
            (length - FADE).max(0.0)
        );
        graph.push_str(&audio_graph);
    }
    command.arg("-filter_complex").arg(graph);
    command.args(["-map", "[v]", "-frames:v", &frames.to_string()]);
    if frame.audio {
        command.args(["-map", "[a]", "-c:a", "pcm_s16le", "-ac", "2"]);
    }
    command.args(encoder::arguments(encoder, output));
    command.args([
        "-sn",
        "-dn",
        "-video_track_timescale",
        "90000",
        "-f",
        "mov",
        "-y",
    ]);
    command.arg(piece);
    Ok(command)
}

/// The contents of a concat list. The piece names are ours and need no escaping:
/// no source file name ever appears in it.
#[must_use]
pub fn concat_list(pieces: &[String]) -> String {
    let lines = pieces.iter().flat_map(|p| ["file '", p, "'\n"]);
    lines.collect()
}

/// The command joining the pieces named in `list` into `target`.
#[must_use]
pub fn join_command(tools: &Tools, list: &Path, frame: &Frame, target: &Path) -> Command {
    let mut command = ffmpeg::command(&tools.ffmpeg);
    command.args(["-v", "error", "-nostdin", "-protocol_whitelist", "file"]);
    command.args(["-f", "concat", "-safe", "0", "-i"]).arg(list);
    command.args(["-map", "0:v:0", "-c:v", "copy"]);
    if frame.audio {
        command.args(["-map", "0:a:0", "-c:a", "aac", "-b:a", "192k"]);
    }
    command.args(["-movflags", "+faststart", "-f", "mp4", "-y"]);
    command.arg(target);
    command
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use crate::model::MediaInfo;
    use std::time::SystemTime;

    fn clip(width: u32, height: u32, fps: f64, has_audio: bool) -> ClipInfo {
        ClipInfo {
            path: "a.mp4".into(),
            media: MediaInfo {
                duration: 10.0,
                fps,
                width,
                height,
                rotation: 0,
                has_audio,
            },
            created: SystemTime::UNIX_EPOCH,
            volume: 1.0,
        }
    }

    #[test]
    fn source_frame_follows_the_largest_and_fastest_clips() {
        let a = clip(1280, 720, 60.0, false);
        let b = clip(2561, 1441, 30.0, true);
        let mut output = OutputParams::default();
        let frame = Frame::new(&[&a, &b], &output);
        assert_eq!((frame.width, frame.height, frame.fps), (2560, 1440, 60.0));
        assert!(frame.audio && !frame.vertical);
        output.format = AspectFormat::Vertical;
        output.mute = true;
        output.fps = FrameRate::F30;
        let frame = Frame::new(&[&a, &b], &output);
        assert_eq!((frame.width, frame.height, frame.fps), (1080, 1920, 30.0));
        assert!(!frame.audio);
    }

    #[test]
    fn a_segment_is_a_whole_number_of_frames() {
        let frame = Frame::new(&[&clip(640, 360, 30.0, true)], &OutputParams::default());
        let segment = |end| Segment {
            clip: 0,
            start: 1.0,
            end,
            kills: vec![],
        };
        assert_eq!(frame.frames(&segment(3.51)), 75);
        assert_eq!(frame.frames(&segment(1.001)), 1);
    }
}
