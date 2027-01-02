//! A zuisd that kills itself at one step of a delivery, for `tests/queue_herdr.rs`.
//! It is no part of zuisd: the program that is shipped has no such switch.
//!
//! usage: crash <herdr socket> <step> <text>

use std::future::pending;
use std::io::Write;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use zuis_core::terminal::{
    BotLabel, EngineError, EngineInfo, EngineKind, Found, SessionRef, SessionSpec, TerminalEngine,
};
use zuis_core::{
    Added, BotName, CancelReason, CoreError, Input, Key, NewMessage, Outcome, PaneSize, Queued,
    ScreenRequest, ScreenText, SendQueue,
};
use zuis_server::daemon::{Dirs, Options, Wrap, prepare_wrapped};

static STEP: OnceLock<(String, String)> = OnceLock::new();

/// SIGKILL, so that nothing is tidied up.
fn die_at(step: &str) {
    if STEP.get().is_some_and(|(at, _)| at == step) {
        let me = rustix::process::getpid();
        let _ = rustix::process::kill_process(me, rustix::process::Signal::KILL);
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn is_the_text(text: &str) -> bool {
    STEP.get().is_some_and(|(_, wanted)| text.contains(wanted))
}

struct Engine(Arc<dyn TerminalEngine>);

#[async_trait]
impl TerminalEngine for Engine {
    fn kind(&self) -> EngineKind {
        self.0.kind()
    }

    async fn check(&self) -> Result<EngineInfo, EngineError> {
        self.0.check().await
    }

    async fn ensure_running(&self) -> Result<(), EngineError> {
        self.0.ensure_running().await
    }

    async fn find(&self, label: &BotLabel) -> Result<Vec<Found>, EngineError> {
        self.0.find(label).await
    }

    async fn start_session(&self, spec: &SessionSpec) -> Result<Found, EngineError> {
        let found = self.0.start_session(spec).await;
        if STEP.get().is_some_and(|(at, _)| at == "starting") {
            // Time for a message to be queued behind the start.
            tokio::time::sleep(Duration::from_secs(3)).await;
            die_at("starting");
        }
        found
    }

    async fn stop_session(&self, session: &SessionRef) -> Result<(), EngineError> {
        self.0.stop_session(session).await
    }

    async fn submit(&self, session: &SessionRef, text: &str) -> Result<(), EngineError> {
        let typed = self.0.submit(session, text).await;
        if is_the_text(text) {
            die_at("typed");
        }
        typed
    }

    async fn send_keys(&self, session: &SessionRef, keys: &[Input]) -> Result<(), EngineError> {
        let sent = self.0.send_keys(session, keys).await;
        if keys.contains(&Input::Key(Key::Escape)) {
            die_at("interrupted");
        }
        if keys.contains(&Input::Key(Key::Ctrl('c'))) {
            die_at("cleared");
        }
        sent
    }

    async fn resize(&self, session: &SessionRef, size: PaneSize) -> Result<(), EngineError> {
        self.0.resize(session, size).await
    }

    async fn peek(
        &self,
        session: &SessionRef,
        request: &ScreenRequest,
    ) -> Result<ScreenText, EngineError> {
        self.0.peek(session, request).await
    }
}

struct Queue(Arc<dyn SendQueue>);

#[async_trait]
impl SendQueue for Queue {
    async fn add(&self, message: &NewMessage) -> Result<Added, CoreError> {
        let added = self.0.add(message).await;
        if is_the_text(&message.text) {
            die_at("added");
        }
        added
    }

    async fn list(&self, bot: &BotName) -> Result<Vec<Queued>, CoreError> {
        self.0.list(bot).await
    }

    async fn places(&self, bot: &BotName) -> Result<Vec<(i64, bool)>, CoreError> {
        self.0.places(bot).await
    }

    async fn bots(&self) -> Result<Vec<BotName>, CoreError> {
        self.0.bots().await
    }

    async fn take(&self, bot: &BotName) -> Result<Option<Queued>, CoreError> {
        let taken = self.0.take(bot).await;
        if let Ok(Some(message)) = &taken
            && is_the_text(&message.text)
        {
            die_at("taken");
        }
        taken
    }

    async fn put_back(&self, id: i64) -> Result<(), CoreError> {
        self.0.put_back(id).await
    }

    async fn finish(&self, id: i64, outcome: Outcome) -> Result<(), CoreError> {
        die_at("finishing");
        let finished = self.0.finish(id, outcome).await;
        die_at("finished");
        finished
    }

    async fn delete(&self, bot: &BotName, id: i64) -> Result<bool, CoreError> {
        self.0.delete(bot, id).await
    }

    async fn move_before(
        &self,
        bot: &BotName,
        id: i64,
        before: Option<i64>,
    ) -> Result<bool, CoreError> {
        self.0.move_before(bot, id, before).await
    }

    async fn cancel_all(&self, bot: &BotName, reason: CancelReason) -> Result<usize, CoreError> {
        // Only a cancel with something to cancel: a start makes one too.
        let waits = !self.0.list(bot).await?.is_empty();
        if waits {
            die_at("cancelling");
        }
        let cancelled = self.0.cancel_all(bot, reason).await;
        if waits {
            die_at("cancelled");
        }
        cancelled
    }

    async fn recover(&self) -> Result<usize, CoreError> {
        self.0.recover().await
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [socket, step, text] = args.as_slice() else {
        return Err("usage: crash <herdr socket> <step> <text>".into());
    };
    let _ = STEP.set((step.clone(), text.clone()));
    let mut options = Options {
        listen: "127.0.0.1:0".parse()?,
        herdr_socket: Some(socket.into()),
        start_herdr: false,
        ..Options::default()
    };
    options.auth.enabled = false;
    // No Docker in these tests.
    options.docker.host = Some("unix:///nonexistent".into());
    let dirs = Dirs::from_env(|name| std::env::var_os(name))?;
    let wrap = Wrap {
        engine: |engine| Arc::new(Engine(engine)),
        queue: |queue| Arc::new(Queue(queue)),
    };
    let owner = rustix::process::geteuid().as_raw();
    let daemon = prepare_wrapped(&options, &dirs, owner, wrap).await?;
    println!("zuisd listening on http://{}", daemon.address);
    std::io::stdout().flush()?;
    daemon.serve(pending()).await?;
    Ok(())
}
