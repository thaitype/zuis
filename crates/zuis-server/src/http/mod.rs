//! The HTTP API. It turns each request into a [`Command`] and the result back
//! into JSON; every rule about bots lives in the core.

mod audit;
mod clients;
mod error;
mod events;
mod guard;
mod oidc;
mod routes;
mod session;
mod token;
mod ui;

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{RwLock, watch};
use zuis_core::terminal::TerminalEngine;
use zuis_core::{Caller, Command, CommandOutput, Context, Core, CoreError, ErrorCode};

use crate::auth::Auth;
use crate::logs::Logs;

pub use error::status_of;
pub use guard::HostRule;
pub use routes::{openapi, router};
pub use ui::Ui;

tokio::task_local! {
    /// Who is calling, for the commands that the request's task runs.
    static CALLER: Caller;
}

pub struct App {
    core: Arc<Core>,
    engines: Vec<Arc<dyn TerminalEngine>>,
    hosts: HostRule,
    auth: Auth,
    logs: Arc<Logs>,
    /// `ZUIS_PUBLIC_URL`, as the base of the token URL.
    public_url: Option<String>,
    ui: Ui,
    /// Turns true when zuisd is on its way out: open sockets then close.
    closing: watch::Sender<bool>,
    /// Read-held by every command that runs.
    running: Arc<RwLock<()>>,
}

impl App {
    pub fn new(
        core: Core,
        engines: Vec<Arc<dyn TerminalEngine>>,
        hosts: HostRule,
        auth: Auth,
        logs: Arc<Logs>,
    ) -> Self {
        Self {
            core: Arc::new(core),
            engines,
            hosts,
            auth,
            logs,
            public_url: None,
            ui: Ui::default(),
            closing: watch::Sender::new(false),
            running: Arc::default(),
        }
    }

    /// The address people use (`ZUIS_PUBLIC_URL`), which `/v1/auth/status` gives.
    pub fn with_public_url(mut self, url: Option<String>) -> Self {
        self.public_url = url;
        self
    }

    pub fn with_ui(mut self, ui: Ui) -> Self {
        self.ui = ui;
        self
    }

    /// Before the first request: see [`Core::start_queue`].
    pub async fn start_queue(&self) -> Result<(), CoreError> {
        self.core.start_queue().await
    }

    /// Runs a command in a task of its own, so a client that goes away cannot
    /// cut it off half done. A start would otherwise lose its new session id.
    async fn execute(&self, command: Command) -> Result<CommandOutput, CoreError> {
        let core = Arc::clone(&self.core);
        let running = Arc::clone(&self.running).read_owned().await;
        let caller = CALLER.try_with(Clone::clone).unwrap_or(Caller::Local);
        let task = tokio::spawn(async move {
            let _running = running;
            let context = Context { caller };
            core.execute(&context, command).await
        });
        task.await.unwrap_or_else(|e| {
            Err(CoreError::new(
                ErrorCode::Internal,
                format!("the command failed: {e}"),
            ))
        })
    }

    /// Ends what would otherwise stay open for as long as its client likes.
    pub fn close_sockets(&self) {
        self.closing.send_replace(true);
    }

    /// Waits for the commands that are running, up to `limit`. Returns whether
    /// all of them finished.
    pub async fn drain(&self, limit: Duration) -> bool {
        tokio::time::timeout(limit, self.running.write())
            .await
            .is_ok()
    }
}

const VIA_RUNNER: &str = "runner";

fn from_runner(bot: &zuis_core::BotName) -> Caller {
    Caller::Client {
        via: VIA_RUNNER.into(),
        actor: Some(bot.to_string()),
    }
}

fn failed(failure: error::Failure) -> zuis_runner_proto::calls::SendRes {
    let (status, error) = failure.into_parts();
    zuis_runner_proto::calls::SendRes {
        status: status.as_u16(),
        body: serde_json::to_value(zuis_api::ErrorEnvelope { error }).unwrap_or_default(),
    }
}

/// What a runner asks for is what the API does, asked by the bot that has the
/// runner: the same commands, with the same answers, as `status` and body.
#[async_trait::async_trait]
impl crate::runner::RunnerSends for App {
    async fn send(
        &self,
        from: &zuis_core::BotName,
        request: zuis_runner_proto::calls::SendReq,
    ) -> zuis_runner_proto::calls::SendRes {
        use axum::http::StatusCode;
        let to = match zuis_core::BotName::new(request.to) {
            Ok(to) => to,
            Err(e) => return failed(e.into()),
        };
        let mode = match request.mode.as_deref().map(routes::mode).transpose() {
            Ok(mode) => mode,
            Err(e) => return failed(e.into()),
        };
        let command = Command::SendMessage {
            bot: to,
            text: request.text,
            from_bot: Some(from.clone()),
            mode,
        };
        let caller = from_runner(from);
        match CALLER.scope(caller, self.execute(command)).await {
            Ok(CommandOutput::Sent(sent)) => match routes::send_result(sent) {
                Ok(result) => zuis_runner_proto::calls::SendRes {
                    status: StatusCode::OK.as_u16(),
                    body: serde_json::to_value(result).unwrap_or_default(),
                },
                Err(failure) => failed(failure),
            },
            Ok(_) => failed(error::Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "the send gave an unexpected result",
            )),
            Err(e) => failed(e.into()),
        }
    }

    async fn interrupt(
        &self,
        from: &zuis_core::BotName,
        request: zuis_runner_proto::calls::InterruptReq,
    ) -> zuis_runner_proto::calls::SendRes {
        use axum::http::StatusCode;
        let to = request.to;
        let res = match zuis_core::BotName::new(to.clone()) {
            Err(e) => failed(e.into()),
            Ok(bot) => {
                let caller = from_runner(from);
                let command = Command::Interrupt { bot };
                match CALLER.scope(caller, self.execute(command)).await {
                    Ok(CommandOutput::KeysSent) => zuis_runner_proto::calls::SendRes {
                        status: StatusCode::NO_CONTENT.as_u16(),
                        body: serde_json::Value::Null,
                    },
                    Ok(_) => failed(error::Failure::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "internal",
                        "the interrupt gave an unexpected result",
                    )),
                    Err(e) => failed(e.into()),
                }
            }
        };
        // No handler of the API was reached, so the row is written here.
        let outcome = match res.status {
            204 => "ok".to_owned(),
            status => format!("failed:{status}"),
        };
        self.auth
            .audit(&zuis_store::auth::Audit {
                at: crate::auth::unix_now(),
                via: VIA_RUNNER.to_owned(),
                actor: Some(from.to_string()),
                action: format!("POST /v1/bots/{{name}}/interrupt (from {from})"),
                target: Some(to),
                size: None,
                outcome,
            })
            .await;
        res
    }
}
