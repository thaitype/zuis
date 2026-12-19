use async_trait::async_trait;
use serde_json::{Value, json};
use zuis_core::Key;
use zuis_core::terminal::{
    BotLabel, EngineError, EngineInfo, EngineKind, Found, SessionRef, SessionSpec, StateHint,
    TerminalEngine,
};

use crate::config::HerdrConfig;
use crate::keys::herdr_name;
use crate::{ENGINE, client, wire};

pub struct HerdrEngine {
    config: HerdrConfig,
}

fn hint(status: &str) -> StateHint {
    match status {
        // "done" is idle that nobody has looked at yet.
        "idle" | "done" => StateHint::Idle,
        "working" => StateHint::Working,
        "blocked" => StateHint::Blocked,
        _ => StateHint::Unknown,
    }
}

impl HerdrEngine {
    pub fn new(config: HerdrConfig) -> Self {
        Self { config }
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, EngineError> {
        client::call(&self.config.socket, self.config.timeout, method, params).await
    }

    async fn processes(&self, pane: &str) -> Result<Vec<wire::Process>, EngineError> {
        let result = self
            .call("pane.process_info", json!({ "pane_id": pane }))
            .await?;
        let info: wire::ProcessInfo = client::read(result)?;
        Ok(info.process_info.foreground_processes)
    }

    /// One pane as it is now.
    async fn look(&self, pane: &str) -> Result<Found, EngineError> {
        let result = self.call("pane.get", json!({ "pane_id": pane })).await?;
        let info: wire::PaneInfo = client::read(result)?;
        let processes = self.processes(pane).await?;
        Ok(Found {
            session: SessionRef(info.pane.pane_id),
            foreground: processes.into_iter().map(|p| p.name).collect(),
            agent: info.pane.agent,
            hint: hint(&info.pane.agent_status),
        })
    }

    async fn pane_action(&self, method: &str, params: Value) -> Result<(), EngineError> {
        self.call(method, params).await.map(drop)
    }
}

#[async_trait]
impl TerminalEngine for HerdrEngine {
    fn kind(&self) -> EngineKind {
        ENGINE
    }

    async fn check(&self) -> Result<EngineInfo, EngineError> {
        let pong: wire::Pong = client::read(self.call("ping", json!({})).await?)?;
        Ok(EngineInfo {
            version: pong.version,
        })
    }

    async fn find(&self, label: &BotLabel) -> Result<Vec<Found>, EngineError> {
        let list: wire::PaneList = client::read(self.call("pane.list", json!({})).await?)?;
        let mut found = Vec::new();
        for pane in list.panes {
            if pane.label.as_deref() != Some(&label.0) {
                continue;
            }
            match self.look(&pane.pane_id).await {
                Ok(pane) => found.push(pane),
                // Closed since the list was made.
                Err(EngineError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(found)
    }

    async fn start_session(&self, _spec: &SessionSpec) -> Result<Found, EngineError> {
        Err(EngineError::Rejected {
            code: "unsupported".into(),
            message: "starting is not built yet".into(),
        })
    }

    async fn stop_session(&self, session: &SessionRef) -> Result<(), EngineError> {
        self.pane_action("pane.close", json!({ "pane_id": session.0 }))
            .await
    }

    async fn submit(&self, session: &SessionRef, text: &str) -> Result<(), EngineError> {
        // One call, so the program gets the text as a single paste.
        let params = json!({ "pane_id": session.0, "text": text, "keys": ["Enter"] });
        self.pane_action("pane.send_input", params).await
    }

    async fn send_keys(&self, session: &SessionRef, keys: &[Key]) -> Result<(), EngineError> {
        let names: Vec<String> = keys.iter().copied().map(herdr_name).collect();
        let params = json!({ "pane_id": session.0, "keys": names });
        self.pane_action("pane.send_keys", params).await
    }

    async fn peek(&self, session: &SessionRef, lines: u16) -> Result<String, EngineError> {
        let params = json!({
            "pane_id": session.0,
            "source": "recent_unwrapped",
            "lines": lines,
            "format": "text",
        });
        let reply: wire::PaneRead = client::read(self.call("pane.read", params).await?)?;
        Ok(reply.read.text)
    }
}
