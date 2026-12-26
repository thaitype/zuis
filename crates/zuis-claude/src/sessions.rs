//! What Claude Code's files say about a bot: which conversations there are,
//! which one it is in, and what was said in it. Read through the bot's
//! [`BotFiles`](zuis_core::files::BotFiles), so that it is the same where the bot
//! runs far from the node.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use async_trait::async_trait;
use zuis_core::files::{BotFiles, FilesError};
use zuis_core::terminal::{HookLog, SessionStore, Where};
use zuis_core::{CoreError, ErrorCode, SessionSummary, Transcript, Window};

use crate::files::{self, Seen, Stamp, seen};
use crate::hook::Tails;
use crate::index::{Indexes, Source};
use crate::transcript::{cleared_from, first_prompt, parse_transcript, reported_ids, session_uuid};

/// How many sessions a list holds, the newest first.
const MAX_SESSIONS: usize = 100;
const MAX_NAME: usize = 80;

/// What is kept between looks at the files of the bots.
pub(crate) struct Store {
    /// Where the hook logs of the bots are.
    logs: PathBuf,
    indexes: Indexes,
    tails: Tails,
    heads: Heads,
}

/// What the kind offers the core.
#[derive(Clone)]
pub(crate) struct Sessions {
    store: Arc<Store>,
}

impl Sessions {
    pub(crate) fn new(logs: PathBuf) -> Self {
        Self {
            store: Arc::new(Store {
                logs,
                indexes: Indexes::default(),
                tails: Tails::default(),
                heads: Heads::default(),
            }),
        }
    }

    pub(crate) fn log_path(&self, label: &str) -> PathBuf {
        self.store.logs.join(format!("{label}.jsonl"))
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

type HeadKey = PathBuf;

/// The heads read, by size and time of change of the session: a list of 100
/// sessions reads the start of each one once, not once for each look.
#[derive(Default)]
struct Heads(Mutex<HashMap<HeadKey, (Stamp, Head)>>);

/// The most heads kept.
const MAX_HEADS: usize = 1024;

impl Store {
    async fn head(&self, files: &dyn BotFiles, path: &Path) -> Head {
        let stamp = match seen(files, path).await {
            Seen::File(stamp) => Some(stamp),
            _ => None,
        };
        let kept = || self.heads.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stamp) = stamp
            && let Some((at, head)) = kept().get(path)
            && *at == stamp
        {
            return head.clone();
        }
        let text = files::head(files, path).await.unwrap_or_default();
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
            kept.insert(path.to_owned(), (stamp, head.clone()));
        }
        head
    }

    /// Where `/clear` led from the stored conversation, by the files alone.
    async fn cleared_to(&self, at: Where<'_>, config_dir: &Path, stored: &str) -> Option<String> {
        let mut current = stored.to_owned();
        let mut found = files::list(at.files, config_dir, at.home).await;
        let since = found.iter().find(|(id, _)| *id == current)?.1;
        // Only what was written since can have come after it.
        found.retain(|(id, at)| *at >= since && session_uuid(id).is_some());
        found.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        let mut parents: Vec<(String, Vec<String>)> = Vec::new();
        for (id, _) in found.into_iter().filter(|(id, _)| *id != current) {
            let path = files::transcript(at.files, config_dir, at.home, &id).await?;
            parents.push((id, self.head(at.files, &path).await.parents));
        }
        // Each file is taken once, so this ends.
        while let Some(next) = parents.iter().position(|(_, p)| p.contains(&current)) {
            current = parents.remove(next).0;
        }
        Some(current)
    }

    async fn exists(&self, at: Where<'_>, id: &str) -> bool {
        let Some(dir) = at.config_dir else {
            return false;
        };
        match files::transcript(at.files, dir, at.home, id).await {
            Some(path) => matches!(seen(at.files, &path).await, Seen::File(_)),
            None => false,
        }
    }

    async fn list(&self, at: Where<'_>) -> Vec<SessionSummary> {
        let Some(config_dir) = at.config_dir else {
            return Vec::new();
        };
        let mut found = files::list(at.files, config_dir, at.home).await;
        found.retain(|(id, _)| session_uuid(id).is_some());
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        found.truncate(MAX_SESSIONS);
        let mut out = Vec::with_capacity(found.len());
        for (id, last_activity) in found {
            let name = match files::transcript(at.files, config_dir, at.home, &id).await {
                Some(path) => self.head(at.files, &path).await.name,
                None => String::new(),
            };
            out.push(SessionSummary {
                name,
                id,
                last_activity,
                is_active: false,
            });
        }
        out
    }

    /// A conversation not saved yet has no turns.
    async fn transcript(
        &self,
        at: Where<'_>,
        id: &str,
        window: Window,
    ) -> Result<Transcript, CoreError> {
        let unreadable = || {
            CoreError::new(
                ErrorCode::TranscriptUnreadable,
                "Claude Code's session file cannot be read",
            )
        };
        let Some(dir) = at.config_dir else {
            return Ok(parse_transcript("").window(window));
        };
        let Some(path) = files::transcript(at.files, dir, at.home, id).await else {
            return Ok(parse_transcript("").window(window));
        };
        match seen(at.files, &path).await {
            Seen::Missing => return Ok(parse_transcript("").window(window)),
            // Something is there that zuis cannot read.
            Seen::Other => return Err(unreadable()),
            Seen::File(_) => {}
        }
        let source = Source {
            files: at.files,
            path: &path,
        };
        match self.indexes.transcript(&source, window).await {
            Ok(transcript) => Ok(transcript),
            Err(FilesError::NotFound) => Ok(parse_transcript("").window(window)),
            Err(_) => Err(unreadable()),
        }
    }

    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<Stamp> {
        let path = files::transcript(at.files, at.config_dir?, at.home, id).await?;
        match seen(at.files, &path).await {
            Seen::File(stamp) => Some(stamp),
            _ => None,
        }
    }

    async fn current(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        match reported_ids(log.unwrap_or_default()).pop() {
            Some(last) => Some(last),
            // No hook has spoken: follow what Claude Code notes about `/clear`.
            None => self.cleared_to(at, at.config_dir?, stored?).await,
        }
    }

    /// Claude Code writes a file only once something was said, and cannot
    /// resume one without it.
    async fn resumable(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        let told = reported_ids(log.unwrap_or_default());
        let ids = told.into_iter().rev().chain(stored.map(str::to_owned));
        for id in ids {
            if at.config_dir.is_none() || self.exists(at, &id).await {
                return Some(id);
            }
        }
        None
    }
}

#[async_trait]
impl SessionStore for Sessions {
    async fn exists(&self, at: Where<'_>, id: &str) -> bool {
        self.store.exists(at, id).await
    }

    async fn list(&self, at: Where<'_>) -> Vec<SessionSummary> {
        self.store.list(at).await
    }

    async fn transcript(
        &self,
        at: Where<'_>,
        id: &str,
        window: Window,
    ) -> Result<Transcript, CoreError> {
        self.store.transcript(at, id, window).await
    }

    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<(u64, SystemTime)> {
        self.store.stamp(at, id).await
    }

    async fn current(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        self.store.current(at, log, stored).await
    }

    async fn resumable(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        self.store.resumable(at, log, stored).await
    }

    fn hook_log(&self) -> Option<&dyn HookLog> {
        Some(self)
    }
}

#[async_trait]
impl HookLog for Sessions {
    fn path(&self, label: &str) -> Option<PathBuf> {
        Some(self.log_path(label))
    }

    async fn clear(&self, files: &dyn BotFiles, label: &str) -> Result<(), FilesError> {
        self.store.tails.forget(label);
        files.clear_hook_log(&self.log_path(label)).await
    }

    async fn read(&self, files: &dyn BotFiles, label: &str) -> Option<String> {
        self.store
            .tails
            .read(files, label, &self.log_path(label))
            .await
    }

    /// Only what is kept here: the file goes with the bot, which is the
    /// runtime's to do.
    async fn remove(&self, label: &str) {
        self.store.tails.forget(label);
    }
}
