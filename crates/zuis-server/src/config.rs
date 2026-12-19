//! `config.toml`: extra profiles, read once at start-up.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use zuis_core::terminal::{KindTable, builtin_profiles, resolve_profile};
use zuis_core::{ProfileName, ProfileSet, ProfileSource, ProfileSpec};

#[derive(Debug, thiserror::Error)]
#[error("{path}: {reason}")]
pub struct ConfigError {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    profiles: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    kind: String,
    command: String,
    description: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
}

/// The built-in profiles plus those in the file. A missing file is fine; a bad
/// file or profile is an error.
pub fn load_profiles(
    path: &Path,
    kinds: &KindTable,
    user_home: &Path,
) -> Result<ProfileSet, ConfigError> {
    let fail = |reason: String| ConfigError {
        path: path.to_owned(),
        reason,
    };
    let config: Config = match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| fail(e.to_string()))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Config::default(),
        Err(e) => return Err(fail(e.to_string())),
    };
    let mut set = builtin_profiles(kinds).map_err(|e| fail(e.to_string()))?;
    for (name, entry) in config.profiles {
        let name = ProfileName::new(name).map_err(|e| fail(e.message))?;
        let spec = ProfileSpec {
            kind: entry.kind,
            command: entry.command,
            description: entry.description,
            model: entry.model,
            permission_mode: entry.permission_mode,
        };
        let mut profile =
            resolve_profile(&name, spec, kinds, user_home).map_err(|e| fail(e.to_string()))?;
        profile.source = ProfileSource::Config;
        set.insert(profile);
    }
    Ok(set)
}
