//! Printing (CLI-2). Text from zuisd can hold what an agent put on its screen, so
//! for people it is printed without control characters.

use std::io::{self, Write};

use zuis_api::{AuditRow, BotInfo, ClientInfo, ProfileInfo};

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

/// Order and columns: CLI-2.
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
                word(&b.profile),
                word(&b.kind),
                word(&b.home),
            ]
        })
        .collect();
    table(
        &["NAME", "STATUS", "REASON", "PROFILE", "KIND", "HOME"],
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
