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
    CtrlC,
    CtrlD,
    /// A printable character. Control characters are refused.
    Char(char),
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
            "C-c" => Self::CtrlC,
            "C-d" => Self::CtrlD,
            _ => {
                let mut chars = name.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if !c.is_control() => Self::Char(c),
                    _ => {
                        return Err(CoreError::new(
                            ErrorCode::InvalidKey,
                            format!("unknown key: {name:?}"),
                        ));
                    }
                }
            }
        })
    }
}
