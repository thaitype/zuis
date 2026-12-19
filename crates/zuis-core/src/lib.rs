//! Core types and command handling.
//!
//! Everything outside the [`terminal`] module knows nothing about terminals.

pub mod binding;
pub mod error;
pub mod key;
pub mod name;
pub mod profile;
pub mod registry;
pub mod status;
pub mod terminal;

pub use binding::{AgentBinding, Binding, Lifecycle};
pub use error::{CoreError, ErrorCode};
pub use key::Key;
pub use name::{BotName, ProfileName};
pub use profile::{AgentKind, Profile, ProfileInfo, ProfileSet, ProfileSpec};
pub use registry::{BotRegistry, HomeMaker};
pub use status::{BotStatus, Delivery, SendOutcome, SendResult};
pub use time::OffsetDateTime as Timestamp;
