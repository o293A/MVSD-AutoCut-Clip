//! Core of MVSD `AutoCut`: parameters, kill detection, planning and export.
//! No GUI code.

#![forbid(unsafe_code)]

pub mod cache;
pub mod cancel;
pub mod contact;
pub mod detect;
pub mod edits;
pub mod error;
pub mod export;
pub mod ffmpeg;
pub mod library;
pub mod model;
pub mod montage;
mod parallel;
pub mod params;
pub mod paths;
pub mod plan;
pub mod preset;
pub mod preview;

pub use error::{Error, Result};
