//! Raw access to the files of a bot, wherever they are (@ref CORE-13): the home, the
//! agent's config directory and the hook log, and nothing else.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use async_trait::async_trait;

/// The most one [`BotFiles::read`] may ask for. A larger file is read by a loop.
pub const MAX_READ: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    File,
    Folder,
    Link,
    Other,
}

/// What an lstat says: a link is not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub size: u64,
    pub modified: SystemTime,
    pub kind: FileType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub stat: Stat,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilesError {
    #[error("not found")]
    NotFound,
    /// The path is outside what a bot may reach, or a link leads out of it.
    #[error("not allowed: {0}")]
    Denied(String),
    #[error("{asked} bytes asked, at most {cap} at once")]
    TooLarge { asked: u64, cap: u64 },
    /// The files cannot be reached now, as when a runner is not connected.
    #[error("files unavailable: {0}")]
    Unavailable(String),
    #[error("{0}")]
    Io(String),
}

impl FilesError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound)
    }
}

/// Every path lies in the home, the agent's config directory or the hook log,
/// after links are resolved: a link inside them to a file outside is refused,
/// while [`BotFiles::stat`] of the link itself answers.
#[async_trait]
pub trait BotFiles: Send + Sync {
    /// The path with its links resolved.
    async fn realpath(&self, path: &Path) -> Result<PathBuf, FilesError>;
    /// An lstat: a link answers for itself.
    async fn stat(&self, path: &Path) -> Result<Stat, FilesError>;
    /// The entries of a folder, each with its stat.
    async fn list(&self, path: &Path) -> Result<Vec<Entry>, FilesError>;
    /// Up to `max` bytes from `offset`, fewer only at the end of the file.
    /// `max` is at most [`MAX_READ`].
    async fn read(&self, path: &Path, offset: u64, max: u64) -> Result<Vec<u8>, FilesError>;
    /// Empties the hook log before a start: its folder is made `0700` and the
    /// file `0600`. The only write.
    async fn clear_hook_log(&self, path: &Path) -> Result<(), FilesError>;
    /// A path this process can open itself, as for a database, after the same
    /// checks as the rest. `None` where the files are not on this machine.
    fn local_path(&self, _path: &Path) -> Option<PathBuf> {
        None
    }
}

/// The files of a bot that cannot be reached: what a core made without a
/// runtime sees.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFiles;

#[async_trait]
impl BotFiles for NoFiles {
    async fn realpath(&self, _: &Path) -> Result<PathBuf, FilesError> {
        Err(FilesError::Unavailable("no files".into()))
    }
    async fn stat(&self, _: &Path) -> Result<Stat, FilesError> {
        Err(FilesError::Unavailable("no files".into()))
    }
    async fn list(&self, _: &Path) -> Result<Vec<Entry>, FilesError> {
        Err(FilesError::Unavailable("no files".into()))
    }
    async fn read(&self, _: &Path, _: u64, _: u64) -> Result<Vec<u8>, FilesError> {
        Err(FilesError::Unavailable("no files".into()))
    }
    async fn clear_hook_log(&self, _: &Path) -> Result<(), FilesError> {
        Err(FilesError::Unavailable("no files".into()))
    }
}
