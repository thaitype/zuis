//! The Docker runtime's pieces that need no node: the Engine API client over its socket,
//! the names and labels of what zuisd makes, and the one place that says how a container
//! is made and hardened (@ref DOCKER-1, @ref DOCKER-2).

pub mod api;
pub mod boxes;
pub mod boxstate;
pub mod find;
pub mod imageuser;
pub mod link;
pub mod modes;
pub mod names;
pub mod probe;
pub mod runas;
pub mod runtime;
pub mod secrets;
pub mod socket;
pub mod spec;

pub use api::{ContainerInspect, ContainerSummary, ImageInfo, Info, VersionInfo, VolumeInfo};
pub use boxes::{BoxError, BoxPaths, Boxes};
pub use boxstate::BoxState;
pub use imageuser::{Resolved, UserCache, UserSpec, parse_user};
pub use link::RunnerLink;
pub use names::{LABEL_BOT, LABEL_BOX, LABEL_LABEL, LABEL_PREFIX, Names, NamesError};
pub use probe::{DockerConfig, Ready, probe};
pub use runas::{ImageUser, image_user, namespace_name, run_as, user_namespace};
pub use runtime::DockerRuntime;
pub use runtime::REPROBE_AFTER;
pub use secrets::{Credential, Secret, Secrets, SecretsError};
pub use socket::{DockerError, Engine, parse_host};
