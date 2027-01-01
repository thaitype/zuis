//! What the Docker runtime needs of the connection with the runner in a container. The node's
//! side of the runner protocol (R3c) implements it; the tests use a fake.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use zuis_core::terminal::{AgentKind, SessionStore, TerminalEngine};
use zuis_core::{BotFiles, BotName, CoreError};
use zuis_runner_proto::calls::{PrepareReq, PrepareRes, ProvisionReq, ProvisionRes};

#[async_trait]
pub trait RunnerLink: Send + Sync {
    /// Why no runner can connect to this node, if that is so: the runtime is
    /// unavailable with this reason, and a start or a provision says it.
    fn runner_unavailable(&self) -> Option<String> {
        None
    }
    /// Why the runner of this bot was refused, if it was, such as for another protocol or
    /// version: a start that gets no hello says it.
    fn refusal(&self, _bot: &BotName) -> Option<String> {
        None
    }
    /// Starts watching for the `bot.hello` of this bot's next runner. Called before the container
    /// starts, so that a hello that comes at once is not missed.
    fn arm(&self, bot: &BotName);
    /// Waits for a `bot.hello` since the last `arm`. `false` when `wait` passes without one.
    /// The wait is on the wall clock.
    async fn wait_hello(&self, bot: &BotName, wait: Duration) -> bool;
    /// `bot.provision`: the first start only (@ref PRN-10 refuses a home that has files).
    async fn provision(&self, bot: &BotName, req: ProvisionReq) -> Result<ProvisionRes, CoreError>;
    /// `bot.prepare`: at every start, before the agent.
    async fn prepare(&self, bot: &BotName, req: PrepareReq) -> Result<PrepareRes, CoreError>;
    /// The bot's terminal, through its runner. Every call is `Unavailable` while no runner is
    /// connected.
    fn engine(&self, bot: &BotName) -> Arc<dyn TerminalEngine>;
    /// The bot's files, through its runner.
    fn files(&self, bot: &BotName) -> Arc<dyn BotFiles>;
    /// The kind's reader of the bot's conversations, run by its runner. `hook_log` is the path of
    /// the bot's hook log in the container.
    fn sessions(
        &self,
        bot: &BotName,
        kind: &Arc<dyn AgentKind>,
        hook_log: PathBuf,
    ) -> Option<Arc<dyn SessionStore>>;
}
