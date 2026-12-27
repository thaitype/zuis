use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A key of @ref CORE-9 with the name it has on the wire. The names are the ones
/// `zuis keys` takes: `Enter`, `BackTab`, `M-Enter`, `C-a`, `M-x`, `F5`, or
/// one printable character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireKey {
    Enter,
    Escape,
    Tab,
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
    F(u8),
    Ctrl(char),
    Alt(char),
    AltEnter,
    AltBackspace,
    AltUp,
    AltDown,
    AltLeft,
    AltRight,
    Char(char),
}

impl WireKey {
    /// The name on the wire.
    pub fn name(self) -> String {
        match self {
            Self::Enter => "Enter".into(),
            Self::Escape => "Escape".into(),
            Self::Tab => "Tab".into(),
            Self::BackTab => "BackTab".into(),
            Self::Up => "Up".into(),
            Self::Down => "Down".into(),
            Self::Left => "Left".into(),
            Self::Right => "Right".into(),
            Self::Backspace => "Backspace".into(),
            Self::Delete => "Delete".into(),
            Self::Home => "Home".into(),
            Self::End => "End".into(),
            Self::PageUp => "PageUp".into(),
            Self::PageDown => "PageDown".into(),
            Self::Insert => "Insert".into(),
            Self::F(n) => format!("F{n}"),
            Self::Ctrl(c) => format!("C-{c}"),
            Self::Alt(c) => format!("M-{c}"),
            Self::AltEnter => "M-Enter".into(),
            Self::AltBackspace => "M-Backspace".into(),
            Self::AltUp => "M-Up".into(),
            Self::AltDown => "M-Down".into(),
            Self::AltLeft => "M-Left".into(),
            Self::AltRight => "M-Right".into(),
            Self::Char(c) => c.to_string(),
        }
    }
}

impl FromStr for WireKey {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        let one = |s: &str| {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if !c.is_control() => Some(c),
                _ => None,
            }
        };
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
            _ => {
                if let Some(letter) = name.strip_prefix("C-") {
                    one(letter)
                        .filter(char::is_ascii_lowercase)
                        .map(Self::Ctrl)
                        .ok_or_else(|| format!("unknown key: {name:?}"))?
                } else if let Some(with) = name.strip_prefix("M-") {
                    one(with)
                        .map(Self::Alt)
                        .ok_or_else(|| format!("unknown key: {name:?}"))?
                } else if let Some(c) = one(name) {
                    Self::Char(c)
                } else {
                    let digits = name
                        .strip_prefix('F')
                        .ok_or_else(|| format!("unknown key: {name:?}"))?;
                    let number: u8 = digits
                        .parse()
                        .map_err(|_| format!("unknown key: {name:?}"))?;
                    if (1..=12).contains(&number) && number.to_string() == digits {
                        Self::F(number)
                    } else {
                        return Err(format!("unknown key: {name:?}"));
                    }
                }
            }
        })
    }
}

impl Serialize for WireKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for WireKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        name.parse().map_err(D::Error::custom)
    }
}

/// What `term.send_keys` carries: a key, or text typed as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireInput {
    Key(WireKey),
    Text(String),
}
