//! The credential files (@ref DOCKER-3): one file per credential in
//! `node/state/secrets/<profile>/`, and a bot's own in `node/state/secrets/bots/<label>/`,
//! which overrides the profile's. A value is never in an error text, a log or a `Debug`.

use std::fs;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The credential files zuis knows: the file name, and the agent's variable it fills.
pub const CREDENTIALS: &[(&str, &str)] = &[
    ("claude-oauth-token", "CLAUDE_CODE_OAUTH_TOKEN"),
    ("xai-api-key", "XAI_API_KEY"),
];

/// A credential's value. It cannot be printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Debug, Clone)]
pub struct Credential {
    /// The file name, such as `claude-oauth-token`.
    pub file: &'static str,
    /// The variable of the agent that the file fills.
    pub var: &'static str,
    pub value: Secret,
}

#[derive(Debug, thiserror::Error)]
pub enum SecretsError {
    #[error("{0:?} is not a valid name for a folder of credentials")]
    BadName(String),
    #[error("credential file {} is not a plain file", .0.display())]
    NotAFile(PathBuf),
    #[error("credential file {} can be read by others; make it 0600", .0.display())]
    TooOpen(PathBuf),
    #[error("credential file {} cannot be read: {source}", .path.display())]
    Unreadable {
        path: PathBuf,
        source: std::io::Error,
    },
}

#[derive(Debug, Clone)]
pub struct Secrets {
    root: PathBuf,
}

fn component(name: &str) -> Result<&str, SecretsError> {
    let ok = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\0'])
        && name.len() <= 128;
    if ok {
        Ok(name)
    } else {
        Err(SecretsError::BadName(name.to_owned()))
    }
}

impl Secrets {
    /// `root` is `node/state/secrets`.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The folder of a profile's credentials.
    pub fn profile_dir(&self, profile: &str) -> Result<PathBuf, SecretsError> {
        Ok(self.root.join(component(profile)?))
    }

    /// The folder of one bot's own credentials. `bots` is a name that no profile can have.
    pub fn bot_dir(&self, label: &str) -> Result<PathBuf, SecretsError> {
        Ok(self.root.join("bots").join(component(label)?))
    }

    /// The credentials this bot gets: each known file, the bot's own over the profile's.
    /// A missing or empty file is no credential. Symlinks are refused, and so is a file that
    /// the group or others can read.
    pub fn resolve(&self, profile: &str, label: &str) -> Result<Vec<Credential>, SecretsError> {
        if profile == "bots" {
            return Err(SecretsError::BadName(profile.to_owned()));
        }
        let (own, shared) = (self.bot_dir(label)?, self.profile_dir(profile)?);
        let mut found = Vec::new();
        for (file, var) in CREDENTIALS {
            let value = match read_one(&own.join(file))? {
                Some(v) => Some(v),
                None => read_one(&shared.join(file))?,
            };
            if let Some(value) = value {
                found.push(Credential {
                    file,
                    var,
                    value: Secret(value),
                });
            }
        }
        Ok(found)
    }
}

fn read_one(path: &Path) -> Result<Option<String>, SecretsError> {
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        // O_NOFOLLOW on a link: ELOOP.
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err(SecretsError::NotAFile(path.to_owned()));
        }
        Err(e) => {
            return Err(SecretsError::Unreadable {
                path: path.to_owned(),
                source: e,
            });
        }
    };
    let meta = file.metadata().map_err(|e| SecretsError::Unreadable {
        path: path.to_owned(),
        source: e,
    })?;
    if !meta.is_file() {
        return Err(SecretsError::NotAFile(path.to_owned()));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(SecretsError::TooOpen(path.to_owned()));
    }
    let mut text = String::new();
    file.take(64 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| SecretsError::Unreadable {
            path: path.to_owned(),
            source: e,
        })?;
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}
