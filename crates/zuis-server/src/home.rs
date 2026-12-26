//! The home of a bot: a git repository the bot works in (SERVER-4). zuis never
//! commits in it and never deletes it.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use zuis_core::{BotName, CoreError, ErrorCode, HomeMaker};

const GITIGNORE: &str = ".env\n*.log\n";

/// Makes homes under `base` unless a path is given.
pub struct HomeDirs {
    pub base: PathBuf,
    /// The user's home directory, which is never a bot's home.
    pub user_home: Option<PathBuf>,
    /// The config and state directories of zuisd: no home may be one, hold one
    /// or lie inside one, so a bot is never given the client file or the
    /// signing key (SERVER-4, SERVER-5).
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

fn internal(what: &str, error: impl std::fmt::Display) -> CoreError {
    CoreError::new(ErrorCode::Internal, format!("{what}: {error}"))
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
        let not_empty = || {
            CoreError::new(
                ErrorCode::HomeNotEmpty,
                format!("{} exists and is not empty", home.display()),
            )
        };
        match fs::read_dir(&home) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    return Err(not_empty());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) if e.kind() == io::ErrorKind::NotADirectory => return Err(not_empty()),
            Err(e) => return Err(internal("cannot read the home", e)),
        }
        fs::create_dir_all(&home).map_err(|e| internal("cannot create the home", e))?;
        let git = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&home)
            // Without this, git could initialise some other repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .map_err(|e| internal("cannot run git", e))?;
        if !git.status.success() {
            return Err(internal(
                "git init failed",
                String::from_utf8_lossy(&git.stderr),
            ));
        }
        let instructions = format!(
            "# {bot}\n\nYou are the bot \"{bot}\". Messages reach you through zuis.\n\n\
             A message that starts with `<sender>NAME</sender>` comes from the bot NAME. \
             To answer it, run `zuis send NAME \"...\"`.\n"
        );
        fs::write(home.join(instruction_file), instructions)
            .and_then(|()| fs::write(home.join(".gitignore"), GITIGNORE))
            .map_err(|e| internal("cannot write into the home", e))?;
        Ok(home)
    }
}
