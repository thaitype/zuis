//! What a runner is told when it starts, by its environment (@ref RUNNER-1). The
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
    /// The zuis home of the runtime: the volume.
    pub zuis_home: PathBuf,
    /// The home of the bot: `<zuis_home>/node/bots/<bot>`.
    pub home: PathBuf,
    /// The hook logs: `<zuis_home>/node/state/sessions`.
    pub hook_dir: PathBuf,
    /// The runtime folder: the sockets of the runner and of Herdr.
    pub runtime_dir: PathBuf,
    pub runner_socket: PathBuf,
    /// Where the user's config is, which Herdr reads.
    pub config_home: PathBuf,
    pub user_home: Option<PathBuf>,
    pub herdr_session: String,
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
        let bot = var(env, paths::BOT_VAR)?;
        let node = NodeUrl::parse(&var(env, paths::NODE_URL_VAR)?)?;
        let token_file = PathBuf::from(var(env, paths::TOKEN_FILE_VAR)?);
        let zuis_home = PathBuf::from(var(env, paths::HOME_VAR)?);
        if !zuis_home.is_absolute() {
            return Err(format!("{} must be an absolute path", paths::HOME_VAR));
        }
        let user_home = env("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
        let config_home = env("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| user_home.as_ref().map(|h| h.join(".config")))
            .ok_or("neither XDG_CONFIG_HOME nor HOME is set")?;
        let runtime_dir = env(paths::RUNTIME_DIR_VAR)
            .filter(|v| !v.is_empty())
            .map_or_else(|| paths::RUNTIME_DIR.into(), PathBuf::from);
        Ok(Self {
            home: paths::home_of(&zuis_home, &bot),
            hook_dir: paths::hook_dir(&zuis_home),
            runner_socket: runtime_dir.join("runner.sock"),
            bot,
            node,
            token_file,
            zuis_home,
            runtime_dir,
            config_home,
            user_home,
            herdr_session: paths::HERDR_SESSION.into(),
            backoff: Backoff::standard(),
            // Above the longest Send now: an answer that is given up is a
            // message sent twice.
            send_wait: Duration::from_secs(180),
        })
    }
}
