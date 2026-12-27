//! Moving the files of 0.5 into `ZUIS_HOME` (@ref SERVER-10). Removed at 1.0.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The two directories of 0.5, and the two of 0.6 that take their files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moves {
    pub old_config: PathBuf,
    pub old_state: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error("{0}: a zuisd of 0.5 still runs and holds this lock; stop it, then start zuisd again")]
    Running(PathBuf),
    #[error(
        "{old} is also at {new}: zuisd moves nothing and overwrites nothing; remove one of them"
    )]
    Both { old: PathBuf, new: PathBuf },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> MoveError {
    let path = path.to_owned();
    move |source| MoveError::Io { path, source }
}

/// The files of the old config directory, and of the old state directory.
/// The lock is not among them, and nor are the hook logs, which are emptied
/// at each start.
const CONFIG: [&str; 1] = ["config.toml"];
/// Kept in the old config directory by 0.5, and in the state directory now.
const CLIENT: [&str; 1] = ["client"];
const STATE: [&str; 6] = [
    "zuis.db",
    "zuis.db-wal",
    "zuis.db-shm",
    "herdr.log",
    "token-key",
    "oidc-jwks.json",
];

const LOCK: &str = "zuisd.lock";

/// Moves what exists, telling `said` of each file. Nothing happens when the
/// old directories are not there.
pub fn move_files(moves: &Moves, said: &mut dyn FnMut(String)) -> Result<(), MoveError> {
    move_with(moves, said, &|from, to| fs::rename(from, to))
}

/// As `move_files`, with the rename it uses given. The tests make it fail the
/// way a rename across file systems does.
pub fn move_with(
    moves: &Moves,
    said: &mut dyn FnMut(String),
    rename: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> Result<(), MoveError> {
    // The old lock first: a 0.5 zuisd that runs holds it.
    let lock_path = moves.old_state.join(LOCK);
    let lock = match OpenOptions::new().write(true).open(&lock_path) {
        Ok(file) => {
            match file.try_lock() {
                Ok(()) => {}
                Err(fs::TryLockError::WouldBlock) => return Err(MoveError::Running(lock_path)),
                Err(fs::TryLockError::Error(e)) => return Err(io_error(&lock_path)(e)),
            }
            Some(file)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(io_error(&lock_path)(e)),
    };

    let mut plan = Vec::new();
    for (from, to, names) in [
        (&moves.old_config, &moves.config, &CONFIG[..]),
        (&moves.old_config, &moves.state, &CLIENT[..]),
        (&moves.old_state, &moves.state, &STATE[..]),
    ] {
        for name in names {
            let old = from.join(name);
            match fs::symlink_metadata(&old) {
                Ok(_) => plan.push((old, to.join(name))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error(&old)(e)),
            }
        }
    }
    // Everything is looked at before anything moves.
    for (old, new) in &plan {
        match fs::symlink_metadata(new) {
            Ok(_) => {
                return Err(MoveError::Both {
                    old: old.clone(),
                    new: new.clone(),
                });
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(new)(e)),
        }
    }
    for (old, new) in &plan {
        let dir = new.parent().unwrap_or(Path::new("."));
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io_error(dir))?;
        match rename(old, new) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => copy_over(old, new)?,
            Err(e) => return Err(io_error(old)(e)),
        }
        said(format!("moved {} to {}", old.display(), new.display()));
    }

    clear_hook_logs(&moves.old_state.join("sessions"))?;

    // Nothing holds the old lock now but this process.
    if lock.is_some() {
        let _ = fs::remove_file(&lock_path);
    }
    drop(lock);
    for dir in [&moves.old_config, &moves.old_state] {
        // Fails, and leaves it, when something else is in it: that is said.
        if fs::remove_dir(dir).is_err() && dir.exists() {
            let left = names(dir);
            if !left.is_empty() {
                said(format!(
                    "{} stays: it still holds {}",
                    dir.display(),
                    left.join(", ")
                ));
            }
        }
    }
    Ok(())
}

/// Copies to a temporary file beside `new`, syncs, renames it into place, and
/// only then removes `old`. A stop half way leaves the old file whole.
fn copy_over(old: &Path, new: &Path) -> Result<(), MoveError> {
    let meta = fs::metadata(old).map_err(io_error(old))?;
    let mut temp = new.as_os_str().to_owned();
    temp.push(".moving");
    let temp = PathBuf::from(temp);
    let copied = (|| {
        let mut from = File::open(old)?;
        let mut to = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(meta.mode() & 0o777)
            .open(&temp)?;
        io::copy(&mut from, &mut to)?;
        to.flush()?;
        to.sync_all()?;
        fs::rename(&temp, new)?;
        if let Some(dir) = new.parent() {
            File::open(dir)?.sync_all()?;
        }
        Ok::<(), io::Error>(())
    })();
    if let Err(e) = copied {
        let _ = fs::remove_file(&temp);
        return Err(io_error(new)(e));
    }
    fs::remove_file(old).map_err(io_error(old))
}

/// The hook logs of 0.5 are emptied at each start, so they are removed, not
/// moved: the `*.jsonl` files of `sessions/`, and the directory when that
/// leaves it empty. Anything else in it stays.
fn clear_hook_logs(dir: &Path) -> Result<(), MoveError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_error(dir)(e)),
    };
    for entry in entries {
        let path = entry.map_err(io_error(dir))?.path();
        let plain = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
        if plain && path.extension().is_some_and(|e| e == "jsonl") {
            fs::remove_file(&path).map_err(io_error(&path))?;
        }
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}
