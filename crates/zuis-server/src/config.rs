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
    #[serde(default)]
    auth: AuthSection,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct AuthSection {
    /// Kept as a value, so that a bad one can be reported by its name.
    tries_per_minute: Option<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    kind: String,
    command: String,
    description: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
    while_working: Option<String>,
}

fn read(path: &Path) -> Result<Config, ConfigError> {
    let fail = |reason: String| ConfigError {
        path: path.to_owned(),
        reason,
    };
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| fail(e.to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(fail(e.to_string())),
    }
}

/// `[auth] tries_per_minute` (@ref SERVER-8, @ref SERVER-9): at most this many tries a minute in
/// all. Left out: no limit. Not a whole number of 1 or more is an error.
pub fn load_tries_per_minute(path: &Path) -> Result<Option<usize>, ConfigError> {
    let Some(value) = read(path)?.auth.tries_per_minute else {
        return Ok(None);
    };
    match value.as_integer().and_then(|n| usize::try_from(n).ok()) {
        Some(n) if n >= 1 => Ok(Some(n)),
        _ => Err(ConfigError {
            path: path.to_owned(),
            reason: format!(
                "auth.tries_per_minute must be a whole number of 1 or more, not {value}"
            ),
        }),
    }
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
    let config = read(path)?;
    let mut set = builtin_profiles(kinds).map_err(|e| fail(e.to_string()))?;
    for (name, entry) in config.profiles {
        let name = ProfileName::new(name).map_err(|e| fail(e.message))?;
        let spec = ProfileSpec {
            kind: entry.kind,
            command: entry.command,
            description: entry.description,
            model: entry.model,
            permission_mode: entry.permission_mode,
            while_working: entry.while_working,
        };
        let mut profile =
            resolve_profile(&name, spec, kinds, user_home).map_err(|e| fail(e.to_string()))?;
        profile.source = ProfileSource::Config;
        set.insert(profile);
    }
    Ok(set)
}
