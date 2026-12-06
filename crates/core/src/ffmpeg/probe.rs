//! Video metadata through `ffprobe -of json`.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use super::stream::output_within;
use super::{INPUT_GUARD, Tools, command};
use crate::error::{Error, Result};
use crate::model::MediaInfo;

/// Reading the header of a clip takes well under this, even on a slow disk.
const LIMIT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
struct Report {
    #[serde(default)]
    streams: Vec<Stream>,
    format: Option<Format>,
}

#[derive(Deserialize)]
struct Format {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    disposition: HashMap<String, i64>,
    #[serde(default)]
    tags: HashMap<String, String>,
    #[serde(default)]
    side_data_list: Vec<SideData>,
}

#[derive(Deserialize)]
struct SideData {
    rotation: Option<f64>,
}

/// Reads duration, frame rate, size, rotation and audio presence.
///
/// # Errors
/// Returns an error if the file is missing, ffprobe fails or the file holds no
/// usable video.
pub fn probe(tools: &Tools, path: &Path) -> Result<MediaInfo> {
    // An absolute path cannot be mistaken for an option or a protocol.
    let absolute = std::path::absolute(path).map_err(Error::io(path))?;
    std::fs::metadata(&absolute).map_err(Error::io(path))?;
    let mut report = command(&tools.ffprobe);
    report
        .args(["-v", "error"])
        .args(INPUT_GUARD)
        .args(["-of", "json", "-show_format", "-show_streams"])
        .arg(&absolute);
    // A file that makes ffprobe hang must not hang the analysis of the folder.
    let output = output_within(report, path, LIMIT).map_err(|error| match error {
        Error::Ffmpeg { detail, .. } => Error::Probe {
            path: path.to_path_buf(),
            detail: detail
                .lines()
                .last()
                .unwrap_or("no error message")
                .to_owned(),
        },
        other => other,
    })?;
    // Lossy: a badly encoded metadata tag must not reject the whole clip.
    parse(&String::from_utf8_lossy(&output), path)
}

fn parse(json: &str, path: &Path) -> Result<MediaInfo> {
    let unusable = |reason: &str| Error::InvalidMedia {
        path: path.to_path_buf(),
        reason: reason.to_owned(),
    };
    let report: Report = serde_json::from_str(json).map_err(|e| Error::Probe {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;
    let is = |s: &Stream, kind: &str| s.codec_type.as_deref() == Some(kind);
    let video = report
        .streams
        .iter()
        .find(|s| is(s, "video") && s.disposition.get("attached_pic") != Some(&1))
        .ok_or_else(|| unusable("no video stream"))?;

    let positive = |text: Option<&str>| {
        text.and_then(|t| t.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    // The picture decides: a sound that outlasts it has nothing to cut on.
    let duration = positive(video.duration.as_deref())
        .or_else(|| {
            report
                .format
                .as_ref()
                .and_then(|f| positive(f.duration.as_deref()))
        })
        .ok_or_else(|| unusable("unknown duration"))?;
    // The average rate is the meaningful one for variable frame rate recordings.
    let fps = rate(video.avg_frame_rate.as_deref())
        .or_else(|| rate(video.r_frame_rate.as_deref()))
        .ok_or_else(|| unusable("unknown frame rate"))?;
    let (Some(width @ 1..), Some(height @ 1..)) = (video.width, video.height) else {
        return Err(unusable("unknown frame size"));
    };

    let degrees = video
        .side_data_list
        .iter()
        .find_map(|d| d.rotation)
        .or_else(|| video.tags.get("rotate").and_then(|r| r.parse().ok()))
        .unwrap_or(0.0);
    // Snapped to a quarter turn, so the value is 0..4; `as` maps NaN to 0.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rotation = (degrees / 90.0).round().rem_euclid(4.0) as u16 * 90;
    let (width, height) = if rotation.is_multiple_of(180) {
        (width, height)
    } else {
        (height, width)
    };

    Ok(MediaInfo {
        duration,
        fps,
        width,
        height,
        rotation,
        has_audio: report.streams.iter().any(|s| is(s, "audio")),
    })
}

/// Parses ffprobe's `num/den` rates; `0/0` means unknown.
fn rate(text: Option<&str>) -> Option<f64> {
    let (num, den) = text?.split_once('/')?;
    let value = num.parse::<f64>().ok()? / den.parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    fn run(json: &str) -> Result<MediaInfo> {
        parse(json, Path::new("x.mp4"))
    }

    #[test]
    fn reads_rotation_and_rates_and_skips_cover_art() {
        let info = run(r#"{"streams":[
            {"codec_type":"video","width":9,"height":9,"disposition":{"attached_pic":1}},
            {"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"0/0",
             "r_frame_rate":"30000/1001","side_data_list":[{"rotation":-90}]},
            {"codec_type":"audio"}],"format":{"duration":"12.5"}}"#)
        .unwrap();
        assert_eq!((info.width, info.height, info.rotation), (1080, 1920, 270));
        assert!((info.fps - 29.97).abs() < 0.001);
        assert!(info.has_audio);
        assert_eq!(info.duration, 12.5);
    }

    #[test]
    fn rejects_unusable_files() {
        for json in [
            "{}",
            "garbage",
            r#"{"streams":[{"codec_type":"audio"}],"format":{"duration":"1"}}"#,
            r#"{"streams":[{"codec_type":"video","width":2,"height":2,"avg_frame_rate":"30/1"}],"format":{"duration":"N/A"}}"#,
            r#"{"streams":[{"codec_type":"video","width":0,"height":2,"avg_frame_rate":"30/1"}],"format":{"duration":"1"}}"#,
        ] {
            assert!(run(json).is_err(), "{json} accepted");
        }
    }
}
