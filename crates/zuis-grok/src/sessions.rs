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

fn root(at: Where) -> Option<PathBuf> {
    at.config_dir?
        .join("agent-host/sessions")
        .canonicalize()
        .ok()
}

fn stamp(directory: &Path) -> Option<Stamp> {
    WRITTEN
        .iter()
        .filter_map(|name| directory.join(name).symlink_metadata().ok())
        .filter_map(|meta| Some((meta.len(), meta.modified().ok()?)))
        .reduce(|(size, at), (len, modified)| (size + len, at.max(modified)))
}

/// The session's `meta.json` if it is of the shape zuis knows.
fn known_meta(path: &Path, id: Uuid) -> Option<Meta> {
    let file = path.symlink_metadata().ok()?;
    if !file.is_file() || file.len() > META_MAX {
        return None;
    }
    let meta: Meta = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (meta.schema_version == 1 && Uuid::try_parse(&meta.session_id).ok() == Some(id)).then_some(meta)
}

/// The session is there, and what says whose it is cannot be read, or its
/// database is gone.
fn broken(root: &Path, id: &str) -> bool {
    let Ok(id) = Uuid::try_parse(id) else {
        return false;
    };
    let directory = root.join(id.to_string());
    let meta = directory.join("meta.json");
    // Grok writes `meta.json` a moment after it makes the folder.
    meta.symlink_metadata().is_ok()
        && (known_meta(&meta, id).is_none() || !directory.join("session.sqlite").is_file())
}

impl Store {
    /// `id` under `root`, if it is a conversation of `home`. A link, and a
    /// session that fails a check, is passed over.
    fn owned(&self, root: &Path, home: &Path, id: Uuid) -> Option<Owned> {
        let directory = root.join(id.to_string());
        if directory.canonicalize().ok()? != directory {
            return None;
        }
        let path = directory.join("meta.json");
        let file = path.symlink_metadata().ok()?;
        let database = directory.join("session.sqlite").symlink_metadata().ok()?;
        if !file.is_file() || file.len() > META_MAX || !database.is_file() {
            return None;
        }
        let Some(meta) = known_meta(&path, id) else {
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
        if workspace.canonicalize().ok()? != home {
            return None;
        }
        let written = file.modified().ok()?;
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

    fn find(&self, at: Where, id: &str) -> Option<Owned> {
        let home = at.home.canonicalize().ok()?;
        self.owned(&root(at)?, &home, Uuid::try_parse(id).ok()?)
    }

    /// The bot's conversations that are not archived, the newest first.
    fn all(&self, at: Where) -> Vec<Owned> {
        let (Some(root), Ok(home)) = (root(at), at.home.canonicalize()) else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(&root) else {
            return Vec::new();
        };
        let mut found: Vec<_> = entries
            .flatten()
            .filter_map(|entry| Uuid::try_parse(entry.file_name().to_str()?).ok())
            .filter_map(|id| self.owned(&root, &home, id))
            .filter(|session| !session.meta.is_archived)
            .collect();
        found.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.id.cmp(&b.id)));
        found
    }

    fn newest(&self, at: Where) -> Option<String> {
        self.all(at).first().map(|s| s.id.to_string())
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
        let (store, at, id) = (self.store.clone(), at.to_owned(), id.to_owned());
        blocking(move || store.exists(at.as_where(), &id)).await
    }

    async fn list(&self, at: Where<'_>) -> Vec<SessionSummary> {
        let (store, at) = (self.store.clone(), at.to_owned());
        blocking(move || store.list(at.as_where())).await
    }

    async fn transcript(
        &self,
        at: Where<'_>,
        id: &str,
        window: Window,
    ) -> Result<Transcript, CoreError> {
        let (store, at, id) = (self.store.clone(), at.to_owned(), id.to_owned());
        blocking(move || store.transcript(at.as_where(), &id, window)).await
    }

    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<Stamp> {
        let (store, at, id) = (self.store.clone(), at.to_owned(), id.to_owned());
        blocking(move || store.stamp(at.as_where(), &id)).await
    }

    async fn current(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        let (store, at) = (self.store.clone(), at.to_owned());
        let (log, stored) = (log.map(str::to_owned), stored.map(str::to_owned));
        blocking(move || store.current(at.as_where(), log.as_deref(), stored.as_deref())).await
    }

    async fn resumable(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        let (store, at) = (self.store.clone(), at.to_owned());
        let (log, stored) = (log.map(str::to_owned), stored.map(str::to_owned));
        blocking(move || store.resumable(at.as_where(), log.as_deref(), stored.as_deref())).await
    }
}

impl Store {
    fn exists(&self, at: Where, id: &str) -> bool {
        self.find(at, id).is_some()
    }

    fn list(&self, at: Where) -> Vec<SessionSummary> {
        self.all(at)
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

    fn transcript(&self, at: Where, id: &str, window: Window) -> Result<Transcript, CoreError> {
        let Some(session) = self.find(at, id) else {
            // Nothing saved yet is not a fault; a store of an unknown shape is.
            return match root(at) {
                Some(root) if broken(&root, id) => Err(transcript::unreadable()),
                _ => Ok(Transcript::default()),
            };
        };
        let before = stamp(&session.directory);
        let cache = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = cache()
            .iter()
            .find(|(id, stamp, _)| *id == session.id && Some(*stamp) == before)
            .map(|(_, _, transcript)| transcript.clone());
        if let Some(transcript) = kept {
            return Ok(transcript.window(window));
        }
        let read = transcript::read(&session.directory.join("session.sqlite"), session.id)?;
        // One with gaps is read again, as is one that changed while it was read.
        if read.complete
            && let Some(before) = before
            && stamp(&session.directory) == Some(before)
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

    fn stamp(&self, at: Where, id: &str) -> Option<Stamp> {
        stamp(&self.find(at, id)?.directory)
    }

    fn current(&self, at: Where, _log: Option<&str>, stored: Option<&str>) -> Option<String> {
        // Grok makes the folder a moment after it starts, and not before the
        // folder is trusted. Until then another session must not take its place.
        let pending = stored.is_some_and(|id| root(at).is_none_or(|root| !root.join(id).exists()));
        if pending { None } else { self.newest(at) }
    }

    fn resumable(&self, at: Where, _log: Option<&str>, stored: Option<&str>) -> Option<String> {
        stored
            .filter(|id| self.exists(at, id))
            .map(str::to_owned)
            .or_else(|| self.newest(at))
    }
}
