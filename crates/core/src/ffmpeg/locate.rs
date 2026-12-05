//! Finding the ffmpeg binaries.

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Tools {
    /// Looks in the configured location (folder or ffmpeg executable), then next to
    /// this program, then in `PATH`.
    ///
    /// # Errors
    /// Returns [`Error::FfmpegNotFound`] if no location holds both programs.
    pub fn locate(configured: Option<&Path>) -> Result<Self> {
        let exe = env::current_exe().ok();
        Self::locate_in(
            configured,
            exe.as_deref().and_then(Path::parent),
            env::var_os("PATH").as_deref(),
        )
    }

    fn locate_in(
        configured: Option<&Path>,
        exe_dir: Option<&Path>,
        path_var: Option<&OsStr>,
    ) -> Result<Self> {
        if let Some(path) = configured {
            let found = if path.is_file() {
                path.parent()
                    .and_then(|dir| Self::pair(path.to_path_buf(), dir))
            } else {
                Self::in_dir(path)
            };
            if let Some(tools) = found {
                return Ok(tools);
            }
            tracing::warn!(
                ?path,
                "configured ffmpeg location is unusable, searching elsewhere"
            );
        }
        // A relative PATH entry would let a file of the current folder be executed.
        let from_path = path_var
            .into_iter()
            .flat_map(env::split_paths)
            .filter(|dir| dir.is_absolute());
        exe_dir
            .map(Path::to_path_buf)
            .into_iter()
            .chain(from_path)
            .find_map(|dir| Self::in_dir(&dir))
            .ok_or(Error::FfmpegNotFound)
    }

    fn in_dir(dir: &Path) -> Option<Self> {
        Self::pair(dir.join(format!("ffmpeg{}", env::consts::EXE_SUFFIX)), dir)
    }

    fn pair(ffmpeg: PathBuf, dir: &Path) -> Option<Self> {
        let ffprobe = dir.join(format!("ffprobe{}", env::consts::EXE_SUFFIX));
        (ffmpeg.is_file() && ffprobe.is_file()).then_some(Self { ffmpeg, ffprobe })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_install(root: &Path, name: &str, programs: &[&str]) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        for program in programs {
            let file = format!("{program}{}", env::consts::EXE_SUFFIX);
            fs::write(dir.join(file), "").unwrap();
        }
        dir
    }

    #[test]
    fn search_order_is_configured_then_exe_dir_then_path() {
        let tmp = tempfile::tempdir().unwrap();
        let both = ["ffmpeg", "ffprobe"];
        let conf = fake_install(tmp.path(), "conf", &both);
        let exe = fake_install(tmp.path(), "exe", &both);
        let path = fake_install(tmp.path(), "path", &both);
        let half = fake_install(tmp.path(), "half", &["ffmpeg"]);
        let var = env::join_paths([&half, &path]).unwrap();
        let find = |configured: Option<&Path>, exe_dir: &Path| {
            let tools = Tools::locate_in(configured, Some(exe_dir), Some(&var)).unwrap();
            tools.ffprobe.parent().unwrap().to_path_buf()
        };

        assert_eq!(find(Some(&conf), &exe), conf);
        let conf_exe = conf.join(format!("ffmpeg{}", env::consts::EXE_SUFFIX));
        assert_eq!(find(Some(&conf_exe), &exe), conf);
        assert_eq!(find(Some(&half), &exe), exe);
        assert_eq!(find(None, &half), path);
    }

    #[test]
    fn missing_or_relative_locations_give_an_error() {
        let var = env::join_paths([Path::new("."), Path::new("")]).unwrap();
        assert!(matches!(
            Tools::locate_in(None, None, Some(&var)),
            Err(Error::FfmpegNotFound)
        ));
    }
}
