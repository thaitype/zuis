//! What Claude Code's files say about a bot: which conversations there are,
//! which one it is in, and what was said in it.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use async_trait::async_trait;
use zuis_core::terminal::{HookLog, SessionStore, Where, blocking, try_blocking};
use zuis_core::{CoreError, ErrorCode, SessionSummary, Transcript, Window};

use crate::files::SessionFiles;
use crate::hook::Tails;
use crate::index::{Indexes, Source};
use crate::transcript::{cleared_from, first_prompt, parse_transcript, reported_ids, session_uuid};

/// How many sessions a list holds, the newest first.
const MAX_SESSIONS: usize = 100;
const MAX_NAME: usize = 80;

/// The reads of one store; they block, so [`Sessions`] runs them off the caller's thread.
pub(crate) struct Store {
    pub(crate) files: Arc<dyn SessionFiles>,
    indexes: Indexes,
    tails: Tails,
    heads: Heads,
}

/// What the kind offers the core: the store, asked without blocking.
#[derive(Clone)]
pub(crate) struct Sessions {
    pub(crate) store: Arc<Store>,
}

impl Sessions {
    pub(crate) fn new(files: Arc<dyn SessionFiles>) -> Self {
        Self {
            store: Arc::new(Store {
                files,
                indexes: Indexes::default(),
                tails: Tails::default(),
                heads: Heads::default(),
            }),
        }
    }

    pub(crate) fn files(&self) -> &Arc<dyn SessionFiles> {
        &self.store.files
    }
}

/// What the start of a session says, which is all a list needs of it.
#[derive(Clone)]
struct Head {
    /// What the person first said, in one line, cut short.
    name: String,
    /// The sessions it says `/clear` made it from.
    parents: Vec<String>,
}

type HeadKey = (PathBuf, PathBuf, String);
/// The size of a file and when it last changed.
type Stamp = (u64, SystemTime);

/// The heads read, by size and time of change of the session: a list of 100
/// sessions reads the start of each one once, not once for each look.
#[derive(Default)]
struct Heads(Mutex<HashMap<HeadKey, (Stamp, Head)>>);

/// The most heads kept.
const MAX_HEADS: usize = 1024;

impl Store {
    fn head(&self, config_dir: &Path, home: &Path, id: &str) -> Head {
        let stamp = self.files.stamp(config_dir, home, id);
        let key = (config_dir.to_owned(), home.to_owned(), id.to_owned());
        let kept = || self.heads.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stamp) = stamp
            && let Some((at, head)) = kept().get(&key)
            && *at == stamp
        {
            return head.clone();
        }
        let text = self.files.head(config_dir, home, id).unwrap_or_default();
        let name = first_prompt(&text).unwrap_or_default();
        let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let head = Head {
            name: line.chars().take(MAX_NAME).collect(),
            parents: cleared_from(&text),
        };
        if let Some(stamp) = stamp {
            let mut kept = kept();
            if kept.len() >= MAX_HEADS {
                kept.clear();
            }
            kept.insert(key, (stamp, head.clone()));
        }
        head
    }

    /// Where `/clear` led from the stored conversation, by the files alone.
    fn cleared_to(&self, config_dir: &Path, home: &Path, stored: &str) -> Option<String> {
        let mut current = stored.to_owned();
        let mut files = self.files.list(config_dir, home);
        let since = files.iter().find(|(id, _)| *id == current)?.1;
        // Only what was written since can have come after it.
        files.retain(|(id, at)| *at >= since && session_uuid(id).is_some());
        files.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        let mut parents: Vec<(String, Vec<String>)> = files
            .into_iter()
            .filter(|(id, _)| *id != current)
            .map(|(id, _)| {
                let head = self.head(config_dir, home, &id);
                (id, head.parents)
            })
            .collect();
        // Each file is taken once, so this ends.
        while let Some(next) = parents.iter().position(|(_, p)| p.contains(&current)) {
            current = parents.remove(next).0;
        }
        Some(current)
    }
}

impl Store {
    fn exists(&self, at: Where, id: &str) -> bool {
        at.config_dir
            .is_some_and(|dir| self.files.exists(dir, at.home, id))
    }

    fn list(&self, at: Where) -> Vec<SessionSummary> {
        let Some(config_dir) = at.config_dir else {
            return Vec::new();
        };
        let mut found = self.files.list(config_dir, at.home);
        found.retain(|(id, _)| session_uuid(id).is_some());
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        found.truncate(MAX_SESSIONS);
        found
            .into_iter()
            .map(|(id, last_activity)| SessionSummary {
                name: self.head(config_dir, at.home, &id).name,
                id,
                last_activity,
                is_active: false,
            })
            .collect()
    }

    /// A conversation not saved yet has no turns.
    fn transcript(&self, at: Where, id: &str, window: Window) -> Result<Transcript, CoreError> {
        // A file on a disk is read in parts, and only the new ones the next time.
        if let Some(dir) = at.config_dir
            && self.files.stamp(dir, at.home, id).is_some()
        {
            let source = Source {
                files: &*self.files,
                config_dir: dir,
                home: at.home,
                id,
            };
            return match self.indexes.transcript(&source, window) {
                Ok(transcript) => Ok(transcript),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    Ok(parse_transcript("").window(window))
                }
                Err(_) => Err(CoreError::new(
                    ErrorCode::TranscriptUnreadable,
                    "Claude Code's session file cannot be read",
                )),
            };
        }
        let raw = match at.config_dir {
            Some(dir) => match self.files.read(dir, at.home, id) {
                Some(raw) => raw,
                None if self.files.present(dir, at.home, id) => {
                    return Err(CoreError::new(
                        ErrorCode::TranscriptUnreadable,
                        "Claude Code's session file cannot be read",
                    ));
                }
                None => String::new(),
            },
            None => String::new(),
        };
        Ok(parse_transcript(&raw).window(window))
    }

    fn stamp(&self, at: Where, id: &str) -> Option<(u64, SystemTime)> {
        self.files.stamp(at.config_dir?, at.home, id)
    }

    fn current(&self, at: Where, log: Option<&str>, stored: Option<&str>) -> Option<String> {
        match reported_ids(log.unwrap_or_default()).pop() {
            Some(last) => Some(last),
            // No hook has spoken: follow what Claude Code notes about `/clear`.
            None => self.cleared_to(at.config_dir?, at.home, stored?),
        }
    }

    /// Claude Code writes a file only once something was said, and cannot
    /// resume one without it.
    fn resumable(&self, at: Where, log: Option<&str>, stored: Option<&str>) -> Option<String> {
        let told = reported_ids(log.unwrap_or_default());
        let mut ids = told.into_iter().rev().chain(stored.map(str::to_owned));
        ids.find(|id| at.config_dir.is_none() || self.exists(at, id))
    }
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
        try_blocking(move || store.transcript(at.as_where(), &id, window)).await
    }

    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<(u64, SystemTime)> {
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

    fn hook_log(&self) -> Option<&dyn HookLog> {
        Some(self)
    }
}

#[async_trait]
impl HookLog for Sessions {
    fn path(&self, label: &str) -> Option<PathBuf> {
        self.store.files.log_path(label)
    }

    async fn clear(&self, label: &str) -> std::io::Result<()> {
        let (store, label) = (self.store.clone(), label.to_owned());
        blocking(move || {
            store.tails.forget(&label);
            store.files.clear_log(&label)
        })
        .await
    }

    async fn read(&self, label: &str) -> Option<String> {
        let (store, label) = (self.store.clone(), label.to_owned());
        blocking(move || store.tails.read(&*store.files, &label)).await
    }

    async fn remove(&self, label: &str) {
        let (store, label) = (self.store.clone(), label.to_owned());
        blocking(move || {
            store.tails.forget(&label);
            store.files.remove_log(&label);
        })
        .await;
    }
}
