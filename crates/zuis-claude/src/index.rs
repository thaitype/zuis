//! Reading a transcript that only grows without reading it again (large-files
//! rules 1 to 7; the one exception, the first pass, is in `docs/large-files.md`).
//!
//! The first read of a transcript goes through it once, in chunks, and keeps
//! only where each turn starts. Later reads take the bytes added since. A
//! window of turns is read from where its first turn starts, so a request for
//! the newest turns reads the end of the file and nothing before it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde_json::Value;
use zuis_core::{Transcript, Window};

use crate::files::SessionFiles;
use crate::transcript::Parser;

/// The most read at once, so that memory does not follow the size of the file.
pub(crate) const CHUNK: usize = 1024 * 1024;
/// A record longer than this is passed over, and said.
pub(crate) const MAX_LINE: usize = 16 * 1024 * 1024;
/// The last bytes that were read before the offset, to see a replaced file.
const FINGERPRINT: usize = 64;
/// Indexes kept: one for each bot there may be, since a look at all of them in
/// turn must not read each file again. An index is a few bytes a turn.
const KEPT: usize = 256;
/// Answers kept for each, and the most turns of one that is kept: an answer of
/// the whole transcript is never held.
const ANSWERS: usize = 2;
const ANSWER_TURNS: usize = 200;

type Stamp = (u64, SystemTime);

/// Where a transcript is.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    config_dir: PathBuf,
    home: PathBuf,
    id: String,
}

/// The transcript's files as one reader sees them.
pub(crate) struct Source<'a> {
    pub(crate) files: &'a dyn SessionFiles,
    pub(crate) config_dir: &'a Path,
    pub(crate) home: &'a Path,
    pub(crate) id: &'a str,
}

impl Source<'_> {
    fn stamp(&self) -> io::Result<Stamp> {
        self.files
            .stamp(self.config_dir, self.home, self.id)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn read_at(&self, offset: u64, max: usize) -> io::Result<Vec<u8>> {
        let (dir, home, id) = (self.config_dir, self.home, self.id);
        self.files.read_at(dir, home, id, offset, max)
    }
}

/// Splits bytes into lines as they come, holding what is not a whole line.
#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
    /// Where `pending` starts in the file.
    start: u64,
    /// Inside a record that is too long: its bytes are dropped up to its end.
    skipping: bool,
}

impl Lines {
    /// Gives every whole line in `bytes` to `line`, with where it starts. The
    /// bytes of what is passed are given to `passed`, to keep the last of them.
    fn push(
        &mut self,
        bytes: &[u8],
        line: &mut impl FnMut(u64, &[u8]),
        passed: &mut impl FnMut(&[u8]),
    ) {
        self.pending.extend_from_slice(bytes);
        let mut from = 0;
        while let Some(at) = self.pending[from..].iter().position(|&b| b == b'\n') {
            let end = from + at;
            if self.skipping {
                self.skipping = false;
            } else {
                line(self.start + from as u64, &self.pending[from..end]);
            }
            from = end + 1;
        }
        passed(&self.pending[..from]);
        self.pending.drain(..from);
        self.start += from as u64;
        if self.pending.len() > MAX_LINE {
            passed(&self.pending);
            self.start += self.pending.len() as u64;
            self.pending.clear();
            self.skipping = true;
        }
    }

    /// At the end of the file: a last record without its newline counts once it
    /// is whole JSON, since a half-written one never is.
    fn finish(&mut self, line: &mut impl FnMut(u64, &[u8]), passed: &mut impl FnMut(&[u8])) {
        let whole = !self.skipping
            && !self.pending.is_empty()
            && serde_json::from_slice::<Value>(&self.pending).is_ok();
        if whole {
            line(self.start, &self.pending);
            passed(&self.pending);
            self.start += self.pending.len() as u64;
            self.pending.clear();
        }
    }
}

fn keep_last(tail: &mut Vec<u8>, bytes: &[u8]) {
    tail.extend_from_slice(bytes);
    if tail.len() > FINGERPRINT {
        tail.drain(..tail.len() - FINGERPRINT);
    }
}

/// What is known of one transcript.
#[derive(Default)]
struct Index {
    /// The size and time of the file when it was last looked at.
    stamp: Option<Stamp>,
    /// Up to where the file was read: the start of the first record not read.
    consumed: u64,
    /// The last bytes before `consumed`.
    fingerprint: Vec<u8>,
    lines: Lines,
    /// The first record of each turn starts here, in the order of the turns.
    starts: Vec<u64>,
    parser: Parser<'static>,
    answers: Vec<(Stamp, Window, Transcript)>,
    /// A record that was too long was passed over.
    cut: bool,
}

/// The first and last turn a window asks for: the same as
/// [`Transcript::window`] keeps.
fn bounds(total: usize, window: Window) -> (usize, usize) {
    if let Some(since) = window.since.filter(|since| *since <= total) {
        return (since, total);
    }
    match window.limit {
        Some(limit) => {
            let end = total.saturating_sub(window.offset);
            (end.saturating_sub(limit), end)
        }
        None => (0, total),
    }
}

impl Index {
    fn note(&mut self, at: u64, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        for _ in 0..self.parser.feed(&text) {
            self.starts.push(at);
        }
        // Only that there were turns matters from here on.
        self.parser.turns.forget();
    }

    /// Reads what was added since. `false` if the file is not the one that was
    /// read before: then nothing here is valid.
    fn advance(&mut self, source: &Source, stamp: Stamp) -> io::Result<bool> {
        let (size, _) = stamp;
        let back = self.fingerprint.len();
        let mut at = self.consumed - back as u64;
        let mut verify = back > 0;
        let mut lines = std::mem::take(&mut self.lines);
        // What was held of an unfinished record is read again from `consumed`.
        lines.pending.clear();
        lines.start = self.consumed;
        let mut tail = std::mem::take(&mut self.fingerprint);
        let mut found = Vec::new();
        while at < size {
            let want = CHUNK.min(usize::try_from(size - at).unwrap_or(CHUNK));
            let chunk = source.read_at(at, want)?;
            if chunk.is_empty() {
                // It became shorter: the next look sees that.
                break;
            }
            at += chunk.len() as u64;
            let mut bytes = &chunk[..];
            if verify {
                if bytes.len() < back || bytes[..back] != tail[..] {
                    return Ok(false);
                }
                bytes = &bytes[back..];
                verify = false;
            }
            let skipping = lines.skipping;
            lines.push(
                bytes,
                &mut |at, line| found.push((at, line.to_vec())),
                &mut |p| {
                    keep_last(&mut tail, p);
                },
            );
            self.cut |= lines.skipping && !skipping;
            for (at, line) in found.drain(..) {
                self.note(at, &line);
            }
        }
        if verify {
            // Nothing could be read where the old end was.
            return Ok(false);
        }
        lines.finish(&mut |at, line| found.push((at, line.to_vec())), &mut |p| {
            keep_last(&mut tail, p);
        });
        for (at, line) in found.drain(..) {
            self.note(at, &line);
        }
        self.consumed = lines.start;
        self.fingerprint = tail;
        self.lines = lines;
        self.stamp = Some(stamp);
        Ok(true)
    }

    /// Brings the index up to the file.
    fn sync(&mut self, source: &Source) -> io::Result<()> {
        let stamp = source.stamp()?;
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        self.answers.clear();
        if stamp.0 < self.consumed || !self.advance(source, stamp)? {
            *self = Self::default();
            if !self.advance(source, stamp)? {
                return Err(io::Error::other("the transcript changed while it was read"));
            }
        }
        Ok(())
    }

    fn transcript(&mut self, source: &Source, window: Window) -> io::Result<Transcript> {
        self.sync(source)?;
        let Some(stamp) = self.stamp else {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        };
        if let Some((_, _, answer)) = self
            .answers
            .iter()
            .find(|(at, kept, _)| *at == stamp && *kept == window)
        {
            return Ok(answer.clone());
        }
        let total = self.starts.len();
        let (start, end) = bounds(total, window);
        let mut transcript = Transcript {
            session_id: self.parser.session_id.clone(),
            turns: Vec::new(),
            total,
        };
        if start < end {
            // Turns made by one record start at the same place, and the record
            // makes them all.
            let at = self.starts[start];
            let first = self.starts.partition_point(|&s| s < at);
            let mut parser = Parser::from(first, self.parser.calls.map());
            let mut lines = Lines {
                start: at,
                ..Lines::default()
            };
            let mut pos = at;
            while pos < self.consumed {
                let want = CHUNK.min(usize::try_from(self.consumed - pos).unwrap_or(CHUNK));
                let chunk = source.read_at(pos, want)?;
                if chunk.is_empty() {
                    break;
                }
                pos += chunk.len() as u64;
                lines.push(
                    &chunk,
                    &mut |_, line| {
                        parser.feed(&String::from_utf8_lossy(line));
                    },
                    &mut |_| {},
                );
            }
            lines.finish(
                &mut |_, line| {
                    parser.feed(&String::from_utf8_lossy(line));
                },
                &mut |_| {},
            );
            let turns = parser.turns.into_kept();
            let skip = start - first;
            transcript.turns = turns.into_iter().skip(skip).take(end - start).collect();
        }
        if transcript.turns.len() <= ANSWER_TURNS {
            self.answers.retain(|(at, ..)| *at == stamp);
            self.answers.truncate(ANSWERS - 1);
            self.answers.insert(0, (stamp, window, transcript.clone()));
        }
        Ok(transcript)
    }
}

/// The transcripts that were read lately.
#[derive(Default)]
pub(crate) struct Indexes {
    kept: Mutex<Vec<(Key, Arc<Mutex<Index>>)>>,
}

impl Indexes {
    fn of(&self, key: &Key) -> Arc<Mutex<Index>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = kept.iter().position(|(k, _)| k == key) {
            let found = kept.remove(at);
            let index = found.1.clone();
            kept.insert(0, found);
            return index;
        }
        let index = Arc::new(Mutex::new(Index::default()));
        kept.insert(0, (key.clone(), index.clone()));
        kept.truncate(KEPT);
        index
    }

    /// The window of the transcript, reading only what is new and what the window
    /// holds.
    pub(crate) fn transcript(&self, source: &Source, window: Window) -> io::Result<Transcript> {
        let key = Key {
            config_dir: source.config_dir.to_owned(),
            home: source.home.to_owned(),
            id: source.id.to_owned(),
        };
        let index = self.of(&key);
        let mut index = index.lock().unwrap_or_else(PoisonError::into_inner);
        let transcript = index.transcript(source, window)?;
        if std::mem::take(&mut index.cut) {
            eprintln!(
                "zuisd: a record of a Claude Code transcript is over {MAX_LINE} bytes and was left out"
            );
        }
        Ok(transcript)
    }
}
