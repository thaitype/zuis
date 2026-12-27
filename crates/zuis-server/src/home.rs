//! The home of a bot: a git repository the bot works in (@ref SERVER-4). zuis never
//! commits in it and never deletes it.

use std::fs;
use std::path::{Component, Path, PathBuf};

use zuis_core::{BotName, CoreError, ErrorCode, HomeMaker};

/// Makes homes under `base` unless a path is given.
pub struct HomeDirs {
    pub base: PathBuf,
    /// The user's home directory, which is never a bot's home.
    pub user_home: Option<PathBuf>,
    /// The config and state directories of zuisd: no home may be one, hold one
    /// or lie inside one, so a bot is never given the client file or the
    /// signing key (@ref SERVER-4, @ref SERVER-5).
    pub protected: Vec<PathBuf>,
}

/// `path` with every link followed as far as it exists, and the rest kept.
/// `None` when a `..` is left that cannot be resolved.
fn resolved(path: &Path) -> Option<PathBuf> {
    let mut rest = Vec::new();
    let mut here = path.to_path_buf();
    loop {
        if let Ok(mut done) = fs::canonicalize(&here) {
            done.extend(rest.iter().rev());
            return Some(done);
        }
        let name = here.file_name()?.to_owned();
        rest.push(name);
        here = here.parent()?.to_path_buf();
    }
}

impl HomeDirs {
    /// Homes under `base`, with nothing kept out.
    pub fn in_dir(base: PathBuf) -> Self {
        Self {
            base,
            user_home: None,
            protected: Vec::new(),
        }
    }

    /// Whether a bot may have `home`. The check uses the resolved paths.
    pub fn allowed(&self, home: &Path) -> bool {
        if home.components().any(|c| c == Component::ParentDir) && !home.exists() {
            return false;
        }
        let Some(home) = resolved(home) else {
            return false;
        };
        if self
            .user_home
            .as_deref()
            .and_then(resolved)
            .is_some_and(|user| user == home)
        {
            return false;
        }
        !self.protected.iter().any(|dir| {
            // A directory that cannot be resolved is compared as it is.
            let dir = resolved(dir).unwrap_or_else(|| dir.clone());
            home.starts_with(&dir) || dir.starts_with(&home)
        })
    }
}

impl HomeMaker for HomeDirs {
    fn create(
        &self,
        bot: &BotName,
        home: Option<PathBuf>,
        instruction_file: &str,
    ) -> Result<PathBuf, CoreError> {
        let home = home.unwrap_or_else(|| self.base.join(bot.as_str()));
        if !home.is_absolute() || home.to_string_lossy().chars().any(char::is_control) {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "home must be an absolute path without control characters",
            ));
        }
        if !self.allowed(&home) {
            return Err(CoreError::new(
                ErrorCode::HomeNotAllowed,
                format!(
                    "{} is the user's home, or holds or lies inside the config or state \
                     directory of zuisd",
                    home.display()
                ),
            ));
        }
        zuis_botfiles::make_home(&home, bot.as_str(), instruction_file)?;
        Ok(home)
    }
}
