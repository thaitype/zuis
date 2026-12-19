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
    /// `Unknown` means the agent runs but its readiness cannot be told.
    BotStatus {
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
