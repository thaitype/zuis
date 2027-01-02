//! Printing (@ref CLI-2). Text from zuisd can hold what an agent put on its screen, so
//! for people it is printed without control characters.

use std::io::{self, Write};

use zuis_api::{AuditRow, BotInfo, ClientInfo, LogEntry, ProfileInfo, Queue, QueuedEntry};

/// Newlines and tabs stay; anything else that could drive a terminal goes.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// For a value that must stay on one line.
pub fn word(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// A reader that has gone, as with `| head`, is not an error.
pub fn print(text: &str) {
    let _ = write_line(io::stdout().lock(), text);
}

/// Like [`print`], and says whether the reader is still there, for what
/// would otherwise go on printing for ever.
pub fn print_open(text: &str) -> bool {
    write_line(io::stdout().lock(), text).is_ok()
}

pub fn warn(text: &str) {
    let _ = write_line(io::stderr().lock(), text);
}

fn write_line(mut to: impl Write, text: &str) -> io::Result<()> {
    to.write_all(text.as_bytes())?;
    if !text.ends_with('\n') {
        to.write_all(b"\n")?;
    }
    to.flush()
}

fn table(header: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let line = |cells: &[String]| {
        let padded: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect();
        format!("{}\n", padded.join("  ").trim_end())
    };
    let header: Vec<String> = header.iter().map(|h| (*h).to_owned()).collect();
    std::iter::once(line(&header))
        .chain(rows.iter().map(|row| line(row)))
        .collect()
}

/// Said by `zuis create` for a bot that runs here, and not stopped by it.
pub const LOCAL_WARNING: &str = "warning: the runtime is local: the agent runs on this machine as \
you, with no sandbox. Use --runtime docker to keep it in a container.";

/// `yes`, `no`.
fn yes(flag: bool) -> &'static str {
    if flag { "yes" } else { "no" }
}

/// The user the agent runs as: its uid, and `(you)` after it when that is the
/// user of zuisd. `-` when the uid is not known.
fn user(bot: &BotInfo) -> String {
    match (bot.run_as.uid, bot.run_as.same_user) {
        (Some(uid), Some(true)) => format!("{uid} (you)"),
        (Some(uid), _) => uid.to_string(),
        (None, _) => "-".into(),
    }
}

/// Order and columns: @ref CLI-2.
pub fn bots(bots: &[BotInfo]) -> String {
    let mut bots: Vec<&BotInfo> = bots.iter().collect();
    bots.sort_by_key(|b| (b.status.rank(), &b.name));
    let rows: Vec<Vec<String>> = bots
        .into_iter()
        .map(|b| {
            vec![
                word(&b.name),
                word(b.status.as_str()),
                word(reason(b).unwrap_or("-")),
                word(b.waiting_for.as_deref().unwrap_or("-")),
                word(&b.profile),
                word(&b.kind),
                word(&b.runtime),
                yes(b.sandboxed).into(),
                user(b),
                word(&b.home),
            ]
        })
        .collect();
    table(
        &[
            "NAME", "STATUS", "REASON", "WAITS", "PROFILE", "KIND", "RUNTIME", "SANDBOX", "USER",
            "HOME",
        ],
        &rows,
    )
}

/// The reason, if it says more than the status does.
pub fn reason(bot: &BotInfo) -> Option<&str> {
    Some(bot.reason.as_str()).filter(|r| *r != bot.status.as_str())
}

pub fn profiles(profiles: &[ProfileInfo]) -> String {
    let rows: Vec<Vec<String>> = profiles
        .iter()
        .map(|p| {
            vec![
                word(&p.name),
                word(&p.kind),
                word(p.source.as_str()),
                word(p.model.as_deref().unwrap_or("-")),
                word(p.description.as_deref().unwrap_or("")),
            ]
        })
        .collect();
    table(&["NAME", "KIND", "SOURCE", "MODEL", "DESCRIPTION"], &rows)
}

/// `AT`, `VIA`, `ACTOR`, `ACTION`, `TARGET`, `SIZE` and `OUTCOME`, as zuisd sent
/// them: newest first.
pub fn audit(rows: &[AuditRow]) -> String {
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                word(&r.at),
                word(&r.via),
                word(r.actor.as_deref().unwrap_or("-")),
                word(&r.action),
                word(r.target.as_deref().unwrap_or("-")),
                r.size.map_or_else(|| "-".into(), |s| s.to_string()),
                word(&r.outcome),
            ]
        })
        .collect();
    table(
        &["AT", "VIA", "ACTOR", "ACTION", "TARGET", "SIZE", "OUTCOME"],
        &rows,
    )
}

/// `ID`, `AT`, `FROM`, `BOT`, `STATE` and `TEXT`, in the order given: the rows,
/// then the waiting messages, which have no `ID` yet. The header is left out of
/// what follows a first page.
pub fn logs(entries: &[LogEntry], waiting: &[&QueuedEntry], header: bool) -> String {
    let rows = entries.iter().map(|e| {
        vec![
            e.id.to_string(),
            word(&e.ts),
            sender(&e.via, e.actor.as_deref(), e.from_bot.as_deref()),
            word(&e.bot),
            word(&e.state),
            one_line(&e.text),
        ]
    });
    let waiting = waiting.iter().map(|m| {
        vec![
            "-".to_owned(),
            word(&m.queued_at),
            sender(&m.via, m.actor.as_deref(), m.from_bot.as_deref()),
            word(&m.bot),
            "queued".to_owned(),
            one_line(&m.text),
        ]
    });
    let rows: Vec<Vec<String>> = rows.chain(waiting).collect();
    let all = table(&["ID", "AT", "FROM", "BOT", "STATE", "TEXT"], &rows);
    if header {
        all
    } else {
        all.split_once('\n')
            .map_or_else(String::new, |(_, rest)| rest.to_owned())
    }
}

/// `bot:<name>` when the sender gave a bot, else `via/actor`, or `via`.
fn sender(via: &str, actor: Option<&str>, from_bot: Option<&str>) -> String {
    match (from_bot, actor) {
        (Some(bot), _) => format!("bot:{}", word(bot)),
        (None, Some(actor)) => format!("{}/{}", word(via), word(actor)),
        (None, None) => word(via),
    }
}

/// What the bot is, then the messages that wait for it, the next one first.
pub fn queue(queue: &Queue) -> String {
    let what = queue.waiting_for.as_ref().map_or_else(
        || word(queue.reason.as_str()),
        |w| format!("waiting for {}", word(w)),
    );
    let rows: Vec<Vec<String>> = queue
        .messages
        .iter()
        .map(|m| {
            vec![
                m.id.to_string(),
                m.position.map_or_else(|| "-".to_owned(), |p| p.to_string()),
                sender(&m.via, m.actor.as_deref(), m.from_bot.as_deref()),
                word(&m.state),
                one_line(&m.text),
            ]
        })
        .collect();
    let head = format!("{}: {what}\n", word(&queue.bot));
    if rows.is_empty() {
        return format!("{head}nothing waits\n");
    }
    head + &table(&["ID", "PLACE", "FROM", "STATE", "TEXT"], &rows)
}

/// Text on one line: each newline is a `⏎`, a tab is a space, and no control
/// character stays.
/// Nothing at all is `-`.
fn one_line(text: &str) -> String {
    let line: String = text
        .chars()
        .filter_map(|c| match c {
            '\n' => Some('⏎'),
            '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    if line.is_empty() { "-".into() } else { line }
}

/// `NAME`, `STATE`, `GENERATION` and `CREATED`, by name.
pub fn clients(clients: &[ClientInfo]) -> String {
    let mut clients: Vec<&ClientInfo> = clients.iter().collect();
    clients.sort_by(|a, b| a.name.cmp(&b.name));
    let rows: Vec<Vec<String>> = clients
        .into_iter()
        .map(|c| {
            vec![
                word(&c.name),
                if c.disabled { "disabled" } else { "enabled" }.to_owned(),
                c.generation.to_string(),
                word(&c.created_at),
            ]
        })
        .collect();
    table(&["NAME", "STATE", "GENERATION", "CREATED"], &rows)
}
