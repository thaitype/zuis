//! The runner: the program inside a runtime that gives zuisd a bot's terminal
//! and files (RUNNER-1).

pub mod config;
pub mod dispatcher;
pub mod herdr;
pub mod link;
pub mod prepare;
pub mod send_socket;

use std::sync::Arc;

use zuis_core::terminal::{KindTable, TerminalEngine};
use zuis_runner_proto::paths::NodeUrl;

pub use config::Config;
pub use dispatcher::{Dispatcher, Setup};
pub use link::{Backoff, LinkConfig, Outbox, SendError};

/// The kinds of agent a runner knows: the ones zuisd knows.
pub fn kinds() -> KindTable {
    KindTable::new(vec![
        Arc::new(zuis_claude::ClaudeCode::new()),
        Arc::new(zuis_grok::Grok::new()),
    ])
}

/// Runs until it is stopped: the link to the node and the send socket.
pub async fn run(config: Config, engine: Arc<dyn TerminalEngine>) -> Result<(), String> {
    let socket = match &config.node {
        NodeUrl::Unix(path) => path.clone(),
        other => other.refuse_unserved().map(Into::into)?,
    };
    let dispatcher = Arc::new(Dispatcher::new(
        Setup {
            bot: config.bot.clone(),
            home: config.home.clone(),
            hook_dir: config.hook_dir.clone(),
            user_home: config.user_home.clone(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        engine,
        kinds(),
    ));
    let outbox = Arc::new(Outbox::default());
    let listener = send_socket::bind(&config.runner_socket)
        .map_err(|e| format!("cannot listen on {}: {e}", config.runner_socket.display()))?;
    tokio::spawn(send_socket::serve(
        listener,
        config.bot.clone(),
        outbox.clone(),
        config.send_wait,
    ));
    let link = LinkConfig {
        socket,
        token_file: config.token_file.clone(),
        uid: rustix::process::geteuid().as_raw(),
        backoff: config.backoff.clone(),
    };
    link::run(link, dispatcher, outbox).await;
    Ok(())
}
