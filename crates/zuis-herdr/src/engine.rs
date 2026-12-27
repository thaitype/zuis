use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};
use zuis_core::terminal::{
    BotLabel, EngineError, EngineInfo, EngineKind, Found, SessionRef, SessionSpec, StateHint,
    TerminalEngine, command_line, only_a_shell,
};
use zuis_core::{Input, PaneSize, ScreenRequest, ScreenText};

use crate::config::HerdrConfig;
use crate::keys::{Sent, sent};
use crate::{ENGINE, client, resize, server, wire};

pub struct HerdrEngine {
    config: HerdrConfig,
    /// What zuis resized, by pane: the layout of a pane does not say it. It is
    /// kept in memory only.
    resized: Mutex<HashMap<String, Resized>>,
}

#[derive(Clone)]
struct Resized {
    terminal: String,
    size: PaneSize,
}

const POLL: Duration = Duration::from_millis(100);
/// A started server answers within milliseconds; this is for a loaded host.
const SERVER_WAIT: Duration = Duration::from_secs(5);

fn refused(code: &str, message: impl Into<String>) -> EngineError {
    EngineError::Rejected {
        code: code.into(),
        message: message.into(),
    }
}

fn same_directory(a: &str, b: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    real(Path::new(a)) == real(b)
}

fn names(processes: &[wire::Process]) -> Vec<String> {
    processes.iter().map(|p| p.name.clone()).collect()
}

fn is_shell(processes: &[wire::Process]) -> bool {
    only_a_shell(&names(processes))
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
        Self {
            config,
            resized: Mutex::default(),
        }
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

    async fn look(&self, pane: &str) -> Result<Found, EngineError> {
        let result = self.call("pane.get", json!({ "pane_id": pane })).await?;
        let info: wire::PaneInfo = client::read(result)?;
        let processes = self.processes(pane).await?;
        Ok(Found {
            session: SessionRef(info.pane.pane_id),
            foreground: names(&processes),
            agent: info.pane.agent,
            hint: hint(&info.pane.agent_status),
        })
    }

    async fn new_pane(&self, spec: &SessionSpec) -> Result<String, EngineError> {
        let params = json!({ "cwd": spec.cwd, "focus": false });
        let reply: wire::WorkspaceCreated =
            client::read(self.call("workspace.create", params).await?)?;
        let pane = reply.root_pane.pane_id;
        let params = json!({ "pane_id": pane, "label": spec.label.0 });
        if let Err(e) = self.pane_action("pane.rename", params).await {
            self.discard(&pane).await;
            return Err(e);
        }
        Ok(pane)
    }

    /// Closes a pane that was made for a start that cannot go on.
    async fn discard(&self, pane: &str) {
        // The start already failed; that error is the one worth reporting.
        let _ = self
            .pane_action("pane.close", json!({ "pane_id": pane }))
            .await;
    }

    async fn shell_in(&self, pane: &str) -> Result<Vec<wire::Process>, EngineError> {
        let began = Instant::now();
        loop {
            let processes = self.processes(pane).await?;
            if is_shell(&processes) {
                return Ok(processes);
            }
            if began.elapsed() >= self.config.shell_wait {
                return Err(refused("no_shell", "no shell appeared in the new pane"));
            }
            sleep(POLL).await;
        }
    }

    /// The shell of a pane left from an earlier start, if a command can be typed
    /// there as it is (@ref HERDR-2).
    async fn old_shell(&self, pane: &str, home: &Path) -> Result<Vec<wire::Process>, EngineError> {
        let processes = self.processes(pane).await?;
        if !is_shell(&processes) {
            return Err(refused("pane_busy", "the bot's pane is not at a shell"));
        }
        let elsewhere = processes
            .iter()
            .any(|p| p.cwd.as_deref().is_none_or(|c| !same_directory(c, home)));
        if elsewhere {
            return Err(refused(
                "wrong_directory",
                "the shell in the bot's pane is not in its home; stop the bot, then start it",
            ));
        }
        Ok(processes)
    }

    async fn pane_info(&self, pane: &str) -> Result<wire::Pane, EngineError> {
        let result = self.call("pane.get", json!({ "pane_id": pane })).await?;
        let info: wire::PaneInfo = client::read(result)?;
        Ok(info.pane)
    }

    fn resized(&self) -> MutexGuard<'_, HashMap<String, Resized>> {
        self.resized.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The size zuis set, while it still holds: the pane has the same terminal,
    /// and its rows are those (an attached herdr window takes the size back).
    async fn size_set(&self, pane: &str) -> Result<Option<PaneSize>, EngineError> {
        let Some(set) = self.resized().get(pane).cloned() else {
            return Ok(None);
        };
        let now = self.pane_info(pane).await?;
        if now.terminal_id.as_deref() != Some(&set.terminal) {
            self.resized().remove(pane);
            return Ok(None);
        }
        let rows = now.scroll.map(|s| s.viewport_rows);
        Ok((rows.is_none_or(|rows| rows == set.size.rows)).then_some(set.size))
    }

    async fn pane_action(&self, method: &str, params: Value) -> Result<(), EngineError> {
        self.call(method, params).await.map(drop)
    }
}

impl HerdrEngine {
    async fn press(
        &self,
        session: &SessionRef,
        names: &mut Vec<String>,
    ) -> Result<(), EngineError> {
        if names.is_empty() {
            return Ok(());
        }
        let params = json!({ "pane_id": session.0, "keys": std::mem::take(names) });
        self.pane_action("pane.send_keys", params).await
    }

    async fn type_text(&self, session: &SessionRef, text: &mut String) -> Result<(), EngineError> {
        if text.is_empty() {
            return Ok(());
        }
        let params = json!({ "pane_id": session.0, "text": std::mem::take(text) });
        self.pane_action("pane.send_text", params).await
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

    async fn ensure_running(&self) -> Result<(), EngineError> {
        let Err(down) = self.check().await else {
            return Ok(());
        };
        // Only an unreachable server is started; one that answers oddly or
        // slowly is there.
        let (EngineError::Unavailable(_) | EngineError::NoServer(_), Some(session)) =
            (&down, &self.config.spawn)
        else {
            return Err(down);
        };
        server::spawn(&self.config, session)
            .map_err(|e| EngineError::Unavailable(format!("cannot start herdr: {e}")))?;
        let began = Instant::now();
        loop {
            sleep(POLL).await;
            match self.check().await {
                Ok(_) => return Ok(()),
                Err(e) if began.elapsed() >= SERVER_WAIT => return Err(e),
                Err(_) => {}
            }
        }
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

    async fn start_session(&self, spec: &SessionSpec) -> Result<Found, EngineError> {
        let line = command_line(&spec.env, &spec.env_from_file, &spec.argv)
            .map_err(|e| refused("invalid_command", e.message))?;
        let mut panes = self.find(&spec.label).await?;
        let (pane, processes) = match panes.len() {
            0 => {
                let pane = self.new_pane(spec).await?;
                match self.shell_in(&pane).await {
                    Ok(processes) => (pane, processes),
                    Err(e) => {
                        self.discard(&pane).await;
                        return Err(e);
                    }
                }
            }
            1 => {
                let pane = panes.remove(0).session.0;
                let processes = self.old_shell(&pane, &spec.cwd).await?;
                (pane, processes)
            }
            _ => return Err(refused("ambiguous", "two panes have the bot's label")),
        };
        let params = json!({ "pane_id": pane, "text": line, "keys": ["Enter"] });
        self.pane_action("pane.send_input", params).await?;
        Ok(Found {
            session: SessionRef(pane),
            foreground: names(&processes),
            agent: None,
            hint: StateHint::Unknown,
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

    async fn send_keys(&self, session: &SessionRef, keys: &[Input]) -> Result<(), EngineError> {
        // Neighbours of one kind go in one call, and the calls keep the order.
        let mut names = Vec::new();
        let mut text = String::new();
        for input in keys {
            match sent(input) {
                Sent::Name(name) => {
                    self.type_text(session, &mut text).await?;
                    names.push(name);
                }
                Sent::Text(more) => {
                    self.press(session, &mut names).await?;
                    text.push_str(&more);
                }
            }
        }
        self.press(session, &mut names).await?;
        self.type_text(session, &mut text).await
    }

    async fn resize(&self, session: &SessionRef, size: PaneSize) -> Result<(), EngineError> {
        let terminal = self
            .pane_info(&session.0)
            .await?
            .terminal_id
            .ok_or_else(|| refused("no_terminal", "the pane has no terminal id"))?;
        resize::once(&self.config, &terminal, size).await?;
        let set = Resized { terminal, size };
        self.resized().insert(session.0.clone(), set);
        Ok(())
    }

    async fn peek(
        &self,
        session: &SessionRef,
        request: &ScreenRequest,
    ) -> Result<ScreenText, EngineError> {
        // Rows that are drawn again must stay as wide as the pane: only plain
        // text joins the wrapped ones.
        let source = match (request.visible, request.ansi) {
            (true, _) => "visible",
            (false, true) => "recent",
            (false, false) => "recent_unwrapped",
        };
        let mut params = json!({
            "pane_id": session.0,
            "source": source,
            "format": if request.ansi { "ansi" } else { "text" },
        });
        if !request.visible {
            params["lines"] = json!(request.lines);
        }
        let reply: wire::PaneRead = client::read(self.call("pane.read", params).await?)?;
        let size = match request.size {
            false => None,
            true => match self.size_set(&session.0).await? {
                Some(size) => Some(size),
                None => {
                    let params = json!({ "pane_id": session.0 });
                    let reply: wire::PaneLayout =
                        client::read(self.call("pane.layout", params).await?)?;
                    reply.size_of(&session.0)
                }
            },
        };
        Ok(ScreenText {
            text: reply.read.text,
            size,
        })
    }
}
