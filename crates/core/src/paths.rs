//! Folders the application may write to, besides outputs and temporary files.

use std::path::PathBuf;

use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub struct AppDirs {
    pub config: PathBuf,
    pub cache: PathBuf,
}

impl AppDirs {
    /// # Errors
    /// Returns [`Error::NoHomeDirectory`] if the OS exposes no home directory.
    pub fn locate() -> Result<Self> {
        let dirs =
            directories::ProjectDirs::from("", "", "mvsd-autocut").ok_or(Error::NoHomeDirectory)?;
        Ok(Self {
            config: dirs.config_dir().to_path_buf(),
            cache: dirs.cache_dir().to_path_buf(),
        })
    }

    #[must_use]
    pub fn presets(&self) -> PathBuf {
        self.config.join("presets")
    }

    /// The number of the last montage made.
    #[must_use]
    pub fn montage_counter(&self) -> PathBuf {
        self.config.join("montages.txt")
    }
}
