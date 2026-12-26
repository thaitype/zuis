//! What the Docker runtime needs of the connection with the runner in a container. The node's
//! side of the runner protocol (R3c) implements it; the tests use a fake.

use std::time::Duration;

use async_trait::async_trait;
use zuis_core::{BotName, CoreError};
use zuis_runner_proto::calls::{PrepareReq, ProvisionReq, ProvisionRes};

#[async_trait]
pub trait RunnerLink: Send + Sync {
    /// Starts watching for the `bot.hello` of this bot's next runner. Called before the container
    /// starts, so that a hello that comes at once is not missed.
    fn arm(&self, bot: &BotName);
    /// Waits for a `bot.hello` since the last `arm`. `false` when `wait` passes without one.
    /// The wait is on the wall clock.
    async fn wait_hello(&self, bot: &BotName, wait: Duration) -> bool;
    /// `bot.provision`: the first start only (PRN-10 refuses a home that has files).
    async fn provision(&self, bot: &BotName, req: ProvisionReq) -> Result<ProvisionRes, CoreError>;
    /// `bot.prepare`: at every start, before the agent.
    async fn prepare(&self, bot: &BotName, req: PrepareReq) -> Result<(), CoreError>;
}
