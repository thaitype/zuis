//! The Docker runtime's pieces that need no node: the Engine API client over its socket,
//! the names and labels of what zuisd makes, and the one place that says how a container
//! is made and hardened (DOCKER-1).

pub mod api;
pub mod modes;
pub mod names;
pub mod socket;
pub mod spec;

pub use api::{ContainerInspect, ContainerSummary, ImageInfo, Info, VersionInfo, VolumeInfo};
pub use names::{LABEL_BOT, LABEL_BOX, LABEL_LABEL, LABEL_PREFIX, Names, NamesError};
pub use socket::{DockerError, Engine, parse_host};
