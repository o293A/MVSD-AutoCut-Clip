//! Named parameter sets, stored as one `.toml` file each.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::params::{CutParams, DetectParams, OutputParams, file_stem};

/// A preset file is a few hundred bytes; anything much larger is not one.
const MAX_BYTES: u64 = 64 * 1024;

pub const DEFAULT_PRESET: &str = "Comme l'exemple";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub detect: DetectParams,
    #[serde(default)]
    pub cut: CutParams,
    #[serde(default)]
    pub output: OutputParams,
}

impl Preset {
    fn builtin(name: &str, pre_roll: f64, post_roll: f64, max_gap: f64) -> Self {
        Self {
            name: name.to_owned(),
            detect: DetectParams::default(),
            cut: CutParams {
                pre_roll,
                post_roll,
                max_gap,
                ..CutParams::default()
            },
            output: OutputParams::default(),
        }
    }

    #[must_use]
    pub fn builtins() -> Vec<Self> {
        vec![
            Self::builtin(DEFAULT_PRESET, 2.0, 0.7, 5.0),
            Self::builtin("Nerveux", 1.2, 0.5, 3.0),
            Self::builtin("Large", 3.0, 1.2, 7.0),
        ]
    }

    /// # Errors
    /// Returns an error if the name or any parameter is invalid.
    pub fn validate(&self) -> Result<()> {
        file_stem("preset name", &self.name)?;
        self.detect.validate()?;
        self.cut.validate()?;
        self.output.validate()
    }

    /// Parses and validates; unknown keys are rejected.
    ///
    /// # Errors
    /// Returns an error for malformed TOML or invalid values.
    pub fn from_toml(text: &str) -> Result<Self> {
        let preset: Self = toml::from_str(text).map_err(|e| Error::InvalidPreset(e.to_string()))?;
        preset.validate()?;
        Ok(preset)
    }

    /// # Errors
    /// Returns an error if the preset is invalid.
    pub fn to_toml(&self) -> Result<String> {
        self.validate()?;
        toml::to_string_pretty(self).map_err(|e| Error::InvalidPreset(e.to_string()))
    }

    /// Reads a preset file chosen by the user (import).
    ///
    /// # Errors
    /// Returns an error if the file cannot be read, is too large or is invalid.
    pub fn read(path: &Path) -> Result<Self> {
        let file = fs::File::open(path).map_err(Error::io(path))?;
        let mut text = String::new();
        file.take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(Error::io(path))?;
        if text.len() as u64 > MAX_BYTES {
            return Err(Error::InvalidPreset("file is larger than 64 KiB".into()));
        }
        Self::from_toml(&text)
    }

    /// Writes the preset atomically (also used for export). Without `overwrite`,
    /// an existing file is kept.
    ///
    /// # Errors
    /// Returns an error if the preset is invalid or the file cannot be written.
    pub fn write(&self, path: &Path, overwrite: bool) -> Result<()> {
        let text = self.to_toml()?;
        let dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(Error::io(dir))?;
        tmp.write_all(text.as_bytes()).map_err(Error::io(path))?;
        let persisted = if overwrite {
            tmp.persist(path)
        } else {
            tmp.persist_noclobber(path)
        };
        match persisted {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(Error::PresetExists(self.name.clone()))
            }
            Err(e) => Err(Error::io(path)(e.error)),
        }
    }
}

/// The user presets of one folder, next to the built-in ones.
#[derive(Debug, Clone)]
pub struct PresetStore {
    dir: PathBuf,
}

impl PresetStore {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path_of(&self, name: &str) -> Result<PathBuf> {
        file_stem("preset name", name)?;
        Ok(self.dir.join(format!("{name}.toml")))
    }

    /// The path of a preset that may be modified.
    fn user_path(&self, name: &str) -> Result<PathBuf> {
        let lower = name.to_lowercase();
        if Preset::builtins()
            .iter()
            .any(|p| p.name.to_lowercase() == lower)
        {
            return Err(Error::BuiltinPreset(name.to_owned()));
        }
        self.path_of(name)
    }

    /// Built-ins first, then user presets by name. Broken files are logged and skipped.
    ///
    /// # Errors
    /// Returns an error if the preset folder exists but cannot be read.
    pub fn list(&self) -> Result<Vec<Preset>> {
        let mut user = Vec::new();
        match fs::read_dir(&self.dir) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry.map_err(Error::io(&self.dir))?.path();
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if path.extension().is_none_or(|e| e != "toml") || self.user_path(stem).is_err()
                    {
                        continue;
                    }
                    match Preset::read(&path) {
                        // The file name is authoritative, so that load and delete find it.
                        Ok(preset) => user.push(Preset {
                            name: stem.to_owned(),
                            ..preset
                        }),
                        Err(error) => tracing::warn!(?path, %error, "preset ignored"),
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&self.dir)(e)),
        }
        user.sort_by_key(|p| p.name.to_lowercase());
        let mut all = Preset::builtins();
        all.extend(user);
        Ok(all)
    }

    /// # Errors
    /// Returns an error if the preset does not exist or is invalid.
    pub fn load(&self, name: &str) -> Result<Preset> {
        if let Some(builtin) = Preset::builtins().into_iter().find(|p| p.name == name) {
            return Ok(builtin);
        }
        let preset = Preset::read(&self.path_of(name)?)?;
        Ok(Preset {
            name: name.to_owned(),
            ..preset
        })
    }

    /// Also used for import: `save(&Preset::read(path)?, false)`.
    ///
    /// # Errors
    /// Returns an error for a built-in name, an existing preset without `overwrite`,
    /// invalid values or a write failure.
    pub fn save(&self, preset: &Preset, overwrite: bool) -> Result<()> {
        let path = self.user_path(&preset.name)?;
        fs::create_dir_all(&self.dir).map_err(Error::io(&self.dir))?;
        preset.write(&path, overwrite)
    }

    /// # Errors
    /// Returns an error if `old` is missing, `new` is taken or either name is built in.
    pub fn rename(&self, old: &str, new: &str) -> Result<()> {
        let from = self.user_path(old)?;
        let to = self.user_path(new)?;
        let preset = Preset {
            name: new.to_owned(),
            ..Preset::read(&from)?
        };
        // On a case-insensitive file system a case-only rename targets the same file.
        if old.to_lowercase() == new.to_lowercase() {
            fs::rename(&from, &to).map_err(Error::io(&from))?;
            preset.write(&to, true)
        } else {
            preset.write(&to, false)?;
            fs::remove_file(&from).map_err(Error::io(&from))
        }
    }

    /// # Errors
    /// Returns an error for a built-in name or if the file cannot be removed.
    pub fn delete(&self, name: &str) -> Result<()> {
        let path = self.user_path(name)?;
        fs::remove_file(&path).map_err(Error::io(&path))
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    fn custom(name: &str) -> Preset {
        let mut p = Preset::builtins().remove(0);
        p.name = name.into();
        p.cut.pre_roll = 4.0;
        p.output.max_bitrate_kbps = Some(8000);
        p
    }

    #[test]
    fn builtins_are_valid_and_round_trip() {
        for p in Preset::builtins() {
            assert_eq!(Preset::from_toml(&p.to_toml().unwrap()).unwrap(), p);
        }
    }

    #[test]
    fn partial_file_gets_defaults() {
        let p = Preset::from_toml("name = 'a'\n[cut]\npre_roll = 1.0").unwrap();
        assert_eq!(p.cut.pre_roll, 1.0);
        assert_eq!(p.cut.post_roll, 0.7);
    }

    #[test]
    fn hostile_files_are_rejected() {
        for text in [
            "not toml [",
            "name = 'a'\nevil = 1",
            "name = 'a'\n[cut]\nevil = 1",
            "name = 'a'\n[cut]\npre_roll = -1.0",
            "name = 'a'\n[cut]\npre_roll = nan",
            "name = '../../x'",
            "name = 'a'\n[output]\nname_template = '..\\x'",
            "name = 'a'\n[detect]\nscan_fps = 100000",
        ] {
            assert!(Preset::from_toml(text).is_err(), "{text:?} accepted");
        }
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.toml");
        fs::write(&big, format!("name = 'a'\n#{}", "x".repeat(70_000))).unwrap();
        assert!(Preset::read(&big).is_err());
    }

    #[test]
    fn store_saves_renames_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("presets");
        let store = PresetStore::new(&folder);
        assert_eq!(store.list().unwrap().len(), 3);

        let p = custom("Mon réglage");
        store.save(&p, false).unwrap();
        assert!(matches!(store.save(&p, false), Err(Error::PresetExists(_))));
        store.save(&p, true).unwrap();
        assert_eq!(store.load("Mon réglage").unwrap(), p);

        store.rename("Mon réglage", "mon réglage").unwrap();
        store.rename("mon réglage", "Autre").unwrap();
        store.save(&custom("Pris"), false).unwrap();
        assert!(store.rename("Autre", "Pris").is_err());

        fs::write(folder.join("cassé.toml"), "???").unwrap();
        let names: Vec<_> = store.list().unwrap().into_iter().map(|p| p.name).collect();
        assert_eq!(names, [DEFAULT_PRESET, "Nerveux", "Large", "Autre", "Pris"]);

        store.delete("Autre").unwrap();
        assert!(store.load("Autre").is_err());
    }

    #[test]
    fn builtins_are_protected() {
        let dir = tempfile::tempdir().unwrap();
        let store = PresetStore::new(dir.path());
        assert!(matches!(
            store.save(&custom("nerveux"), true),
            Err(Error::BuiltinPreset(_))
        ));
        assert!(store.delete("Large").is_err());
        assert_eq!(store.load("Nerveux").unwrap().cut.max_gap, 3.0);
    }
}
