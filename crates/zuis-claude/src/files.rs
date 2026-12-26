//! Where Claude Code saves a conversation:
//! `<config dir>/projects/<slug of the directory it ran in>/<id>.jsonl`.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zuis_core::Timestamp;

/// The conversations an agent has saved, and the log its `SessionStart` hook
/// writes for zuis. Ids given to it are UUIDs.
pub trait SessionFiles: Send + Sync {
    fn exists(&self, config_dir: &Path, home: &Path, id: &str) -> bool;
    /// The whole transcript.
    fn read(&self, _config_dir: &Path, _home: &Path, _id: &str) -> Option<String> {
        None
    }
    /// Whether something is where the transcript would be, readable or not.
    fn present(&self, _config_dir: &Path, _home: &Path, _id: &str) -> bool {
        false
    }
    /// Up to `max` bytes of a transcript from `offset`; fewer at its end. The
    /// default reads it whole, for files that are not on a disk.
    fn read_at(
        &self,
        config_dir: &Path,
        home: &Path,
        id: &str,
        offset: u64,
        max: usize,
    ) -> io::Result<Vec<u8>> {
        let raw = self
            .read(config_dir, home, id)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let from = usize::try_from(offset).unwrap_or(usize::MAX);
        let bytes = raw.as_bytes().get(from..).unwrap_or_default();
        Ok(bytes[..bytes.len().min(max)].to_vec())
    }
    /// The size of a transcript and when it last changed.
    fn stamp(&self, _config_dir: &Path, _home: &Path, _id: &str) -> Option<(u64, SystemTime)> {
        None
    }
    /// The start of a transcript.
    fn head(&self, _config_dir: &Path, _home: &Path, _id: &str) -> Option<String> {
        None
    }
    /// The conversations saved for a home, and when each was last written.
    fn list(&self, _config_dir: &Path, _home: &Path) -> Vec<(String, Timestamp)> {
        Vec::new()
    }
    /// Where the hook of a bot's agent appends what it is told.
    fn log_path(&self, _label: &str) -> Option<PathBuf> {
        None
    }
    /// Empties the log before an agent is started.
    fn clear_log(&self, _label: &str) -> std::io::Result<()> {
        Ok(())
    }
    fn log(&self, _label: &str) -> Option<String> {
        None
    }
    /// The size of the hook log and when it last changed. `None` makes zuis read
    /// it with [`SessionFiles::log`].
    fn log_stamp(&self, _label: &str) -> Option<(u64, SystemTime)> {
        None
    }
    /// Up to `max` bytes of the hook log from `offset`.
    fn log_read_at(&self, _label: &str, _offset: u64, _max: usize) -> io::Result<Vec<u8>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    fn remove_log(&self, _label: &str) {}
}

/// Longer slugs are cut and get a hash of Claude Code's own, which is not
/// copied here. Measured on 2.1.353.
const MAX_SLUG: usize = 200;

/// Every UTF-16 unit that is not an ASCII letter or digit becomes `-`.
/// `None` if the path is too long to know the name.
pub fn slug(path: &str) -> Option<String> {
    let slug: String = path
        .encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect();
    (slug.len() <= MAX_SLUG).then_some(slug)
}

/// The most of a hook log that is read: the newest lines.
pub(crate) const MAX_LOG: u64 = 64 * 1024;
/// Enough for the records before the first thing a person says.
const MAX_HEAD: u64 = 256 * 1024;

pub struct ClaudeSessions {
    /// Where the hook logs of the bots are.
    pub logs: PathBuf,
}

fn directory(config_dir: &Path, home: &Path) -> Option<PathBuf> {
    // Claude Code names the directory after the resolved path.
    let home = home.canonicalize().ok()?;
    let slug = home.to_str().and_then(slug)?;
    Some(config_dir.join("projects").join(slug))
}

fn transcript(config_dir: &Path, home: &Path, id: &str) -> Option<PathBuf> {
    Some(directory(config_dir, home)?.join(format!("{id}.jsonl")))
}

/// A regular file only: opening a pipe would wait for a writer.
fn open(path: &Path) -> Option<File> {
    path.is_file().then(|| File::open(path).ok()).flatten()
}

/// Up to `max` bytes of `path` from `offset`, fewer only at its end.
fn read_part(path: &Path, offset: u64, max: usize) -> io::Result<Vec<u8>> {
    use std::os::unix::fs::FileExt;
    let file = open(path).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let mut bytes = vec![0; max];
    let mut filled = 0;
    while filled < max {
        match file.read_at(&mut bytes[filled..], offset + filled as u64)? {
            0 => break,
            n => filled += n,
        }
    }
    bytes.truncate(filled);
    Ok(bytes)
}

/// Bytes that are not UTF-8, such as a character cut at a limit, are replaced.
fn text(mut from: impl Read) -> Option<String> {
    let mut bytes = Vec::new();
    from.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl SessionFiles for ClaudeSessions {
    fn exists(&self, config_dir: &Path, home: &Path, id: &str) -> bool {
        transcript(config_dir, home, id).is_some_and(|file| file.is_file())
    }

    fn read(&self, config_dir: &Path, home: &Path, id: &str) -> Option<String> {
        text(open(&transcript(config_dir, home, id)?)?)
    }

    fn present(&self, config_dir: &Path, home: &Path, id: &str) -> bool {
        // An error other than "not there" means there is something zuis cannot reach.
        transcript(config_dir, home, id).is_some_and(|file| {
            !matches!(file.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
        })
    }

    fn read_at(
        &self,
        config_dir: &Path,
        home: &Path,
        id: &str,
        offset: u64,
        max: usize,
    ) -> io::Result<Vec<u8>> {
        let file = transcript(config_dir, home, id)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        read_part(&file, offset, max)
    }

    fn stamp(&self, config_dir: &Path, home: &Path, id: &str) -> Option<(u64, SystemTime)> {
        let data = fs::metadata(transcript(config_dir, home, id)?).ok()?;
        let file = Some(&data).filter(|data| data.is_file())?;
        Some((file.len(), file.modified().ok()?))
    }

    fn head(&self, config_dir: &Path, home: &Path, id: &str) -> Option<String> {
        text(open(&transcript(config_dir, home, id)?)?.take(MAX_HEAD))
    }

    fn list(&self, config_dir: &Path, home: &Path) -> Vec<(String, Timestamp)> {
        let Some(entries) = directory(config_dir, home).and_then(|d| fs::read_dir(d).ok()) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let id = name.strip_suffix(".jsonl")?.to_owned();
                let data = entry.metadata().ok().filter(fs::Metadata::is_file)?;
                Some((id, data.modified().ok()?.into()))
            })
            .collect()
    }

    fn log_path(&self, label: &str) -> Option<PathBuf> {
        Some(self.logs.join(format!("{label}.jsonl")))
    }

    fn clear_log(&self, label: &str) -> io::Result<()> {
        let Some(path) = self.log_path(label) else {
            return Ok(());
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.logs)?;
        // Made here, so that the hook's `>>` does not choose the mode.
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))
    }

    fn log(&self, label: &str) -> Option<String> {
        let mut file = open(&self.log_path(label)?)?;
        let length = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(MAX_LOG)))
            .ok()?;
        text(file)
    }

    fn log_stamp(&self, label: &str) -> Option<(u64, SystemTime)> {
        let data = fs::metadata(self.log_path(label)?).ok()?;
        let file = Some(&data).filter(|data| data.is_file())?;
        Some((file.len(), file.modified().ok()?))
    }

    fn log_read_at(&self, label: &str, offset: u64, max: usize) -> io::Result<Vec<u8>> {
        let path = self
            .log_path(label)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        read_part(&path, offset, max)
    }

    fn remove_log(&self, label: &str) {
        if let Some(path) = self.log_path(label) {
            // Nothing to do about a file that stays: it is emptied before use.
            let _ = fs::remove_file(path);
        }
    }
}
