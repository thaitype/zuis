//! The files of a bot on a disk (@ref CORE-11, @ref CORE-13): the node's own for the Local runtime,
//! and the runner's inside a container. Written once for both.

mod home;
mod trust;

pub use home::{instructions, make_home};
pub use trust::record_trust;

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use async_trait::async_trait;
use zuis_core::files::{BotFiles, Entry, FileType, FilesError, MAX_READ, Stat};

/// What a bot may reach on a disk: the roots it was made with and nothing else.
#[derive(Debug, Clone)]
pub struct DiskFiles {
    /// Each with its links resolved, once, when this was made.
    roots: Vec<PathBuf>,
    hook_log_dir: PathBuf,
}

/// `path` with every link followed as far as it exists, and the rest kept.
/// `None` where a `..` is left that cannot be resolved.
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

fn denied(path: &Path) -> FilesError {
    FilesError::Denied(format!(
        "{} is outside the files of the bot",
        path.display()
    ))
}

fn error(e: io::Error) -> FilesError {
    match e.kind() {
        io::ErrorKind::NotFound => FilesError::NotFound,
        _ => FilesError::Io(e.to_string()),
    }
}

fn kind(meta: &Metadata) -> FileType {
    let kind = meta.file_type();
    if kind.is_file() {
        FileType::File
    } else if kind.is_dir() {
        FileType::Folder
    } else if kind.is_symlink() {
        FileType::Link
    } else {
        FileType::Other
    }
}

fn stat_of(meta: &Metadata) -> Stat {
    Stat {
        size: meta.len(),
        modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        kind: kind(meta),
    }
}

/// Runs a disk call on a thread made for blocking.
async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, FilesError> + Send + 'static,
) -> Result<T, FilesError> {
    tokio::task::spawn_blocking(call)
        .await
        .map_err(|e| FilesError::Io(format!("a disk call failed: {e}")))?
}

impl DiskFiles {
    /// The files under `roots` and under the folder of the hook logs. A root
    /// that is not there yet is taken as the path says, links resolved as far as
    /// they go.
    pub fn new(roots: impl IntoIterator<Item = PathBuf>, hook_log_dir: PathBuf) -> Self {
        let hook_log_dir = resolved(&hook_log_dir).unwrap_or(hook_log_dir);
        let mut roots: Vec<PathBuf> = roots
            .into_iter()
            .map(|root| resolved(&root).unwrap_or(root))
            .collect();
        roots.push(hook_log_dir.clone());
        Self {
            roots,
            hook_log_dir,
        }
    }

    fn inside(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }

    /// The path with its links followed, if it is inside.
    fn target(&self, path: &Path) -> Result<PathBuf, FilesError> {
        if !path.is_absolute() {
            return Err(denied(path));
        }
        let target = resolved(path).ok_or_else(|| denied(path))?;
        if self.inside(&target) {
            Ok(target)
        } else {
            Err(denied(path))
        }
    }

    /// The place of the entry itself, which is not followed if it is a link: its
    /// folder is resolved and its name kept.
    fn entry(&self, path: &Path) -> Result<PathBuf, FilesError> {
        if !path.is_absolute() {
            return Err(denied(path));
        }
        let name = match path.components().next_back() {
            Some(Component::Normal(name)) => name.to_owned(),
            // The root, `.` and `..` name a folder, not an entry of one.
            _ => return self.target(path),
        };
        let folder = path.parent().ok_or_else(|| denied(path))?;
        let folder = resolved(folder).ok_or_else(|| denied(path))?;
        let entry = folder.join(name);
        if self.inside(&entry) {
            Ok(entry)
        } else {
            Err(denied(path))
        }
    }
}

#[async_trait]
impl BotFiles for DiskFiles {
    async fn realpath(&self, path: &Path) -> Result<PathBuf, FilesError> {
        let path = path.to_owned();
        let this = self.clone();
        blocking(move || {
            let target = this.target(&path)?;
            fs::canonicalize(&target).map_err(error)
        })
        .await
    }

    async fn stat(&self, path: &Path) -> Result<Stat, FilesError> {
        let path = path.to_owned();
        let this = self.clone();
        blocking(move || {
            let entry = this.entry(&path)?;
            fs::symlink_metadata(entry)
                .map(|meta| stat_of(&meta))
                .map_err(error)
        })
        .await
    }

    async fn list(&self, path: &Path) -> Result<Vec<Entry>, FilesError> {
        let path = path.to_owned();
        let this = self.clone();
        blocking(move || {
            let folder = this.target(&path)?;
            let mut entries = Vec::new();
            for entry in fs::read_dir(folder).map_err(error)? {
                let entry = entry.map_err(error)?;
                // An entry that goes while it is listed is not one.
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                entries.push(Entry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    stat: stat_of(&meta),
                });
            }
            Ok(entries)
        })
        .await
    }

    async fn read(&self, path: &Path, offset: u64, max: u64) -> Result<Vec<u8>, FilesError> {
        if max > MAX_READ {
            return Err(FilesError::TooLarge {
                asked: max,
                cap: MAX_READ,
            });
        }
        let path = path.to_owned();
        let this = self.clone();
        blocking(move || {
            let target = this.target(&path)?;
            // Before the open: a regular file only, so that nothing here can wait for
            // a writer or touch a device.
            let meta = fs::symlink_metadata(&target).map_err(error)?;
            if !meta.is_file() {
                return Err(FilesError::Io(format!("{} is not a file", path.display())));
            }
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&target)
                .map_err(error)?;
            // After the open: what was opened is what was checked, if the path was
            // swapped for a pipe or a device between the two calls.
            if !file.metadata().map_err(error)?.is_file() {
                return Err(FilesError::Io(format!("{} is not a file", path.display())));
            }
            let want = usize::try_from(max).map_err(|e| FilesError::Io(e.to_string()))?;
            // Never more than the file has, so that a large ask does not allocate.
            let have = meta.len().saturating_sub(offset);
            let mut bytes = vec![0; want.min(usize::try_from(have).unwrap_or(want))];
            let mut filled = 0;
            while filled < bytes.len() {
                match file.read_at(&mut bytes[filled..], offset + filled as u64) {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(error(e)),
                }
            }
            bytes.truncate(filled);
            Ok(bytes)
        })
        .await
    }

    async fn clear_hook_log(&self, path: &Path) -> Result<(), FilesError> {
        let path = path.to_owned();
        let this = self.clone();
        blocking(move || {
            let entry = this.entry(&path)?;
            if entry.parent() != Some(this.hook_log_dir.as_path()) {
                return Err(FilesError::Denied(format!(
                    "{} is not in the folder of the hook logs",
                    path.display()
                )));
            }
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&this.hook_log_dir)
                .map_err(error)?;
            // Made here, so that the hook's `>>` does not choose the mode.
            let file: File = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&entry)
                .map_err(error)?;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(error)
        })
        .await
    }

    fn local_path(&self, path: &Path) -> Option<PathBuf> {
        self.target(path).ok()
    }
}
