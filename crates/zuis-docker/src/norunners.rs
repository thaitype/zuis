//! A stand-in link until zuisd accepts runners (R3c replaces it).

use std::time::Duration;

use async_trait::async_trait;
use zuis_core::{BotName, CoreError};
use zuis_runner_proto::calls::{PrepareReq, ProvisionReq, ProvisionRes};

use crate::link::RunnerLink;

/// The link of a node that does not accept runners yet: no runner ever says hello, so a start
/// stops its container and says `start_timeout` at once.
pub struct NoRunners;

#[async_trait]
impl RunnerLink for NoRunners {
    fn arm(&self, _bot: &BotName) {}
    async fn wait_hello(&self, _bot: &BotName, _wait: Duration) -> bool {
        false
    }
    async fn provision(
        &self,
        _bot: &BotName,
        _req: ProvisionReq,
    ) -> Result<ProvisionRes, CoreError> {
        Err(CoreError::new(
            zuis_core::ErrorCode::EngineUnavailable,
            "no runner is connected",
        ))
    }
    async fn prepare(&self, _bot: &BotName, _req: PrepareReq) -> Result<(), CoreError> {
        Err(CoreError::new(
            zuis_core::ErrorCode::EngineUnavailable,
            "no runner is connected",
        ))
    }
}
