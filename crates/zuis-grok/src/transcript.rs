//! Reads a conversation out of `session.sqlite`.
//!
//! A manifest names the root of a graph of blobs, each kept under the SHA-256 of
//! its bytes. The root lists the model messages, which hold what a tool was asked
//! and answered, and the turns, which hold the order. What cannot be read leaves
//! a mark in its place; only a store that is not this session is an error.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode as SqliteCode, OpenFlags, OptionalExtension};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;
use zuis_core::{CoreError, ErrorCode, ToolCall, Transcript, Turn, TurnRole};

use crate::wire::{Message, varint};

const GAP: &str = "⚠ zuis could not read one item here";

pub(crate) struct Read {
    pub(crate) transcript: Transcript,
    /// Nothing was left out or marked.
    pub(crate) complete: bool,
}

pub(crate) fn unreadable() -> CoreError {
    CoreError::new(
        ErrorCode::TranscriptUnreadable,
        "unsupported Grok session format",
    )
}

fn database(error: rusqlite::Error) -> CoreError {
    match error.sqlite_error_code() {
        Some(SqliteCode::DatabaseBusy | SqliteCode::DatabaseLocked) => {
            CoreError::new(ErrorCode::BotBusy, "Grok's session is busy; try again")
        }
        _ => unreadable(),
    }
}

/// Once per process for each, so that a poll does not fill the log.
fn warn_once(what: String) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if !said.contains(&what) {
        eprintln!("zuisd: Grok session: {what}");
        said.insert(what);
    }
}

struct Blobs<'db> {
    query: rusqlite::Statement<'db>,
    complete: bool,
}

impl Blobs<'_> {
    /// A blob that is not what its key says counts as missing.
    fn hex(&mut self, hex: &str) -> Result<Option<Vec<u8>>, CoreError> {
        let bytes: Option<Vec<u8>> = self
            .query
            .query_row([format!("agentKv:blob:{hex}")], |row| row.get(0))
            .optional()
            .map_err(database)?;
        Ok(bytes.filter(|bytes| format!("{:x}", Sha256::digest(bytes)) == hex))
    }

    fn get(&mut self, reference: &[u8]) -> Result<Option<Vec<u8>>, CoreError> {
        let hex: String = reference.iter().map(|byte| format!("{byte:02x}")).collect();
        self.hex(&hex)
    }

    fn gap(&mut self, what: &str) {
        self.complete = false;
        warn_once(format!("{what} cannot be read"));
    }

    /// The fields zuis knows of one shape. Others are skipped.
    fn known(&mut self, shape: &str, message: &Message, fields: &[u32]) {
        for (number, _) in message.fields() {
            if !fields.contains(&number) {
                warn_once(format!("unknown field {number} in {shape}"));
            }
        }
    }
}

#[derive(Default)]
struct Tools {
    calls: HashMap<String, (String, Json)>,
    results: HashMap<String, String>,
}

impl Tools {
    fn load(&mut self, message: &[u8]) -> Option<()> {
        let message: Json = serde_json::from_slice(message).ok()?;
        // A plain text has no tool in it.
        let Some(parts) = message.get("content")?.as_array() else {
            return Some(());
        };
        for part in parts {
            let kind = part.get("type").and_then(Json::as_str);
            let id = part.get("toolCallId").and_then(Json::as_str);
            match (kind, id) {
                (Some("tool-call"), Some(id)) => {
                    let name = part.get("toolName")?.as_str()?.to_owned();
                    let input = part.get("args").cloned().unwrap_or(Json::Null);
                    self.calls.insert(id.to_owned(), (name, input));
                }
                (Some("tool-result"), Some(id)) => {
                    let result = part.get("result")?;
                    let result = result
                        .as_str()
                        .map_or_else(|| result.to_string(), str::to_owned);
                    self.results.insert(id.to_owned(), result);
                }
                _ => {}
            }
        }
        Some(())
    }
}

/// A shell command that failed says so in the first line of its result.
fn failed(result: &str) -> bool {
    let status = result
        .strip_prefix("exit: ")
        .and_then(|rest| rest.split_whitespace().next());
    result.starts_with("Error: ") || status.is_some_and(|status| status != "0")
}

fn timestamp(message: &Message, field: u32) -> Option<String> {
    let nanos = i128::from(message.number(field)?) * 1_000_000;
    OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .ok()?
        .format(&Rfc3339)
        .ok()
}

fn agent(text: Option<String>, at: Option<String>) -> Turn {
    Turn::new(TurnRole::Agent, at, text)
}

struct Walk<'db> {
    blobs: Blobs<'db>,
    tools: Tools,
    turns: Vec<Turn>,
    /// Where each compaction's summary goes.
    compactions: Vec<usize>,
}

impl Walk<'_> {
    fn gap(&mut self, what: &str) {
        self.blobs.gap(what);
        self.turns.push(agent(Some(GAP.into()), None));
    }

    fn turn(&mut self, reference: &[u8], last: bool) -> Result<(), CoreError> {
        let wrapper = self.blobs.get(reference)?;
        let turn = wrapper
            .as_deref()
            .and_then(Message::read)
            .and_then(|wrapper| wrapper.bytes(1))
            .and_then(Message::read);
        let Some(turn) = turn else {
            self.gap("a turn");
            return Ok(());
        };
        self.blobs
            .known("a turn", &turn, &[1, 2, 3, 5, 8, 9, 10, 17, 1000, 1001]);
        let prompt = match turn.bytes(1) {
            Some(reference) => self.blobs.get(reference)?,
            None => None,
        };
        match prompt.as_deref().and_then(Message::read) {
            Some(prompt) => match prompt.text(1) {
                Some(text) => self.turns.push(Turn::new(
                    TurnRole::Human,
                    timestamp(&prompt, 25),
                    Some(text.to_owned()),
                )),
                None => self.gap("a prompt"),
            },
            None => self.gap("a prompt"),
        }
        let ended = turn.has(17);
        let mut thinking: Vec<String> = Vec::new();
        for reference in turn.all(2) {
            let action = self.blobs.get(reference)?;
            let action = action.as_deref().and_then(Message::read);
            // One of: 1 a text, 2 a tool, 3 reasoning.
            let kind = action.as_ref().and_then(|action| {
                [1, 2, 3]
                    .into_iter()
                    .find_map(|n| Some((n, Message::read(action.bytes(n)?)?)))
            });
            let mut entry = match kind {
                Some((1, text)) => agent(text.text(1).map(str::to_owned), timestamp(&text, 2)),
                Some((3, text)) => {
                    thinking.extend(text.text(1).map(str::to_owned));
                    continue;
                }
                Some((_, tool)) => {
                    let at = timestamp(&tool, 59);
                    let id = tool.text(57).unwrap_or_default();
                    match self.tools.calls.get(id) {
                        Some((name, input)) => {
                            let result = self.tools.results.get(id).cloned();
                            // Running, unless its turn has ended.
                            if result.is_none() && (ended || !last) {
                                self.blobs.gap("a tool result");
                            }
                            let mut entry = agent(None, at);
                            entry.tools.push(ToolCall {
                                id: id.to_owned(),
                                name: name.clone(),
                                input: input.clone(),
                                is_task: false,
                                is_error: name == "Shell" && result.as_deref().is_some_and(failed),
                                result,
                            });
                            entry
                        }
                        // The record of a call can lag the turn that runs it.
                        None if last && !ended => continue,
                        None => {
                            self.blobs.gap("a tool call");
                            agent(Some(GAP.into()), at)
                        }
                    }
                }
                None => {
                    self.blobs.gap("an action");
                    agent(Some(GAP.into()), None)
                }
            };
            if !thinking.is_empty() {
                entry.thinking = Some(std::mem::take(&mut thinking).join("\n\n"));
            }
            self.turns.push(entry);
        }
        if !thinking.is_empty() {
            let mut entry = agent(None, None);
            entry.thinking = Some(thinking.join("\n\n"));
            self.turns.push(entry);
        }
        // One boundary for each time the conversation was compacted here.
        if let Some(mut boundaries) = turn.bytes(1001) {
            while varint(&mut boundaries).is_some() {
                self.compactions.push(self.turns.len());
                self.turns
                    .push(Turn::new(TurnRole::CompactSummary, None, None));
            }
        }
        Ok(())
    }
}

pub(crate) fn read(path: &Path, id: Uuid) -> Result<Read, CoreError> {
    // Not `immutable`, which would miss what is still in the write-ahead log.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut connection = Connection::open_with_flags(path, flags).map_err(database)?;
    connection
        .busy_timeout(Duration::from_secs(1))
        .map_err(database)?;
    // One transaction: the whole conversation as of one moment.
    let snapshot = connection.transaction().map_err(database)?;
    let manifest: String = snapshot
        .query_row(
            "SELECT value FROM ItemTable WHERE key = 'agentHost:sessionManifest'",
            [],
            |row| row.get(0),
        )
        .map_err(database)?;
    let manifest: Json = serde_json::from_str(&manifest).map_err(|_| unreadable())?;
    let session = manifest.get("sessionId").and_then(Json::as_str);
    if manifest.get("manifestVersion").and_then(Json::as_u64) != Some(1)
        || session.and_then(|s| Uuid::try_parse(s).ok()) != Some(id)
    {
        return Err(unreadable());
    }
    let root = manifest
        .get("latestRootBlobIdHex")
        .and_then(Json::as_str)
        .ok_or_else(unreadable)?;
    let mut blobs = Blobs {
        query: snapshot
            .prepare("SELECT value FROM cursorDiskKV WHERE key = ?1")
            .map_err(database)?,
        complete: true,
    };
    let root = blobs.hex(root)?.ok_or_else(unreadable)?;
    let root = Message::read(&root).ok_or_else(unreadable)?;
    blobs.known(
        "the root",
        &root,
        &[
            1, 4, 5, 6, 8, 9, 10, 13, 15, 18, 21, 22, 26, 27, 37, 38, 39, 46, 52,
        ],
    );

    let mut tools = Tools::default();
    let mut summaries = Vec::new();
    let mut messages: Vec<Vec<u8>> = root.all(1).map(<[u8]>::to_vec).collect();
    // A compaction drops messages from the root; its checkpoint keeps them.
    for reference in root.all(13) {
        let checkpoint = blobs.get(reference)?;
        let Some(checkpoint) = checkpoint.as_deref().and_then(Message::read) else {
            blobs.gap("a compaction checkpoint");
            summaries.push(None);
            continue;
        };
        messages.extend(checkpoint.all(1).map(<[u8]>::to_vec));
        summaries.push(checkpoint.text(2).map(str::to_owned));
    }
    for reference in messages {
        let message = blobs.get(&reference)?;
        if message.as_deref().and_then(|m| tools.load(m)).is_none() {
            blobs.gap("a model message");
        }
    }

    let mut walk = Walk {
        blobs,
        tools,
        turns: Vec::new(),
        compactions: Vec::new(),
    };
    let turns: Vec<_> = root.all(8).collect();
    for (index, reference) in turns.iter().enumerate() {
        walk.turn(reference, index + 1 == turns.len())?;
    }
    // Summaries and marks pair in order; if they do not, none is guessed.
    let paired = summaries.len() == walk.compactions.len();
    for (index, at) in walk.compactions.iter().enumerate() {
        match summaries.get(index).filter(|_| paired).cloned().flatten() {
            Some(summary) => walk.turns[*at].text = Some(summary),
            None => {
                walk.blobs.gap("a compaction summary");
                walk.turns[*at] = agent(Some(GAP.into()), None);
            }
        }
    }
    let total = walk.turns.len();
    Ok(Read {
        complete: walk.blobs.complete,
        transcript: Transcript {
            session_id: Some(id.to_string()),
            turns: walk.turns,
            total,
        },
    })
}
