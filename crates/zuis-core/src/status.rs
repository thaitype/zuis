//! Values that travel to clients. A newer server may send values that an older
//! client does not know, so decoding never fails on them.

use serde::{Deserialize, Serialize};

use crate::name::BotName;

macro_rules! open_enum {
    ($(#[$doc:meta])* $type:ident { $($variant:ident => $wire:literal,)+ } fallback $fallback:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(from = "String", into = "&'static str")]
        #[non_exhaustive]
        pub enum $type {
            $($variant,)+
        }

        impl $type {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                }
            }
        }

        impl From<String> for $type {
            fn from(value: String) -> Self {
                match value.as_str() {
                    $($wire => Self::$variant,)+
                    _ => Self::$fallback,
                }
            }
        }

        impl From<$type> for &'static str {
            fn from(value: $type) -> Self {
                value.as_str()
            }
        }
    };
}

open_enum! {
    /// The status at a glance, the same six words for every kind of agent. The
    /// variants are in the order of what needs a person first.
    BotStatus {
        Blocked => "blocked",
        Working => "working",
        Idle => "idle",
        Unknown => "unknown",
        Created => "created",
        Stopped => "stopped",
    } fallback Unknown
}

open_enum! {
    /// The detail behind a [`BotStatus`]. The rules of the core go by it.
    /// `Unknown` means the agent runs but its readiness cannot be told.
    StatusReason {
        Created => "created",
        Stopped => "stopped",
        Ready => "ready",
        Working => "working",
        Blocked => "blocked",
        Unknown => "unknown",
        NotRunning => "not_running",
        Missing => "missing",
        Ambiguous => "ambiguous",
        Unavailable => "unavailable",
    } fallback Unknown
}

open_enum! {
    /// `Delivered` means written to the agent, not read by it. `Uncertain`
    /// means the request may have arrived; look before sending again.
    SendOutcome {
        Delivered => "delivered",
        Uncertain => "uncertain",
        Unknown => "unknown",
    } fallback Unknown
}

impl StatusReason {
    /// The one place a reason becomes a status. It has no wildcard, so a new
    /// reason does not build until it is placed here.
    pub fn status(self) -> BotStatus {
        match self {
            Self::Blocked => BotStatus::Blocked,
            Self::Working => BotStatus::Working,
            Self::Ready => BotStatus::Idle,
            Self::Unknown | Self::Ambiguous | Self::Unavailable => BotStatus::Unknown,
            Self::Created => BotStatus::Created,
            Self::Stopped | Self::NotRunning | Self::Missing => BotStatus::Stopped,
        }
    }
}

/// What an agent provider reports for one send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub outcome: SendOutcome,
    pub bytes: usize,
    pub removed_chars: usize,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendResult {
    pub bot: BotName,
    pub outcome: SendOutcome,
    pub bytes: usize,
    pub removed_chars: usize,
    pub at: crate::Timestamp,
    pub detail: Option<String>,
}
