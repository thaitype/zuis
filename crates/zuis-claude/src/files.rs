//! Where Claude Code saves a conversation:
//! `<config dir>/projects/<slug of the directory it ran in>/<id>.jsonl`, and what
//! zuis asks of those files through [`BotFiles`].

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zuis_core::Timestamp;
use zuis_core::files::{BotFiles, FileType, FilesError};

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

pub(crate) type Stamp = (u64, SystemTime);

/// What is at a path.
pub(crate) enum Seen {
    Missing,
    /// A file, which is the only thing that is read.
    File(Stamp),
    /// Something else, or something that cannot be reached.
    Other,
}

pub(crate) async fn seen(files: &dyn BotFiles, path: &Path) -> Seen {
    let stat = match files.stat(path).await {
        Ok(stat) if stat.kind == FileType::Link => {
            // A link to a file in the bot's reach is the file.
            let Ok(target) = files.realpath(path).await else {
                return Seen::Other;
            };
            files.stat(&target).await
        }
        other => other,
    };
    match stat {
        Ok(stat) if stat.kind == FileType::File => Seen::File((stat.size, stat.modified)),
        Ok(_) => Seen::Other,
        Err(FilesError::NotFound) => Seen::Missing,
        Err(_) => Seen::Other,
    }
}

/// Claude Code names the directory after the resolved path.
async fn directory(files: &dyn BotFiles, config_dir: &Path, home: &Path) -> Option<PathBuf> {
    let home = files.realpath(home).await.ok()?;
    let slug = home.to_str().and_then(slug)?;
    Some(config_dir.join("projects").join(slug))
}

pub(crate) async fn transcript(
    files: &dyn BotFiles,
    config_dir: &Path,
    home: &Path,
    id: &str,
) -> Option<PathBuf> {
    Some(
        directory(files, config_dir, home)
            .await?
            .join(format!("{id}.jsonl")),
    )
}

/// The start of a transcript, enough for what the person first said.
pub(crate) async fn head(files: &dyn BotFiles, path: &Path) -> Option<String> {
    let bytes = files.read(path, 0, MAX_HEAD).await.ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The conversations saved for a home, and when each was last written.
pub(crate) async fn list(
    files: &dyn BotFiles,
    config_dir: &Path,
    home: &Path,
) -> Vec<(String, Timestamp)> {
    let Some(dir) = directory(files, config_dir, home).await else {
        return Vec::new();
    };
    let Ok(entries) = files.list(&dir).await else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.stat.kind == FileType::File)
        .filter_map(|entry| {
            let id = entry.name.strip_suffix(".jsonl")?.to_owned();
            Some((id, entry.stat.modified.into()))
        })
        .collect()
}
