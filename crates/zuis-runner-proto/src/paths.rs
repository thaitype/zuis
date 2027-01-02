//! Where the sockets of a runner are (@ref RUNNER-1).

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

/// The folder in a runtime for what must not outlive it: the sockets of the
/// runner and of Herdr, the tokens. It is a tmpfs; no socket lives under the
/// home (@ref DOCKER-2).
pub const RUNTIME_DIR: &str = "/run/zuis";

/// The socket of the runner inside a runtime, for a send and an interrupt, given to the bot's
/// `zuis` in `ZUIS_URL` as `unix:/run/zuis/runner.sock`.
pub const RUNNER_SOCKET: &str = "/run/zuis/runner.sock";

/// What `ZUIS_URL` is for the bot's `zuis` inside a runtime: the runner's socket.
pub fn runner_url_in_runtime() -> String {
    format!("unix:{RUNNER_SOCKET}")
}

/// The route on the node's socket that a runner connects to, as a WebSocket.
pub const RUNNER_ROUTE: &str = "/v1/runner";

/// The settings of a runner, all in its environment. The first four are
/// required; the token is read from the file, never from the environment.
pub const BOT_VAR: &str = "ZUIS_BOT";
pub const NODE_URL_VAR: &str = "ZUIS_NODE_URL";
pub const TOKEN_FILE_VAR: &str = "ZUIS_TOKEN_FILE";
/// What the bot's `zuis` reads the address from.
pub const URL_VAR: &str = "ZUIS_URL";
/// The zuis home in the runtime, such as `/home/zuis/.zuis`: the volume.
pub const HOME_VAR: &str = "ZUIS_HOME";
/// Optional, for tests: where the runtime folder is. The default is
/// [`RUNTIME_DIR`].
pub const RUNTIME_DIR_VAR: &str = "ZUIS_RUNTIME_DIR";

/// The one Herdr session of a runtime.
pub const HERDR_SESSION: &str = "zuis";

/// Where a runner reads its token: a file for each bot in a folder.
pub fn token_file(label: &str) -> PathBuf {
    Path::new(RUNTIME_DIR).join("tokens").join(label)
}

/// The home of a bot, under the zuis home of the runtime:
/// `<zuis_home>/node/bots/<bot>` (@ref DOCKER-1).
pub fn home_of(zuis_home: &Path, bot: &str) -> PathBuf {
    zuis_home.join("node").join("bots").join(bot)
}

/// The folder of the hook logs: `<zuis_home>/node/state/sessions`.
pub fn hook_dir(zuis_home: &Path) -> PathBuf {
    zuis_home.join("node").join("state").join("sessions")
}

/// The log of the Herdr server of the runtime.
pub fn herdr_log(zuis_home: &Path) -> PathBuf {
    zuis_home.join("node").join("state").join("herdr.log")
}

/// Where the folder of Herdr's session lives: its sockets are under the
/// runtime folder and never under the home.
pub fn herdr_session_dir(runtime_dir: &Path, session: &str) -> PathBuf {
    runtime_dir.join("herdr").join(session)
}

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
