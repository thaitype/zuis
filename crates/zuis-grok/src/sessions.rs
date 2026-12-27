//! The conversations Grok keeps under `agent-host/sessions/<id>/`, and which of
//! them are a bot's.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;
use zuis_core::files::{BotFiles, FileType};
use zuis_core::terminal::{SessionStore, Where, blocking};
use zuis_core::{CoreError, SessionSummary, Transcript, Window};

use crate::transcript;

/// `meta.json` is a few hundred bytes.
const META_MAX: u64 = 64 * 1024;
const LISTED: usize = 100;
const NAME_CHARS: usize = 80;
/// Read transcripts kept, so a poll of an unchanged one reads nothing.
const CACHED: usize = 4;
/// Grok writes one of these whenever it saves something.
const WRITTEN: [&str; 4] = [
    "meta.json",
    "session.sqlite",
    "session.sqlite-wal",
    "grok-turn-lines/lines.json",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    schema_version: u32,
    session_id: String,
    workspace_paths: Vec<PathBuf>,
    title: Option<String>,
    updated_at_ms: Option<u64>,
    #[serde(default)]
    is_archived: bool,
}

/// A conversation of the bot's home.
struct Owned {
    id: Uuid,
    directory: PathBuf,
    meta: Meta,
    /// When it was last written or resumed. `updatedAtMs` alone misses a
    /// resume, which only writes `meta.json`.
    used: SystemTime,
    last_activity: SystemTime,
}

type Stamp = (u64, SystemTime);

#[derive(Default)]
pub(crate) struct Store {
    read: Mutex<Vec<(Uuid, Stamp, Transcript)>>,
    /// Sessions whose `meta.json` was reported.
    warned: Mutex<HashSet<Uuid>>,
}

async fn root(at: Where<'_>) -> Option<PathBuf> {
    at.files
        .realpath(&at.config_dir?.join("agent-host/sessions"))
        .await
        .ok()
}

async fn stamp(files: &dyn BotFiles, directory: &Path) -> Option<Stamp> {
    let mut found: Option<Stamp> = None;
    for name in WRITTEN {
        if let Ok(stat) = files.stat(&directory.join(name)).await {
            found = Some(match found {
                None => (stat.size, stat.modified),
                Some((size, at)) => (size + stat.size, at.max(stat.modified)),
            });
        }
    }
    found
}

/// The session's `meta.json` if it is of the shape zuis knows.
async fn known_meta(files: &dyn BotFiles, path: &Path, id: Uuid) -> Option<Meta> {
    let stat = files.stat(path).await.ok()?;
    if stat.kind != FileType::File || stat.size > META_MAX {
        return None;
    }
    let bytes = files.read(path, 0, META_MAX).await.ok()?;
    let meta: Meta = serde_json::from_slice(&bytes).ok()?;
    (meta.schema_version == 1 && Uuid::try_parse(&meta.session_id).ok() == Some(id)).then_some(meta)
}

async fn is_file(files: &dyn BotFiles, path: &Path) -> bool {
    files
        .stat(path)
        .await
        .is_ok_and(|stat| stat.kind == FileType::File)
}

/// The session is there, and what says whose it is cannot be read, or its
/// database is gone.
async fn broken(files: &dyn BotFiles, root: &Path, id: &str) -> bool {
    let Ok(id) = Uuid::try_parse(id) else {
        return false;
    };
    let directory = root.join(id.to_string());
    let meta = directory.join("meta.json");
    // Grok writes `meta.json` a moment after it makes the folder.
    files.stat(&meta).await.is_ok()
        && (known_meta(files, &meta, id).await.is_none()
            || !is_file(files, &directory.join("session.sqlite")).await)
}

impl Store {
    /// `id` under `root`, if it is a conversation of `home`. A link, and a
    /// session that fails a check, is passed over.
    async fn owned(
        &self,
        files: &dyn BotFiles,
        root: &Path,
        home: &Path,
        id: Uuid,
    ) -> Option<Owned> {
        let directory = root.join(id.to_string());
        if files.realpath(&directory).await.ok()? != directory {
            return None;
        }
        let path = directory.join("meta.json");
        let file = files.stat(&path).await.ok()?;
        let database = files.stat(&directory.join("session.sqlite")).await.ok()?;
        if file.kind != FileType::File || file.size > META_MAX || database.kind != FileType::File {
            return None;
        }
        let Some(meta) = known_meta(files, &path, id).await else {
            let mut warned = self.warned.lock().unwrap_or_else(PoisonError::into_inner);
            if warned.insert(id) {
                eprintln!("zuisd: Grok session {id}: meta.json is not of a known shape");
            }
            return None;
        };
        // Another home's session is ordinary.
        let [workspace] = meta.workspace_paths.as_slice() else {
            return None;
        };
        if files.realpath(workspace).await.ok()? != home {
            return None;
        }
        let written = file.modified;
        let updated = meta
            .updated_at_ms
            .map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
        Some(Owned {
            id,
            used: updated.map_or(written, |updated| updated.max(written)),
            last_activity: updated.unwrap_or(written),
            directory,
            meta,
        })
    }

    async fn find(&self, at: Where<'_>, id: &str) -> Option<Owned> {
        let id = Uuid::try_parse(id).ok()?;
        let home = at.files.realpath(at.home).await.ok()?;
        self.owned(at.files, &root(at).await?, &home, id).await
    }

    /// The bot's conversations that are not archived, the newest first.
    async fn all(&self, at: Where<'_>) -> Vec<Owned> {
        let Some(root) = root(at).await else {
            return Vec::new();
        };
        // A session names the real folder, so the home is compared as it is
        // on disk, not as it is reached (a link, as the macOS temp folder is).
        let Ok(home) = at.files.realpath(at.home).await else {
            return Vec::new();
        };
        let Ok(entries) = at.files.list(&root).await else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries {
            let Ok(id) = Uuid::try_parse(&entry.name) else {
                continue;
            };
            if let Some(session) = self.owned(at.files, &root, &home, id).await
                && !session.meta.is_archived
            {
                found.push(session);
            }
        }
        found.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.id.cmp(&b.id)));
        found
    }

    async fn newest(&self, at: Where<'_>) -> Option<String> {
        self.all(at).await.first().map(|s| s.id.to_string())
    }
}

fn time_name(at: OffsetDateTime) -> String {
    let (date, time) = (at.date(), at.time());
    let (hour, minute) = (time.hour(), time.minute());
    format!("{date} {hour:02}:{minute:02}")
}

/// What the kind offers the core: the store, asked without blocking.
#[derive(Default, Clone)]
pub(crate) struct Sessions {
    store: Arc<Store>,
}

#[async_trait]
impl SessionStore for Sessions {
    async fn exists(&self, at: Where<'_>, id: &str) -> bool {
        self.store.find(at, id).await.is_some()
    }

    async fn list(&self, at: Where<'_>) -> Vec<SessionSummary> {
        self.store
            .all(at)
            .await
            .into_iter()
            .take(LISTED)
            .map(|session| {
                let last_activity = OffsetDateTime::from(session.last_activity);
                let title = session.meta.title.filter(|title| !title.trim().is_empty());
                SessionSummary {
                    id: session.id.to_string(),
                    name: title.map_or_else(
                        || time_name(last_activity),
                        |title| title.chars().take(NAME_CHARS).collect(),
                    ),
                    last_activity,
                    is_active: false,
                }
            })
            .collect()
    }

    async fn transcript(
        &self,
        at: Where<'_>,
        id: &str,
        window: Window,
    ) -> Result<Transcript, CoreError> {
        let store = &self.store;
        let Some(session) = store.find(at, id).await else {
            // Nothing saved yet is not a fault; a store of an unknown shape is.
            return match root(at).await {
                Some(root) if broken(at.files, &root, id).await => Err(transcript::unreadable()),
                _ => Ok(Transcript::default()),
            };
        };
        let before = stamp(at.files, &session.directory).await;
        let cache = || store.read.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = cache()
            .iter()
            .find(|(id, stamp, _)| *id == session.id && Some(*stamp) == before)
            .map(|(_, _, transcript)| transcript.clone());
        if let Some(transcript) = kept {
            return Ok(transcript.window(window));
        }
        // SQLite opens a file of its own: where the files are not on this
        // machine, the bot's side reads it (@ref CORE-13).
        let Some(database) = at
            .files
            .local_path(&session.directory.join("session.sqlite"))
        else {
            return Err(transcript::unreadable());
        };
        let uuid = session.id;
        let read = blocking(move || transcript::read(&database, uuid)).await?;
        // One with gaps is read again, as is one that changed while it was read.
        if read.complete
            && let Some(before) = before
            && stamp(at.files, &session.directory).await == Some(before)
        {
            let mut cache = cache();
            cache.retain(|(id, ..)| *id != session.id);
            if cache.len() >= CACHED {
                cache.remove(0);
            }
            cache.push((session.id, before, read.transcript.clone()));
        }
        Ok(read.transcript.window(window))
    }

    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<Stamp> {
        stamp(at.files, &self.store.find(at, id).await?.directory).await
    }

    async fn current(
        &self,
        at: Where<'_>,
        _log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        // Grok makes the folder a moment after it starts, and not before the
        // folder is trusted. Until then another session must not take its place.
        let pending = match (stored, root(at).await) {
            (Some(id), Some(root)) => at.files.stat(&root.join(id)).await.is_err(),
            (Some(_), None) => true,
            (None, _) => false,
        };
        if pending {
            None
        } else {
            self.store.newest(at).await
        }
    }

    async fn resumable(
        &self,
        at: Where<'_>,
        _log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        if let Some(id) = stored
            && self.store.find(at, id).await.is_some()
        {
            return Some(id.to_owned());
        }
        self.store.newest(at).await
    }
}
