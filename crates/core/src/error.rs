//! Typed errors of the core library.

use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "ffmpeg and ffprobe were not found (settings, application folder, PATH). \
         Download: https://ffmpeg.org/download.html"
    )]
    FfmpegNotFound,
    #[error("could not run {program}: {source}")]
    Spawn {
        program: PathBuf,
        source: std::io::Error,
    },
    #[error("ffmpeg failed on {path}: {detail}")]
    Ffmpeg { path: PathBuf, detail: String },
    #[error("encoder unavailable: {0}")]
    Encoder(String),
    #[error("{0} already exists")]
    OutputExists(PathBuf),
    #[error("{0} is one of the source clips and will not be overwritten")]
    OutputIsSource(PathBuf),
    #[error("nothing to export: no segment")]
    NothingToExport,
    #[error("could not write image {path}: {detail}")]
    Image { path: PathBuf, detail: String },
    #[error("{0} holds no montage number; put the last number used in it")]
    DamagedCounter(PathBuf),
    #[error("{0} holds unusable corrections; fix or delete it")]
    DamagedEdits(PathBuf),
    #[error("another montage is being made")]
    MontageRunning,
    #[error("cancelled")]
    Cancelled,
    #[error("unusable kill icon: {0}")]
    Template(String),
    #[error("ffprobe failed on {path}: {detail}")]
    Probe { path: PathBuf, detail: String },
    #[error("unusable video {path}: {reason}")]
    InvalidMedia { path: PathBuf, reason: String },
    #[error("invalid parameter `{field}`: {reason}")]
    InvalidParam { field: &'static str, reason: String },
    #[error("invalid preset: {0}")]
    InvalidPreset(String),
    #[error("a preset named \"{0}\" already exists")]
    PresetExists(String),
    #[error("\"{0}\" is a built-in preset and cannot be changed")]
    BuiltinPreset(String),
    #[error("no home directory: cannot locate the configuration folder")]
    NoHomeDirectory,
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }
}
