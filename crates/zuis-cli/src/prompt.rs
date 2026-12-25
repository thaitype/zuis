//! Passwords for `zuis auth password`: from a file, or from standard input. On
//! a terminal they are asked for with the echo off.

use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::os::fd::AsFd;
use std::path::Path;

use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};

/// The first line of the file, without its line end.
fn from_file(path: &Path) -> Result<String, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(first_line(&text))
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}

/// A line from a terminal with the echo off.
fn hidden(question: &str) -> Result<String, String> {
    let stdin = io::stdin();
    let fd = stdin.as_fd();
    let before = tcgetattr(fd).map_err(|e| e.to_string())?;
    let mut quiet = before.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    tcsetattr(fd, OptionalActions::Flush, &quiet).map_err(|e| e.to_string())?;
    eprint!("{question}");
    let _ = io::stderr().flush();
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line);
    // Whatever happened, the terminal gets its echo back.
    let _ = tcsetattr(fd, OptionalActions::Flush, &before);
    eprintln!();
    read.map_err(|e| e.to_string())?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// Where the passwords come from: files, or else standard input line by line.
pub struct Passwords {
    terminal: bool,
}

impl Passwords {
    pub fn new() -> Self {
        Self {
            terminal: io::stdin().is_terminal(),
        }
    }

    fn line(&self, question: &str) -> Result<String, String> {
        if self.terminal {
            return hidden(question);
        }
        let mut line = String::new();
        let n = io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("standard input ended before the password".into());
        }
        Ok(line.trim_end_matches(['\n', '\r']).to_owned())
    }

    /// The password there is.
    pub fn current(&self, file: Option<&Path>) -> Result<String, String> {
        match file {
            Some(file) => from_file(file),
            None => self.line("Current password: "),
        }
    }

    /// The new one. On a terminal it is asked for twice.
    pub fn new_one(&self, file: Option<&Path>) -> Result<String, String> {
        if let Some(file) = file {
            return from_file(file);
        }
        let first = self.line("New password: ")?;
        if self.terminal && self.line("New password again: ")? != first {
            return Err("the two passwords differ".into());
        }
        Ok(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t42_a_password_file_gives_its_first_line_only() {
        assert_eq!(first_line("one\ntwo\n"), "one");
        assert_eq!(first_line("one\r\n"), "one");
        assert_eq!(first_line(""), "");
        assert_eq!(first_line("  spaces kept \n"), "  spaces kept ");
    }
}
