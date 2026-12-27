//! The folders that one container gets (`node/state/boxes/<box>/{tokens,secrets}`): its own
//! runner token and its own credential files, so no container sees another bot's. Both are
//! mounted read-only. They are rewritten before each start and removed with the container.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::modes::Modes;
use crate::secrets::Credential;

#[derive(Debug, thiserror::Error)]
pub enum BoxError {
    #[error("{} is open to the group or others (mode {mode:o}); it holds tokens and must be 0700", .path.display())]
    StateNotPrivate { path: PathBuf, mode: u32 },
    #[error("{0:?} is not a name for a box or a token file")]
    BadName(String),
    #[error("{}: {source}", .path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> BoxError + '_ {
    move |source| BoxError::Io {
        path: path.to_owned(),
        source,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxPaths {
    pub tokens_dir: PathBuf,
    /// `None` when the bot has no credential: nothing is mounted at `/run/secrets`.
    pub secrets_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Boxes {
    /// `node/state`.
    state: PathBuf,
}

fn name(n: &str) -> Result<&str, BoxError> {
    let ok = !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\0']) && n.len() <= 128;
    if ok {
        Ok(n)
    } else {
        Err(BoxError::BadName(n.to_owned()))
    }
}

impl Boxes {
    pub fn new(state: PathBuf) -> Self {
        Self { state }
    }

    /// The folder of one container: its tokens, its credentials and what zuisd keeps about it.
    pub fn box_dir(&self, box_name: &str) -> Result<PathBuf, BoxError> {
        Ok(self.state.join("boxes").join(name(box_name)?))
    }

    /// `node/state` is what keeps other host users out of the folders below, whatever their
    /// modes: it is made `0700`, and a state folder that others can enter is refused.
    fn private_state(&self) -> Result<(), BoxError> {
        match fs::metadata(&self.state) {
            Ok(m) => {
                let mode = m.mode() & 0o777;
                if mode & 0o077 != 0 {
                    return Err(BoxError::StateNotPrivate {
                        path: self.state.clone(),
                        mode,
                    });
                }
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.state)
                .map_err(io(&self.state)),
            Err(e) => Err(io(&self.state)(e)),
        }
    }

    /// Makes the container's folders with exactly these files: the runner token as
    /// `tokens/<bot label>`, and a file per credential. Anything else in them is removed.
    pub fn prepare(
        &self,
        box_name: &str,
        bot_label: &str,
        token: &str,
        credentials: &[Credential],
        modes: Modes,
    ) -> Result<BoxPaths, BoxError> {
        self.private_state()?;
        let dir = self.box_dir(box_name)?;
        let tokens = dir.join("tokens");
        write_folder(&tokens, &[(name(bot_label)?, token)], modes)?;
        let secrets = dir.join("secrets");
        let files: Vec<(&str, &str)> = credentials
            .iter()
            .map(|c| (c.file, c.value.expose()))
            .collect();
        let secrets_dir = if files.is_empty() {
            remove_dir(&secrets)?;
            None
        } else {
            write_folder(&secrets, &files, modes)?;
            Some(secrets)
        };
        // The box folder holds no files of its own: only the two folders, so its mode is the
        // same as theirs, which the container's user must be able to enter.
        fs::set_permissions(&dir, fs::Permissions::from_mode(modes.dir)).map_err(io(&dir))?;
        Ok(BoxPaths {
            tokens_dir: tokens,
            secrets_dir,
        })
    }

    /// Removes the container's folders, as a destroy does. Nothing else is touched.
    pub fn remove(&self, box_name: &str) -> Result<(), BoxError> {
        remove_dir(&self.box_dir(box_name)?)
    }
}

fn remove_dir(dir: &Path) -> Result<(), BoxError> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(dir)(e)),
    }
}

fn write_folder(dir: &Path, files: &[(&str, &str)], modes: Modes) -> Result<(), BoxError> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(io(dir))?;
    // A folder made by an earlier run keeps its mode until it is set again.
    fs::set_permissions(dir, fs::Permissions::from_mode(modes.dir)).map_err(io(dir))?;
    for entry in fs::read_dir(dir).map_err(io(dir))? {
        let entry = entry.map_err(io(dir))?;
        if !files.iter().any(|(n, _)| entry.file_name() == **n) {
            let path = entry.path();
            fs::remove_file(&path).map_err(io(&path))?;
        }
    }
    for (file, value) in files {
        let path = dir.join(name(file)?);
        let tmp = dir.join(format!(".{file}.new"));
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(modes.file)
            .open(&tmp)
            .map_err(io(&tmp))?;
        // The process umask may have removed bits; the mode is exactly what was asked.
        f.set_permissions(fs::Permissions::from_mode(modes.file))
            .map_err(io(&tmp))?;
        f.write_all(value.as_bytes()).map_err(io(&tmp))?;
        drop(f);
        fs::rename(&tmp, &path).map_err(io(&path))?;
    }
    Ok(())
}
