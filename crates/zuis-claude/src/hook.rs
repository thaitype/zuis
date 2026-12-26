//! The hook log, read as it grows: the newest 64 KiB the first time, then only
//! the bytes added since (large-files rule 4).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use tokio::sync::Mutex as AsyncMutex;
use zuis_core::files::BotFiles;

use crate::files::{MAX_LOG, Seen, seen};

/// The last bytes read, to see a file that was replaced.
const FINGERPRINT: usize = 64;

#[derive(Default)]
struct Tail {
    stamp: Option<(u64, SystemTime)>,
    /// How much of the file was read.
    offset: u64,
    /// The last bytes before `offset`.
    fingerprint: Vec<u8>,
    /// The last whole lines, at most [`MAX_LOG`] bytes.
    text: String,
    /// What follows the last newline: the writer has not finished it.
    open: Vec<u8>,
}

impl Tail {
    fn add(&mut self, bytes: &[u8]) {
        self.offset += bytes.len() as u64;
        self.fingerprint.extend_from_slice(bytes);
        let excess = self.fingerprint.len().saturating_sub(FINGERPRINT);
        self.fingerprint.drain(..excess);
        let mut all = std::mem::take(&mut self.open);
        all.extend_from_slice(bytes);
        let whole = all.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.text.push_str(&String::from_utf8_lossy(&all[..whole]));
        if self.text.len() > MAX_LOG as usize {
            let excess = self.text.len() - MAX_LOG as usize;
            let line = self.text[excess..].find('\n');
            let at = line.map_or(self.text.len(), |i| excess + i + 1);
            self.text.drain(..at);
        }
        self.open = all[whole..].to_vec();
    }

    /// Reads what was added since. `false` if the file is not the one read
    /// before, or grew by more than a restart would read.
    async fn advance(&mut self, files: &dyn BotFiles, path: &Path, size: u64) -> bool {
        let back = self.fingerprint.len();
        if size < self.offset || size - self.offset > MAX_LOG {
            return false;
        }
        let from = self.offset - back as u64;
        let Ok(want) = usize::try_from(size - from) else {
            return false;
        };
        let Ok(bytes) = files.read(path, from, want as u64).await else {
            return false;
        };
        if bytes.len() < back || bytes[..back] != self.fingerprint[..] {
            return false;
        }
        self.add(&bytes[back..]);
        true
    }

    /// Starts again with the newest [`MAX_LOG`] bytes, from the start of a line.
    async fn restart(&mut self, files: &dyn BotFiles, path: &Path, size: u64) -> bool {
        *self = Self::default();
        let from = size.saturating_sub(MAX_LOG);
        let Ok(want) = usize::try_from(size - from) else {
            return false;
        };
        let Ok(bytes) = files.read(path, from, want as u64).await else {
            return false;
        };
        self.offset = from;
        // It starts inside a line, and perhaps inside a character.
        let skip = if from == 0 {
            0
        } else {
            let line = bytes.iter().position(|&b| b == b'\n');
            line.map_or(bytes.len(), |i| i + 1)
        };
        self.offset += skip as u64;
        // The fingerprint is of what was read, kept or not.
        let kept = &bytes[skip..];
        self.add(kept);
        true
    }

    fn text(&self) -> String {
        format!("{}{}", self.text, String::from_utf8_lossy(&self.open))
    }
}

/// The tails of the hook logs of the bots.
#[derive(Default)]
pub(crate) struct Tails(Mutex<HashMap<String, Arc<AsyncMutex<Tail>>>>);

impl Tails {
    /// The newest of the log: all of it if it is under 64 KiB.
    pub(crate) async fn read(
        &self,
        files: &dyn BotFiles,
        label: &str,
        path: &Path,
    ) -> Option<String> {
        let Seen::File(stamp) = seen(files, path).await else {
            // No log, or something that is not one.
            self.forget(label);
            return None;
        };
        let tail = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(label.to_owned())
            .or_default()
            .clone();
        let mut tail = tail.lock().await;
        if tail.stamp != Some(stamp) {
            if !tail.advance(files, path, stamp.0).await
                && !tail.restart(files, path, stamp.0).await
            {
                drop(tail);
                self.forget(label);
                return None;
            }
            tail.stamp = Some(stamp);
        }
        Some(tail.text())
    }

    pub(crate) fn forget(&self, label: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(label);
    }
}
