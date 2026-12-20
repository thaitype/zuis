//! What Claude Code's files say about a bot: which conversations there are,
//! which one it is in, and what was said in it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use zuis_core::terminal::{HookLog, SessionStore, Where};
use zuis_core::{CoreError, ErrorCode, SessionSummary, Transcript, Window};

use crate::files::SessionFiles;
use crate::transcript::{cleared_from, first_prompt, parse_transcript, reported_ids, session_uuid};

/// How many sessions a list holds, the newest first.
const MAX_SESSIONS: usize = 100;
const MAX_NAME: usize = 80;

pub(crate) struct Store {
    pub(crate) files: Arc<dyn SessionFiles>,
}

impl Store {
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
                let head = self.files.head(config_dir, home, &id);
                (id, cleared_from(&head.unwrap_or_default()))
            })
            .collect();
        // Each file is taken once, so this ends.
        while let Some(next) = parents.iter().position(|(_, p)| p.contains(&current)) {
            current = parents.remove(next).0;
        }
        Some(current)
    }
}

impl SessionStore for Store {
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
            .map(|(id, last_activity)| {
                let head = self
                    .files
                    .head(config_dir, at.home, &id)
                    .unwrap_or_default();
                let name = first_prompt(&head).unwrap_or_default();
                let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
                SessionSummary {
                    name: line.chars().take(MAX_NAME).collect(),
                    id,
                    last_activity,
                    is_active: false,
                }
            })
            .collect()
    }

    /// A conversation not saved yet has no turns.
    fn transcript(&self, at: Where, id: &str, window: Window) -> Result<Transcript, CoreError> {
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

    fn hook_log(&self) -> Option<&dyn HookLog> {
        Some(self)
    }
}

impl HookLog for Store {
    fn path(&self, label: &str) -> Option<PathBuf> {
        self.files.log_path(label)
    }

    fn clear(&self, label: &str) -> std::io::Result<()> {
        self.files.clear_log(label)
    }

    fn read(&self, label: &str) -> Option<String> {
        self.files.log(label)
    }

    fn remove(&self, label: &str) {
        self.files.remove_log(label);
    }
}
