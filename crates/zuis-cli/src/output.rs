//! Printing. Text from zuisd can hold what an agent put on its screen, so for
//! people it is printed without control characters.

use std::io::{self, Write};

use zuis_api::{BotInfo, ProfileInfo};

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

pub fn bots(bots: &[BotInfo]) -> String {
    let rows: Vec<Vec<String>> = bots
        .iter()
        .map(|b| {
            vec![
                word(&b.name),
                word(&b.profile),
                word(b.status.as_str()),
                b.epoch.to_string(),
                word(&b.home),
            ]
        })
        .collect();
    table(&["NAME", "PROFILE", "STATUS", "EPOCH", "HOME"], &rows)
}

pub fn profiles(profiles: &[ProfileInfo]) -> String {
    let rows: Vec<Vec<String>> = profiles
        .iter()
        .map(|p| {
            vec![
                word(&p.name),
                word(&p.kind),
                word(p.model.as_deref().unwrap_or("-")),
                word(p.description.as_deref().unwrap_or("")),
            ]
        })
        .collect();
    table(&["NAME", "KIND", "MODEL", "DESCRIPTION"], &rows)
}
