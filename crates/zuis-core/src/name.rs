use std::fmt;

use crate::error::{CoreError, ErrorCode};

fn valid(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

macro_rules! name_type {
    ($type:ident, $what:literal) => {
        /// Matches `[a-z][a-z0-9-]{0,31}`.
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $type(String);

        impl $type {
            pub fn new(name: impl Into<String>) -> Result<Self, CoreError> {
                let name = name.into();
                if valid(&name) {
                    Ok(Self(name))
                } else {
                    Err(CoreError::new(
                        ErrorCode::InvalidRequest,
                        format!("invalid {} name: {name:?}", $what),
                    ))
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

name_type!(BotName, "bot");
name_type!(ProfileName, "profile");

/// The id of one conversation of an agent. Only the UUID form is taken, so an
/// id can name a file and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(id: impl AsRef<str>) -> Result<Self, CoreError> {
        let id = id.as_ref();
        let shaped = id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            });
        if !shaped {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "a session id is a UUID",
            ));
        }
        Ok(Self(id.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
