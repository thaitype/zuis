//! Where the sockets of a runner are (RUNNER-1).

use std::path::{Path, PathBuf};

/// The folder of the node's socket, under the node's state folder. This folder
/// is mounted into a container, not the socket file: a socket file mounted on
/// its own keeps its old inode, so a runner could never reconnect after zuisd
/// restarts. It holds nothing else.
pub const NODE_FOLDER: &str = "runner";

/// The name of the node's socket in that folder.
pub const NODE_SOCKET: &str = "node.sock";

/// Where the folder is mounted inside a runtime.
pub const NODE_MOUNT: &str = "/run/zuis/node";

/// The send-only socket of the runner inside a runtime, given to the bot's
/// `zuis` in `ZUIS_URL`.
pub const RUNNER_SOCKET: &str = "/run/zuis/runner.sock";

/// The route on the node's socket that a runner connects to, as a WebSocket.
pub const RUNNER_ROUTE: &str = "/v1/runner";

/// The environment variable that names the node's address.
pub const NODE_URL_VAR: &str = "ZUIS_NODE_URL";

/// The environment variable that names the file the token is in.
pub const TOKEN_FILE_VAR: &str = "ZUIS_TOKEN_FILE";

/// The environment variable that overrides the send-only socket's path.
pub const RUNNER_SOCKET_VAR: &str = "ZUIS_RUNNER_SOCKET";

/// The folder zuisd listens in, for runners only: `<state>/runner`.
pub fn node_folder(state: &Path) -> PathBuf {
    state.join(NODE_FOLDER)
}

/// The node's socket on the node: `<state>/runner/node.sock`.
pub fn node_socket(state: &Path) -> PathBuf {
    node_folder(state).join(NODE_SOCKET)
}

/// What `ZUIS_NODE_URL` is inside a container.
pub fn node_url_in_runtime() -> String {
    format!("unix:{NODE_MOUNT}/{NODE_SOCKET}")
}

/// Where `ZUIS_NODE_URL` points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeUrl {
    Unix(PathBuf),
    /// Parsed, and refused at connect: 0.7 serves only `unix:`.
    Wss(String),
}

impl NodeUrl {
    pub fn parse(text: &str) -> Result<Self, String> {
        if let Some(path) = text.strip_prefix("unix:") {
            if path.is_empty() {
                return Err("ZUIS_NODE_URL: unix: needs a path".into());
            }
            Ok(Self::Unix(PathBuf::from(path)))
        } else if let Some(host) = text.strip_prefix("wss://") {
            if host.is_empty() {
                return Err("ZUIS_NODE_URL: wss:// needs a host".into());
            }
            Ok(Self::Wss(host.to_owned()))
        } else {
            Err(format!(
                "ZUIS_NODE_URL: not unix:<path> or wss://<host>: {text:?}"
            ))
        }
    }

    /// The error of a scheme this version does not serve.
    pub fn refuse_unserved(&self) -> Result<&Path, String> {
        match self {
            Self::Unix(path) => Ok(path),
            Self::Wss(_) => {
                Err("unsupported ZUIS_NODE_URL scheme wss: 0.7 serves only unix:<path>".into())
            }
        }
    }
}
