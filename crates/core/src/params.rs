//! User parameters, their defaults and their bounds.
//!
//! Every value coming from outside (preset files, command line, interface) must
//! pass `validate` before use.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Side of the built-in skull template, as a fraction of the frame height (77 px at 1080p).
pub const TEMPLATE_SIDE_RATIO: f64 = 77.0 / 1080.0;

/// Search area, in fractions of the frame height, horizontally centred on `W/2`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Roi {
    pub half_width: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Default for Roi {
    fn default() -> Self {
        Self {
            half_width: 0.111,
            top: 0.037,
            bottom: 0.204,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DetectParams {
    pub high_threshold: f64,
    pub low_threshold: f64,
    pub scan_fps: u32,
    pub template_scales: Vec<f64>,
    pub min_kill_gap: f64,
    pub roi: Roi,
}

impl Default for DetectParams {
    fn default() -> Self {
        Self {
            high_threshold: 0.70,
            low_threshold: 0.68,
            scan_fps: 10,
            template_scales: vec![0.85, 1.0, 1.15],
            min_kill_gap: 0.35,
            roi: Roi::default(),
        }
    }
}

impl DetectParams {
    /// # Errors
    /// Returns [`Error::InvalidParam`] for the first value out of bounds.
    pub fn validate(&self) -> Result<()> {
        range("high_threshold", self.high_threshold, 0.05, 0.99)?;
        range("low_threshold", self.low_threshold, 0.0, 0.98)?;
        if self.low_threshold >= self.high_threshold {
            return Err(invalid("low_threshold", "must be below high_threshold"));
        }
        range("scan_fps", self.scan_fps.into(), 5.0, 30.0)?;
        if !(1..=9).contains(&self.template_scales.len()) {
            return Err(invalid("template_scales", "needs 1 to 9 values"));
        }
        for &scale in &self.template_scales {
            range("template_scales", scale, 0.5, 2.0)?;
        }
        range("min_kill_gap", self.min_kill_gap, 0.0, 5.0)?;
        range("roi.half_width", self.roi.half_width, 0.02, 0.5)?;
        range("roi.top", self.roi.top, 0.0, 1.0)?;
        range("roi.bottom", self.roi.bottom, 0.0, 1.0)?;
        let largest_scale = self.template_scales.iter().copied().fold(0.0, f64::max);
        let template = TEMPLATE_SIDE_RATIO * largest_scale;
        if self.roi.bottom - self.roi.top < template || 2.0 * self.roi.half_width < template {
            return Err(invalid("roi", "smaller than the largest scaled template"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipOrder {
    #[default]
    Date,
    Name,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CutParams {
    pub pre_roll: f64,
    pub post_roll: f64,
    pub max_gap: f64,
    pub merge_gap: f64,
    pub min_kills_per_segment: u32,
    pub order: ClipOrder,
}

impl Default for CutParams {
    fn default() -> Self {
        Self {
            pre_roll: 2.0,
            post_roll: 0.7,
            max_gap: 5.0,
            merge_gap: 0.3,
            min_kills_per_segment: 1,
            order: ClipOrder::Date,
        }
    }
}

impl CutParams {
    /// # Errors
    /// Returns [`Error::InvalidParam`] for the first value out of bounds.
    pub fn validate(&self) -> Result<()> {
        range("pre_roll", self.pre_roll, 0.0, 30.0)?;
        range("post_roll", self.post_roll, 0.0, 30.0)?;
        range("max_gap", self.max_gap, 0.0, 120.0)?;
        range("merge_gap", self.merge_gap, 0.0, 30.0)?;
        range(
            "min_kills_per_segment",
            self.min_kills_per_segment.into(),
            1.0,
            100.0,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputMode {
    #[default]
    Split,
    Best,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Resolution {
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "1440p")]
    P1440,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FrameRate {
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "30")]
    F30,
    #[serde(rename = "60")]
    F60,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AspectFormat {
    #[default]
    #[serde(rename = "16:9")]
    Landscape,
    #[serde(rename = "9:16")]
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoder {
    #[default]
    Auto,
    Nvenc,
    Qsv,
    Amf,
    X264,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum X264Preset {
    Ultrafast,
    Superfast,
    #[default]
    Veryfast,
    Faster,
    Fast,
    Medium,
    Slow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputParams {
    pub mode: OutputMode,
    pub target_duration: f64,
    pub tolerance: f64,
    pub resolution: Resolution,
    pub fps: FrameRate,
    pub format: AspectFormat,
    pub encoder: Encoder,
    /// CRF (x264) or CQ (hardware encoders): lower is better.
    pub quality: u8,
    pub x264_preset: X264Preset,
    pub max_bitrate_kbps: Option<u32>,
    pub mute: bool,
    /// File name without extension; accepts `{date}`, `{index}`, `{kills}`, `{duration}`.
    pub name_template: String,
}

impl Default for OutputParams {
    fn default() -> Self {
        Self {
            mode: OutputMode::Split,
            target_duration: 60.0,
            tolerance: 10.0,
            resolution: Resolution::Source,
            fps: FrameRate::Source,
            format: AspectFormat::Landscape,
            encoder: Encoder::Auto,
            quality: 20,
            x264_preset: X264Preset::Veryfast,
            max_bitrate_kbps: None,
            mute: false,
            name_template: "montage_{index}".to_owned(),
        }
    }
}

impl OutputParams {
    /// # Errors
    /// Returns [`Error::InvalidParam`] for the first value out of bounds.
    pub fn validate(&self) -> Result<()> {
        range("target_duration", self.target_duration, 5.0, 3600.0)?;
        range("tolerance", self.tolerance, 0.0, 600.0)?;
        if self.tolerance >= self.target_duration {
            return Err(invalid("tolerance", "must be below target_duration"));
        }
        range("quality", self.quality.into(), 0.0, 51.0)?;
        if let Some(kbps) = self.max_bitrate_kbps {
            range("max_bitrate_kbps", kbps.into(), 500.0, 200_000.0)?;
        }
        let mut literal = self.name_template.clone();
        for placeholder in ["{date}", "{index}", "{kills}", "{duration}"] {
            literal = literal.replace(placeholder, "x");
        }
        if literal.contains(['{', '}']) {
            return Err(invalid(
                "name_template",
                "unknown placeholder or stray brace",
            ));
        }
        file_stem("name_template", &literal)
    }
}

/// Machine-specific settings, deliberately not part of presets. `0` means automatic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerfParams {
    pub analysis_threads: u32,
    pub export_jobs: u32,
    pub hwaccel: bool,
}

impl Default for PerfParams {
    fn default() -> Self {
        Self {
            analysis_threads: 0,
            export_jobs: 0,
            hwaccel: true,
        }
    }
}

impl PerfParams {
    /// # Errors
    /// Returns [`Error::InvalidParam`] for the first value out of bounds.
    pub fn validate(&self) -> Result<()> {
        range("analysis_threads", self.analysis_threads.into(), 0.0, 256.0)?;
        range("export_jobs", self.export_jobs.into(), 0.0, 32.0)
    }
}

/// Rejects anything that is not a plain, portable file name.
pub(crate) fn file_stem(field: &'static str, name: &str) -> Result<()> {
    if name.is_empty() || name.chars().count() > 120 {
        return Err(invalid(field, "needs 1 to 120 characters"));
    }
    if name
        .chars()
        .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        return Err(invalid(
            field,
            r#"must not contain control characters or <>:"/\|?*"#,
        ));
    }
    if name.starts_with('.') || name.ends_with(['.', ' ']) {
        return Err(invalid(
            field,
            "must not start with a dot or end with a dot or space",
        ));
    }
    let base = name.split('.').next().unwrap_or(name);
    let base = base.trim_end().to_ascii_uppercase();
    let numbered_device = (base.starts_with("COM") || base.starts_with("LPT"))
        && base.len() == 4
        && base.ends_with(|c: char| c.is_ascii_digit());
    if numbered_device || ["CON", "PRN", "AUX", "NUL"].contains(&base.as_str()) {
        return Err(invalid(field, "is a name reserved by Windows"));
    }
    Ok(())
}

fn invalid(field: &'static str, reason: impl Into<String>) -> Error {
    Error::InvalidParam {
        field,
        reason: reason.into(),
    }
}

/// `NaN` is in no range, so it is rejected too.
fn range(field: &'static str, value: f64, min: f64, max: f64) -> Result<()> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(invalid(field, format!("{value} is outside {min}..={max}")))
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_specification_and_are_valid() {
        let d = DetectParams::default();
        let c = CutParams::default();
        let o = OutputParams::default();
        d.validate().unwrap();
        c.validate().unwrap();
        o.validate().unwrap();
        PerfParams::default().validate().unwrap();
        assert_eq!(
            (d.high_threshold, d.low_threshold, d.scan_fps),
            (0.70, 0.68, 10)
        );
        assert_eq!((c.pre_roll, c.post_roll, c.max_gap), (2.0, 0.7, 5.0));
        assert_eq!((o.target_duration, o.tolerance), (60.0, 10.0));
    }

    #[test]
    fn rejects_bad_detection_values() {
        let bad: [fn(&mut DetectParams); 8] = [
            |p| p.low_threshold = p.high_threshold,
            |p| p.high_threshold = f64::NAN,
            |p| p.scan_fps = 4,
            |p| p.scan_fps = 31,
            |p| p.template_scales.clear(),
            |p| p.template_scales = vec![f64::INFINITY],
            |p| p.roi.bottom = p.roi.top,
            |p| p.roi.half_width = 0.03,
        ];
        for (i, spoil) in bad.iter().enumerate() {
            let mut p = DetectParams::default();
            spoil(&mut p);
            assert!(p.validate().is_err(), "case {i}");
        }
    }

    #[test]
    fn rejects_bad_cut_and_output_values() {
        let cut = CutParams {
            pre_roll: -0.1,
            ..CutParams::default()
        };
        assert!(cut.validate().is_err());
        let out = OutputParams {
            tolerance: 60.0,
            ..OutputParams::default()
        };
        assert!(out.validate().is_err());
    }

    #[test]
    fn name_template_must_be_a_plain_file_name() {
        let check = |name: &str| {
            OutputParams {
                name_template: name.into(),
                ..OutputParams::default()
            }
            .validate()
        };
        for name in [
            "", "../x", "a\\b", "{nope}", "x{", "nul", "COM1", "a.", ".a", "a:b",
        ] {
            assert!(check(name).is_err(), "{name:?} accepted");
        }
        for name in [
            "{date}_{index}_{kills}k_{duration}s",
            "l'été #1 🎮",
            "console",
        ] {
            assert!(check(name).is_ok(), "{name:?} rejected");
        }
    }
}
