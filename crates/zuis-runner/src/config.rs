//! What a runner is told when it starts, by its environment (RUNNER-1). The
//! token is read from a file, never from here.

use std::path::PathBuf;
use std::time::Duration;

use zuis_runner_proto::paths::{self, NodeUrl};

use crate::link::Backoff;

#[derive(Debug, Clone)]
pub struct Config {
    pub bot: String,
    pub node: NodeUrl,
    pub token_file: PathBuf,
    pub runner_socket: PathBuf,
    /// The home of the bot inside the runtime.
    pub home: PathBuf,
    pub hook_dir: PathBuf,
    /// Where Herdr's own files go, and the runner's.
    pub state_dir: PathBuf,
    pub config_home: PathBuf,
    pub herdr_session: String,
    pub user_home: Option<PathBuf>,
    pub backoff: Backoff,
    /// How long the runner waits for the node to answer a send.
    pub send_wait: Duration,
}

fn var(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Result<String, String> {
    env(name)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("{name} is not set"))
}

impl Config {
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let bot = var(env, "ZUIS_BOT")?;
        let node = NodeUrl::parse(&var(env, paths::NODE_URL_VAR)?)?;
        let user_home = env("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
        let state_dir =
            env("ZUIS_RUNNER_STATE").map_or_else(|| "/var/lib/zuis".into(), PathBuf::from);
        let config_home = env("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| user_home.as_ref().map(|h| h.join(".config")))
            .ok_or("neither XDG_CONFIG_HOME nor HOME is set")?;
        Ok(Self {
            bot,
            node,
            token_file: PathBuf::from(var(env, paths::TOKEN_FILE_VAR)?),
            runner_socket: env(paths::RUNNER_SOCKET_VAR)
                .filter(|v| !v.is_empty())
                .map_or_else(|| paths::RUNNER_SOCKET.into(), PathBuf::from),
            home: PathBuf::from(var(env, "ZUIS_HOME_DIR")?),
            hook_dir: env("ZUIS_HOOK_DIR")
                .filter(|v| !v.is_empty())
                .map_or_else(|| state_dir.join("hooks"), PathBuf::from),
            state_dir,
            config_home,
            herdr_session: env("ZUIS_HERDR_SESSION")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "zuis".into()),
            user_home,
            backoff: Backoff::standard(),
            send_wait: Duration::from_secs(60),
        })
    }
}
