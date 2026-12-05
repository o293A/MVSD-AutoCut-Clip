//! H.264 encoders: which one works on this machine, and its arguments.

use std::path::Path;

use crate::error::{Error, Result};
use crate::ffmpeg::{self, Tools};
use crate::params::{Encoder, OutputParams, X264Preset};

/// Hardware encoders first, in the order they are tried.
const AUTO: [Encoder; 4] = [Encoder::Nvenc, Encoder::Qsv, Encoder::Amf, Encoder::X264];

fn codec(encoder: Encoder) -> &'static str {
    match encoder {
        Encoder::Nvenc => "h264_nvenc",
        Encoder::Qsv => "h264_qsv",
        Encoder::Amf => "h264_amf",
        Encoder::Auto | Encoder::X264 => "libx264",
    }
}

#[must_use]
pub fn pixel_format(encoder: Encoder) -> &'static str {
    if encoder == Encoder::Qsv {
        "nv12"
    } else {
        "yuv420p"
    }
}

/// Really encodes one frame: being listed by ffmpeg does not mean it works.
fn works(tools: &Tools, encoder: Encoder) -> Result<bool> {
    let status = ffmpeg::command(&tools.ffmpeg)
        .args(["-v", "quiet", "-f", "lavfi"])
        .args(["-i", "color=size=640x360:rate=30", "-frames:v", "1"])
        .args(["-pix_fmt", pixel_format(encoder), "-c:v", codec(encoder)])
        .args(["-f", "null", "-"])
        .status()
        .map_err(|source| Error::Spawn {
            program: tools.ffmpeg.clone(),
            source,
        })?;
    Ok(status.success())
}

/// Turns `Auto` into the first encoder that works, and checks a forced one.
///
/// # Errors
/// Returns [`Error::Encoder`] if none (or the requested one) works.
pub fn resolve(tools: &Tools, wanted: Encoder) -> Result<Encoder> {
    let candidates: &[Encoder] = if wanted == Encoder::Auto {
        &AUTO
    } else {
        std::slice::from_ref(&wanted)
    };
    for &candidate in candidates {
        if works(tools, candidate)? {
            return Ok(candidate);
        }
    }
    Err(Error::Encoder(format!(
        "{} cannot encode with {}",
        Path::new(&tools.ffmpeg).display(),
        candidates
            .iter()
            .map(|&e| codec(e))
            .collect::<Vec<_>>()
            .join(", ")
    )))
}

fn preset_name(preset: X264Preset) -> &'static str {
    match preset {
        X264Preset::Ultrafast => "ultrafast",
        X264Preset::Superfast => "superfast",
        X264Preset::Veryfast => "veryfast",
        X264Preset::Faster => "faster",
        X264Preset::Fast => "fast",
        X264Preset::Medium => "medium",
        X264Preset::Slow => "slow",
    }
}

/// Codec, quality and bitrate arguments for a resolved encoder.
#[must_use]
pub fn arguments(encoder: Encoder, output: &OutputParams) -> Vec<String> {
    let quality = output.quality.to_string();
    let mut args: Vec<&str> = vec!["-c:v", codec(encoder), "-pix_fmt", pixel_format(encoder)];
    match encoder {
        Encoder::Nvenc => {
            args.extend(["-preset", "p4", "-rc", "vbr", "-cq", &quality, "-b:v", "0"]);
        }
        Encoder::Qsv => args.extend(["-preset", "veryfast", "-global_quality", &quality]),
        Encoder::Amf if output.max_bitrate_kbps.is_some() => {
            args.extend([
                "-quality",
                "balanced",
                "-rc",
                "qvbr",
                "-qvbr_quality_level",
                &quality,
            ]);
        }
        Encoder::Amf => args.extend([
            "-quality", "balanced", "-rc", "cqp", "-qp_i", &quality, "-qp_p", &quality,
        ]),
        Encoder::Auto | Encoder::X264 => {
            args.extend(["-preset", preset_name(output.x264_preset), "-crf", &quality]);
        }
    }
    let mut args: Vec<String> = args.into_iter().map(str::to_owned).collect();
    if let Some(kbps) = output.max_bitrate_kbps {
        args.extend([
            "-maxrate".to_owned(),
            format!("{kbps}k"),
            "-bufsize".to_owned(),
            format!("{}k", u64::from(kbps) * 2),
        ]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_and_bitrate_reach_the_arguments() {
        let output = OutputParams {
            quality: 23,
            max_bitrate_kbps: Some(8000),
            ..OutputParams::default()
        };
        let x264 = arguments(Encoder::X264, &output).join(" ");
        assert!(x264.contains("-c:v libx264") && x264.contains("-preset veryfast -crf 23"));
        assert!(x264.ends_with("-maxrate 8000k -bufsize 16000k"));
        let nvenc = arguments(Encoder::Nvenc, &output).join(" ");
        assert!(nvenc.contains("h264_nvenc") && nvenc.contains("-cq 23"));
    }
}
