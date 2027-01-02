//! What the screen of Claude Code says when Herdr's hint is not enough
//! (@ref CLAUDE-4). An agent can print the words of any of these screens, so
//! each is looked for only where the real screen has it: with the input box on
//! the screen, what is above the box is conversation and says nothing; without
//! a box, a screen that takes its place is known by the lines that end it.

use zuis_core::terminal::{Row, Screen};
use zuis_core::{Observed, StatusReason, WaitingFor};

/// The input box begins with one of these, each with a no-break space. An old
/// prompt above it has a plain space.
const PROMPTS: [&str; 2] = ["❯\u{a0}", "!\u{a0}"];
/// How many of the last rows that say something hold the end of a screen.
const END: usize = 4;

/// The input box: the rows between two rules, and those below it.
struct InputBox<'a> {
    rows: &'a [Row],
    below: &'a [Row],
}

impl InputBox<'_> {
    /// Text that somebody typed: a suggestion of Claude Code is dim.
    fn draft(&self) -> bool {
        let Some((first, rest)) = self.rows.split_first() else {
            return false;
        };
        // `!` is shell mode, which only a person turns on.
        first.text().starts_with('!')
            || !first.dim_after(2)
            || rest.iter().any(|row| !row.dim_after(0))
    }
}

fn is_rule(row: &Row) -> bool {
    let text = row.text().trim();
    text.starts_with("───") && text.ends_with('─') && text.chars().count() > 20
}

fn input_box(rows: &[Row]) -> Option<InputBox<'_>> {
    let bottom = rows.iter().rposition(is_rule)?;
    // A draft may hold a line that looks like a rule, so the top is the nearest
    // rule with a prompt under it.
    let top = (0..bottom).rev().find(|&i| {
        is_rule(&rows[i])
            && PROMPTS
                .iter()
                .any(|prompt| rows[i + 1].text().starts_with(prompt))
    })?;
    Some(InputBox {
        rows: &rows[top + 1..bottom],
        below: &rows[bottom + 1..],
    })
}

/// The screens that take the place of the box. A card and a picker stand below
/// one rule, and what is above that rule is conversation.
fn without_box(rows: &[Row]) -> Option<WaitingFor> {
    let rows = &rows[rows.iter().rposition(is_rule).map_or(0, |rule| rule + 1)..];
    let lines: Vec<&str> = rows.iter().map(|row| row.text().trim()).collect();
    let said: Vec<&str> = lines.iter().copied().filter(|l| !l.is_empty()).collect();
    // A narrow pane wraps a long line, so long words are looked for in the rows
    // put together.
    let all = said.join(" ");
    let end = said[said.len().saturating_sub(END)..]
        .join(" ")
        .to_lowercase();
    let ends_with = |footer: &str| end.contains(footer);
    let has = |start: &str| lines.iter().any(|l| l.starts_with(start));
    let holds = |part: &str| lines.iter().any(|l| l.contains(part));

    if (has("Trust this folder?") || has("Trust this repository?"))
        && holds("No, exit")
        && ends_with("enter to confirm · esc to cancel")
    {
        Some(WaitingFor::Trust)
    } else if has("Do you want to proceed?") && holds("1. Yes") && ends_with("esc to cancel") {
        Some(WaitingFor::Permission)
    } else if (has("Rewind") && ends_with("enter to continue · esc to cancel"))
        || (all.contains("Restore to the point before you sent this message:")
            && ends_with("enter to confirm · esc to go back"))
    {
        Some(WaitingFor::Picker)
    } else if has("Let's get started.")
        || holds("Choose the text style")
        || has("Select login method:")
        || has("Paste code here if prompted")
    {
        Some(WaitingFor::SignIn)
    } else {
        None
    }
}

/// `None` leaves the hint to decide, so that a new wording in an update of
/// Claude Code does not stop every send.
pub(crate) fn read(screen: &Screen) -> Option<Observed> {
    let Some(input) = input_box(screen.rows()) else {
        return without_box(screen.rows()).map(Observed::waiting);
    };
    let below = |part: &str| input.below.iter().any(|row| row.text().contains(part));
    if below("Not logged in · run /login") {
        Some(Observed::waiting(WaitingFor::SignIn))
    } else if below("esc to interrupt") {
        // Its absence proves nothing: with text in the box it is not shown.
        Some(StatusReason::Working.into())
    } else {
        input.draft().then(|| Observed::waiting(WaitingFor::Draft))
    }
}

pub(crate) fn has_box(screen: &Screen) -> bool {
    input_box(screen.rows()).is_some()
}

pub(crate) fn holds_draft(screen: &Screen) -> bool {
    input_box(screen.rows()).is_some_and(|input| input.draft())
}
