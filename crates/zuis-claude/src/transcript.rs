//! Reading what Claude Code saves of a conversation: one JSON record per line.
//! The format is internal to Claude Code, so anything unknown is passed over.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use zuis_core::{ToolCall, Transcript, Turn, TurnRole, Usage};

/// A tool call is known by a hash of its id, so that a long transcript's calls
/// cost a few bytes each.
fn call_key(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// Where each tool call is: its turn (counted from the start of the transcript),
/// and its place in the turn.
pub(crate) type CallMap = HashMap<u64, (usize, usize)>;

/// The calls seen, and those seen before the part that is being read.
#[derive(Default)]
pub(crate) struct Calls<'a> {
    own: CallMap,
    /// The calls of the whole transcript, of which only those of turns before
    /// `base` are known to what is read now.
    earlier: Option<&'a CallMap>,
    base: usize,
}

impl Calls<'_> {
    fn insert(&mut self, id: &str, at: (usize, usize)) {
        self.own.insert(call_key(id), at);
    }

    fn get(&self, id: &str) -> Option<(usize, usize)> {
        let key = call_key(id);
        let before = |at: &&(usize, usize)| at.0 < self.base;
        let found = self.own.get(&key);
        found
            .or_else(|| self.earlier?.get(&key).filter(before))
            .copied()
    }

    pub(crate) fn map(&self) -> &CallMap {
        &self.own
    }
}

/// The turns of a transcript as far as they are kept. Turns before `base` were
/// counted and let go: only their number, and whether the last was the agent's,
/// is needed to read what comes after them.
#[derive(Default)]
pub(crate) struct Turns {
    base: usize,
    kept: Vec<Turn>,
    last_is_agent: bool,
}

impl Turns {
    /// Starts at turn `base`, the first one to be kept.
    pub(crate) fn from(base: usize) -> Self {
        Self {
            base,
            ..Self::default()
        }
    }

    /// How many turns there have been in all.
    pub(crate) fn len(&self) -> usize {
        self.base + self.kept.len()
    }

    fn push(&mut self, turn: Turn) {
        self.last_is_agent = turn.role == TurnRole::Agent;
        self.kept.push(turn);
    }

    /// A turn that is still kept.
    fn get_mut(&mut self, index: usize) -> Option<&mut Turn> {
        self.kept.get_mut(index.checked_sub(self.base)?)
    }

    /// Adds `tool` to the last turn if it is the agent's. A last turn that was
    /// let go takes it all the same: nobody will see it.
    fn add_to_last_agent(&mut self, tool: ToolCall) -> Result<(), ToolCall> {
        if !self.last_is_agent {
            return Err(tool);
        }
        if let Some(last) = self.kept.last_mut() {
            last.tools.push(tool);
        }
        Ok(())
    }

    /// Lets the turns go, keeping their count.
    pub(crate) fn forget(&mut self) {
        self.base += self.kept.len();
        self.kept.clear();
    }

    pub(crate) fn into_kept(self) -> Vec<Turn> {
        self.kept
    }
}

/// Reads a transcript one record at a time.
#[derive(Default)]
pub(crate) struct Parser<'a> {
    pub(crate) turns: Turns,
    pub(crate) calls: Calls<'a>,
    pub(crate) session_id: Option<String>,
}

impl<'a> Parser<'a> {
    /// Reads from turn `base` on, knowing the calls that were made before it.
    pub(crate) fn from(base: usize, earlier: &'a CallMap) -> Self {
        Self {
            turns: Turns::from(base),
            calls: Calls {
                own: CallMap::new(),
                earlier: Some(earlier),
                base,
            },
            session_id: None,
        }
    }

    /// One line. One that is not JSON, and a record of a subagent, is skipped.
    /// Returns how many turns it made.
    pub(crate) fn feed(&mut self, line: &str) -> usize {
        let before = self.turns.len();
        let Ok(record) = serde_json::from_str::<Value>(line.trim()) else {
            return 0;
        };
        if flag(&record, "isSidechain") {
            return 0;
        }
        if self.session_id.is_none() {
            self.session_id = string(&record, "sessionId").map(str::to_owned);
        }
        let (turns, calls) = (&mut self.turns, &mut self.calls);
        let timestamp = string(&record, "timestamp").map(str::to_owned);
        let message = record.get("message");
        match (string(&record, "type"), message) {
            (Some("assistant"), Some(message)) => {
                agent_record(message, timestamp, turns, calls);
            }
            (Some("user"), Some(message)) => {
                if flag(&record, "isCompactSummary") {
                    let text = without_caveat(&plain_text(message.get("content")));
                    if !text.is_empty() {
                        let role = TurnRole::CompactSummary;
                        turns.push(Turn::new(role, timestamp, Some(text)));
                    }
                } else if flag(&record, "isMeta") {
                    // Put there by Claude Code, so never something a person said.
                    meta_record(message, timestamp, turns, calls);
                } else {
                    user_record(message, timestamp, turns, calls);
                }
            }
            // A message sent while the agent works is kept as an attachment.
            (Some("attachment"), _) => queued_record(&record, turns),
            _ => {}
        }
        self.turns.len() - before
    }
}

/// Reads a whole transcript. Lines that are not JSON and records of subagents
/// are skipped; records are taken in the order of the file.
pub fn parse_transcript(raw: &str) -> Transcript {
    let mut parser = Parser::default();
    for line in raw.lines() {
        parser.feed(line);
    }
    let turns = parser.turns.into_kept();
    let total = turns.len();
    Transcript {
        session_id: parser.session_id,
        turns,
        total,
    }
}

/// The first thing a person typed, commands left out.
pub(crate) fn first_prompt(head: &str) -> Option<String> {
    parse_transcript(head)
        .turns
        .into_iter()
        .filter(|turn| turn.role == TurnRole::Human)
        .filter_map(|turn| turn.text)
        .find(|text| !text.starts_with('/'))
}

/// The conversations this one says `/clear` made it from.
pub(crate) fn cleared_from(head: &str) -> Vec<String> {
    head.lines()
        .take(20)
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|record| string(record, "type") == Some("derived-from"))
        .flat_map(|record| {
            let parents = record.get("sessions").and_then(Value::as_array);
            parents.cloned().unwrap_or_default()
        })
        .filter(|parent| string(parent, "via") == Some("clear"))
        .filter_map(|parent| string(&parent, "id").map(str::to_owned))
        .collect()
}

/// The session ids a `SessionStart` hook was told, oldest first. Anything that
/// is not a UUID is left out: the file can be written by whatever runs as the
/// user, and the id becomes a file name and an argument.
pub(crate) fn reported_ids(log: &str) -> Vec<String> {
    log.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| string(&record, "session_id").and_then(session_uuid))
        .collect()
}

pub(crate) fn session_uuid(id: &str) -> Option<String> {
    let uuid = uuid::Uuid::try_parse(id).ok()?.hyphenated().to_string();
    (uuid == id).then_some(uuid)
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn blocks(content: Option<&Value>) -> &[Value] {
    content.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The non-empty text blocks, or the string the content is.
fn texts(content: Option<&Value>) -> Vec<&str> {
    match content {
        Some(Value::String(text)) => vec![text.as_str()],
        _ => blocks(content)
            .iter()
            .filter(|block| string(block, "type") == Some("text"))
            .filter_map(|block| string(block, "text"))
            .filter(|text| !text.is_empty())
            .collect(),
    }
}

fn plain_text(content: Option<&Value>) -> String {
    texts(content).join("\n\n")
}

fn agent_record(message: &Value, timestamp: Option<String>, turns: &mut Turns, calls: &mut Calls) {
    let content = message.get("content");
    let mut thinking = Vec::new();
    let mut tools = Vec::new();
    for block in blocks(content) {
        match string(block, "type") {
            Some("thinking") => {
                thinking.extend(string(block, "thinking").filter(|t| !t.is_empty()));
            }
            Some("tool_use") => {
                let id = string(block, "id").unwrap_or_default().to_owned();
                let name = string(block, "name").unwrap_or_default().to_owned();
                if !id.is_empty() {
                    calls.insert(&id, (turns.len(), tools.len()));
                }
                tools.push(ToolCall {
                    id,
                    is_task: name == "Task",
                    name,
                    input: block.get("input").cloned().unwrap_or(Value::Null),
                    result: None,
                    is_error: false,
                });
            }
            _ => {}
        }
    }
    let text = Some(plain_text(content)).filter(|t| !t.is_empty() && !is_internal(t));
    let thinking = Some(thinking.join("\n\n")).filter(|t| !t.is_empty());
    // Claude Code writes empty "thinking" records before most tool calls. A
    // turn for one would split a run of tool calls.
    if text.is_none() && thinking.is_none() && tools.is_empty() {
        return;
    }
    let mut turn = Turn::new(TurnRole::Agent, timestamp, text);
    turn.thinking = thinking;
    turn.tools = tools;
    turn.usage = message.get("usage").and_then(usage);
    turns.push(turn);
}

fn usage(usage: &Value) -> Option<Usage> {
    let count = |key| usage.get(key).and_then(Value::as_u64);
    let found = Usage {
        input_tokens: count("input_tokens"),
        output_tokens: count("output_tokens"),
        cache_creation_input_tokens: count("cache_creation_input_tokens"),
        cache_read_input_tokens: count("cache_read_input_tokens"),
    };
    let none = Usage {
        input_tokens: None,
        output_tokens: None,
        cache_creation_input_tokens: None,
        cache_read_input_tokens: None,
    };
    (found != none).then_some(found)
}

fn user_record(message: &Value, timestamp: Option<String>, turns: &mut Turns, calls: &Calls) {
    let content = message.get("content");
    let text = plain_text(content);
    if !text.is_empty() {
        said(&text, timestamp, turns, calls);
    }
    // Results of tools go into the call they answer.
    for block in blocks(content) {
        if string(block, "type") != Some("tool_result") {
            continue;
        }
        let call = string(block, "tool_use_id").and_then(|id| calls.get(id));
        if let Some((turn, tool)) = call
            && let Some(tool) = turns.get_mut(turn).and_then(|t| t.tools.get_mut(tool))
        {
            let result = texts(block.get("content")).concat();
            let unwrapped = tag(&result, "tool_use_error").map(str::to_owned);
            tool.result = Some(unwrapped.unwrap_or(result));
            tool.is_error = flag(block, "is_error");
        }
    }
}

fn said(text: &str, timestamp: Option<String>, turns: &mut Turns, calls: &Calls) {
    if text.contains("<task-notification>") {
        notification(text, timestamp, turns, calls);
    } else if let Some((role, text)) = classify(text) {
        turns.push(Turn::new(role, timestamp, Some(text)));
    }
}

fn classify(text: &str) -> Option<(TurnRole, String)> {
    let text = without_caveat(text);
    if text.is_empty() {
        return None;
    }
    if let Some(command) = command(&text) {
        return Some((TurnRole::Human, command));
    }
    if let Some(output) = tag(&text, "local-command-stdout") {
        let output = ANSI.replace_all(output, "").trim().to_owned();
        return (!output.is_empty()).then_some((TurnRole::Agent, output));
    }
    if is_internal(&text) {
        return None;
    }
    Some((
        TurnRole::Human,
        PASTED.replace_all(&text, "$1").into_owned(),
    ))
}

/// A slash command as it was typed.
fn command(text: &str) -> Option<String> {
    let Some(name) = tag(text, "command-name") else {
        return tag(text, "command-message").map(|m| m.trim().to_owned());
    };
    let arguments = tag(text, "command-args").map_or("", str::trim);
    Some(format!("{} {arguments}", name.trim()).trim_end().to_owned())
}

/// A finished background task: its result goes into the call that started it,
/// and an event marks where it happened.
fn notification(text: &str, timestamp: Option<String>, turns: &mut Turns, calls: &Calls) {
    let (Some(id), Some(status)) = (tag(text, "tool-use-id"), tag(text, "status")) else {
        return;
    };
    let summary = tag(text, "summary").unwrap_or_default();
    let result = tag(text, "result").unwrap_or(summary).to_owned();
    let marker = event(timestamp.clone(), summary, id);
    match calls.get(id) {
        Some((turn, tool)) => {
            // A turn that was let go is not shown: the call is still known.
            if let Some(tool) = turns.get_mut(turn).and_then(|t| t.tools.get_mut(tool)) {
                tool.is_error = status != "completed";
                tool.result = Some(result);
            }
        }
        None => turns.push(Turn::new(TurnRole::Agent, timestamp, Some(result))),
    }
    turns.push(marker);
}

fn event(timestamp: Option<String>, summary: &str, tool_use_id: &str) -> Turn {
    let some = |text: &str| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
    let mut turn = Turn::new(TurnRole::Event, timestamp, some(summary));
    turn.kind = Some("task_notification".into());
    turn.tool_use_id = some(tool_use_id);
    turn
}

/// What Claude Code adds by itself is shown as a `Context` tool of the agent.
fn meta_record(message: &Value, timestamp: Option<String>, turns: &mut Turns, calls: &Calls) {
    let text = plain_text(message.get("content"));
    if text.contains("<task-notification>") {
        notification(&text, timestamp, turns, calls);
        return;
    }
    let text = without_caveat(&text);
    if text.is_empty() {
        return;
    }
    let context = ToolCall {
        id: String::new(),
        name: "Context".into(),
        input: Value::Null,
        is_task: false,
        result: Some(text),
        is_error: false,
    };
    if let Err(context) = turns.add_to_last_agent(context) {
        let mut turn = Turn::new(TurnRole::Agent, timestamp, None);
        turn.tools.push(context);
        turns.push(turn);
    }
}

/// Only a person's message is one. Notifications become events, and what a
/// subagent hands back is left out.
fn queued_record(record: &Value, turns: &mut Turns) {
    let Some(queued) = record.get("attachment") else {
        return;
    };
    if string(queued, "type") != Some("queued_command") {
        return;
    }
    let timestamp = string(queued, "timestamp")
        .or_else(|| string(record, "timestamp"))
        .map(str::to_owned);
    let prompt = string(queued, "prompt").unwrap_or_default();
    let mode = string(queued, "commandMode");
    if mode == Some("task-notification") {
        // Without a status it is not a task that finished.
        if tag(prompt, "status").is_some() {
            let summary = tag(prompt, "summary").unwrap_or_default();
            let id = tag(prompt, "tool-use-id").unwrap_or_default();
            turns.push(event(timestamp, summary, id));
        }
        return;
    }
    let origin = queued
        .get("origin")
        .and_then(|origin| string(origin, "kind"));
    if mode != Some("prompt")
        || queued.get("humanTurn").and_then(Value::as_bool) == Some(false)
        || origin.is_some_and(|kind| kind != "human")
    {
        return;
    }
    if let Some((role, text)) = classify(prompt) {
        let mut turn = Turn::new(role, timestamp, Some(text));
        turn.mid_work = true;
        turn.origin = origin.map(str::to_owned);
        turns.push(turn);
    }
}

fn is_internal(text: &str) -> bool {
    ["<system-reminder>", "Caveat:", "[Request interrupted"]
        .iter()
        .any(|prefix| text.trim().starts_with(prefix))
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{name}>"))?;
    let (inner, _) = rest.split_once(&format!("</{name}>"))?;
    Some(inner)
}

fn without_caveat(text: &str) -> String {
    CAVEAT.replace_all(text, "").trim().to_owned()
}

#[expect(clippy::expect_used, reason = "a constant pattern")]
fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

static ANSI: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b\[[0-?]*[ -/]*[@-~]"));
static CAVEAT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?s)<local-command-caveat>.*?</local-command-caveat>"));
/// What Claude Code puts around pasted text.
static PASTED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"(?s)<pasted_content id="[^"]*">(.*?)</pasted_content id="[^"]*">"#)
});
