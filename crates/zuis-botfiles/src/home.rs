//! Making the home of a bot: a git repository with the instruction file and a
//! `.gitignore` (@ref SERVER-4). Written once, for zuisd's own disk and for a runner.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use zuis_core::{CoreError, ErrorCode};

const GITIGNORE: &str = ".env\n*.log\n";

fn internal(what: &str, error: impl std::fmt::Display) -> CoreError {
    CoreError::new(ErrorCode::Internal, format!("{what}: {error}"))
}

/// The text of the instruction file.
pub fn instructions(bot: &str) -> String {
    format!(
        "# {bot}\n\nYou are the bot \"{bot}\". Messages reach you through zuis.\n\n\
         A message that starts with `<sender>NAME</sender>` comes from the bot NAME. \
         To answer it, run `zuis send NAME \"...\"`.\n"
    )
}

/// Makes `home`, which must be absolute, free of control characters, and
/// missing or empty (@ref PRN-10): `git init`, the instruction file and a
/// `.gitignore`. Where a home may be is the caller's to decide.
pub fn make_home(home: &Path, bot: &str, instruction_file: &str) -> Result<(), CoreError> {
    if !home.is_absolute() || home.to_string_lossy().chars().any(char::is_control) {
        return Err(CoreError::new(
            ErrorCode::InvalidRequest,
            "home must be an absolute path without control characters",
        ));
    }
    let not_empty = || {
        CoreError::new(
            ErrorCode::HomeNotEmpty,
            format!(
                "{} exists and is not empty. It may be the home of a removed bot: use another \
                 name, give --home, or move the folder away.",
                home.display()
            ),
        )
    };
    match fs::read_dir(home) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(not_empty());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) if e.kind() == io::ErrorKind::NotADirectory => return Err(not_empty()),
        Err(e) => return Err(internal("cannot read the home", e)),
    }
    fs::create_dir_all(home).map_err(|e| internal("cannot create the home", e))?;
    let git = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(home)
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
    fs::write(home.join(instruction_file), instructions(bot))
        .and_then(|()| fs::write(home.join(".gitignore"), GITIGNORE))
        .map_err(|e| internal("cannot write into the home", e))
}
