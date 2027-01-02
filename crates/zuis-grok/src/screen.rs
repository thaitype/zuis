//! What the screen of Grok's minimal mode says. Herdr reports it idle while it
//! works, asks for trust or waits for a sign-in, so the screen decides.

use zuis_core::{Observed, StatusReason, WaitingFor};

/// Shown above the composer when Grok waits for a message.
const HELP: &str = "minimal · /help";

struct Composer<'a> {
    /// The rows above it.
    before: &'a [&'a str],
    empty: bool,
}

fn composer<'a>(rows: &'a [&'a str]) -> Option<Composer<'a>> {
    let top = rows
        .iter()
        .rposition(|row| *row == "❯" || row.starts_with("❯ "))?;
    // The draft's further rows are indented, and one status row ends the screen.
    let (status, draft) = rows[top + 1..].split_last()?;
    let indented = |row: &&str| row.is_empty() || row.starts_with("  ");
    (!status.is_empty() && !status.starts_with(' ') && draft.iter().all(indented)).then(|| {
        Composer {
            before: &rows[..top],
            empty: rows[top] == "❯" && draft.is_empty(),
        }
    })
}

fn rows(screen: &str) -> Vec<&str> {
    let mut rows: Vec<_> = screen.lines().map(str::trim_end).collect();
    while rows.last().is_some_and(|row| row.is_empty()) {
        rows.pop();
    }
    rows
}

fn spins(row: &str) -> bool {
    let first = row.trim_start().chars().next();
    first.is_some_and(|c| ('\u{2801}'..='\u{28ff}').contains(&c) || c == '◆')
}

/// A screen that takes the composer's place.
fn asks(rows: &[&str]) -> Option<WaitingFor> {
    let rows: Vec<_> = rows.iter().map(|row| row.trim()).collect();
    let has = |start: &str| rows.iter().any(|row| row.starts_with(start));
    let low = &rows[rows.len().saturating_sub(20)..];
    // The Rewind list and its confirm are drawn behind a bar.
    let picker = low.iter().any(|row| {
        row.strip_prefix('┃').is_some_and(|row| {
            let row = row.trim_start();
            row.starts_with("Rewind to which turn?") || row.starts_with("Rewind conversation to ")
        })
    });
    let card = low.iter().any(|row| {
        row.strip_prefix('┃').is_some_and(|row| {
            let row = row.trim_start().trim_start_matches(char::is_numeric);
            let row = row.trim_start();
            row.starts_with("(●) ") || row.starts_with("(○) ")
        })
    });
    let review = has("Auto-review blocked this action")
        && rows.iter().any(|row| row.contains("Yes, proceed"));
    if has("Do you trust the contents of this directory?") && has("y Yes, proceed") {
        Some(WaitingFor::Trust)
    } else if has("Choose a sign-in method") && has("▶ ") {
        Some(WaitingFor::SignIn)
    } else if picker {
        Some(WaitingFor::Picker)
    } else if card || review {
        Some(WaitingFor::Permission)
    } else {
        None
    }
}

/// A screen zuis does not know is `Unknown`, so nothing is typed.
pub(crate) fn read(screen: &str) -> Observed {
    let rows = rows(screen);
    let Some(composer) = composer(&rows) else {
        return asks(&rows).map_or(StatusReason::Unknown.into(), Observed::waiting);
    };
    match composer.before.iter().rfind(|row| !row.is_empty()) {
        Some(row) if row.trim() == HELP && composer.empty => StatusReason::Ready.into(),
        // A person may type while Grok works, and the spinner stays.
        Some(row) if spins(row) => StatusReason::Working.into(),
        Some(row) if row.trim() == HELP => Observed::waiting(WaitingFor::Draft),
        _ => StatusReason::Unknown.into(),
    }
}

pub(crate) fn has_composer(screen: &str) -> bool {
    composer(&rows(screen)).is_some()
}

pub(crate) fn holds_draft(screen: &str) -> bool {
    composer(&rows(screen)).is_some_and(|composer| !composer.empty)
}

/// The id in a `/session-info` report that is the last thing above the composer.
/// An older one further up may be of another conversation.
pub(crate) fn session_id(screen: &str) -> Option<String> {
    let rows = rows(screen);
    let composer = composer(&rows).filter(|composer| composer.empty)?;
    let (help, report) = composer.before.split_last()?;
    if help.trim() != HELP {
        return None;
    }
    let start = report
        .iter()
        .rposition(|row| row.starts_with("  Shell version: "))?;
    let report = &report[start..];
    // Anything Grok said after the report starts with a mark of its own.
    let after = |row: &&str| row.starts_with(['❯', '◆', '┃']) || row.starts_with("Session ");
    if report.iter().any(after) || !report.iter().any(|row| row.starts_with("  Context: ")) {
        return None;
    }
    let at = report
        .iter()
        .position(|row| row.starts_with("  Session ID: "))?;
    let mut id = report[at]["  Session ID: ".len()..].trim().to_owned();
    // A narrow pane breaks it.
    if id.len() < 36 {
        id.push_str(report.get(at + 1)?.trim());
    }
    uuid::Uuid::try_parse(&id).ok().map(|id| id.to_string())
}
