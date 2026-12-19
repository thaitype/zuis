//! The home of a bot: a git repository the bot works in (SERVER-4). zuis never
//! commits in it and never deletes it.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use zuis_core::{BotName, CoreError, ErrorCode, HomeMaker};

const GITIGNORE: &str = ".env\n*.log\n";

/// Makes homes under `base` unless a path is given.
pub struct HomeDirs {
    pub base: PathBuf,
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
        let instructions =
            format!("# {bot}\n\nYou are the bot \"{bot}\". Messages reach you through zuis.\n");
        fs::write(home.join(instruction_file), instructions)
            .and_then(|()| fs::write(home.join(".gitignore"), GITIGNORE))
            .map_err(|e| internal("cannot write into the home", e))?;
        Ok(home)
    }
}
