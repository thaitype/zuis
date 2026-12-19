use std::str::FromStr;

use crate::error::{CoreError, ErrorCode};

/// The key names of zuis. Each engine maps them to its own names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Escape,
    Tab,
    /// Shift+Tab.
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    /// `F1` to `F12`.
    F(u8),
    /// Ctrl with a letter, `a` to `z`.
    Ctrl(char),
    /// Alt with a printable character.
    Alt(char),
    AltEnter,
    AltBackspace,
    AltUp,
    AltDown,
    AltLeft,
    AltRight,
    /// A printable character. Control characters are refused.
    Char(char),
}

/// What keys are made of: a key to press, or text typed as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    Text(String),
}

impl From<Key> for Input {
    fn from(key: Key) -> Self {
        Self::Key(key)
    }
}

/// The one character of `text`, if it is one and prints.
fn printable(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Some(c),
        _ => None,
    }
}

impl FromStr for Key {
    type Err = CoreError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Ok(match name {
            "Enter" => Self::Enter,
            "Escape" => Self::Escape,
            "Tab" => Self::Tab,
            "BackTab" => Self::BackTab,
            "Up" => Self::Up,
            "Down" => Self::Down,
            "Left" => Self::Left,
            "Right" => Self::Right,
            "Backspace" => Self::Backspace,
            "Delete" => Self::Delete,
            "Home" => Self::Home,
            "End" => Self::End,
            "PageUp" => Self::PageUp,
            "PageDown" => Self::PageDown,
            "Insert" => Self::Insert,
            "M-Enter" => Self::AltEnter,
            "M-Backspace" => Self::AltBackspace,
            "M-Up" => Self::AltUp,
            "M-Down" => Self::AltDown,
            "M-Left" => Self::AltLeft,
            "M-Right" => Self::AltRight,
            _ => combined(name).ok_or_else(|| {
                CoreError::new(ErrorCode::InvalidKey, format!("unknown key: {name:?}"))
            })?,
        })
    }
}

/// `C-x`, `M-x`, `F5` or one character.
fn combined(name: &str) -> Option<Key> {
    if let Some(letter) = name.strip_prefix("C-") {
        return printable(letter)
            .filter(char::is_ascii_lowercase)
            .map(Key::Ctrl);
    }
    if let Some(with) = name.strip_prefix("M-") {
        return printable(with).map(Key::Alt);
    }
    if let Some(c) = printable(name) {
        return Some(Key::Char(c));
    }
    let digits = name.strip_prefix('F')?;
    let number: u8 = digits.parse().ok()?;
    // `F05` and `F+5` are not names.
    ((1..=12).contains(&number) && number.to_string() == digits).then_some(Key::F(number))
}
