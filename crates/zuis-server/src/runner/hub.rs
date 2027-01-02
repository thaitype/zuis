//! What the node knows of each runner: one slot for each bot, with at most one
//! connection, which a newer one replaces.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot, watch};
use zuis_core::terminal::{AgentKind, SessionStore, TerminalEngine};
use zuis_core::{BotFiles, BotName, CoreError, ErrorCode};
use zuis_docker::RunnerLink;
use zuis_runner_proto::calls::{
    BotPrepare, BotProvision, BotStatus, Empty, InterruptReq, PrepareReq, PrepareRes, ProvisionReq,
    ProvisionRes, SendReq, SendRes,
};
use zuis_runner_proto::{Call, ErrorBody, Frame};

use super::remote::{RemoteEngine, RemoteFiles, RemoteSessions};

/// How long the node waits for a runner's answer, on the wall clock.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub request: Duration,
    /// `bot.provision` makes a repository, which can take longer.
    pub provision: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(5),
            provision: Duration::from_secs(30),
        }
    }
}

/// Why a call through a runner did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// No runner is connected, or it speaks another version: nothing was sent.
    Unavailable(String),
    /// Sent, and no answer came in time.
    Timeout,
    /// Sent, and the connection broke before the answer.
    Lost,
    /// The runner answered with an error.
    Remote(ErrorBody),
}

/// Runs what a runner asks for its bot as the API does: `bot.send` with
/// `from_bot` set to the bot, and `bot.interrupt` asked by it.
#[async_trait]
pub trait RunnerSends: Send + Sync {
    async fn send(&self, from: &BotName, request: SendReq) -> SendRes;
    async fn interrupt(&self, from: &BotName, request: InterruptReq) -> SendRes;
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Frame>>>>;

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One live connection.
#[derive(Clone)]
struct Conn {
    id: u64,
    out: mpsc::Sender<String>,
    pending: Pending,
    /// Wakes the connection when a newer one takes its place.
    kick: Arc<tokio::sync::Notify>,
}

struct Slot {
    conn: Mutex<Option<Conn>>,
    /// Why the runner of this bot cannot be used, if it cannot.
    unavailable: Mutex<Option<String>>,
    /// The last `seq` the runner sent unasked; none before the first hello of
    /// this node.
    last_seq: Mutex<Option<u64>>,
    gaps: AtomicU64,
    /// True from a `bot.hello` until the next `arm`.
    helloed: watch::Sender<bool>,
    ids: AtomicU64,
}

impl Slot {
    fn new() -> Self {
        Self {
            conn: Mutex::default(),
            unavailable: Mutex::default(),
            last_seq: Mutex::default(),
            gaps: AtomicU64::new(0),
            helloed: watch::Sender::new(false),
            ids: AtomicU64::new(0),
        }
    }
}

pub struct RunnerHub {
    slots: Mutex<HashMap<BotName, Arc<Slot>>>,
    timing: Timing,
    /// Weak: the app holds the Docker runtime, which holds this hub; a strong hold would be a
    /// cycle that keeps the state folder locked after the daemon is dropped.
    sender: OnceLock<Weak<dyn RunnerSends>>,
    conns: AtomicU64,
    me: Weak<RunnerHub>,
    /// Why the node has no socket for runners, if it has none.
    off: Mutex<Option<String>>,
}

impl RunnerHub {
    pub fn new(timing: Timing) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            off: Mutex::default(),
            slots: Mutex::default(),
            timing,
            sender: OnceLock::new(),
            conns: AtomicU64::new(0),
        })
    }

    /// Where the `bot.send` of runners goes. Set once, after the app exists.
    pub fn set_sender(&self, sender: Arc<dyn RunnerSends>) {
        let _ = self.sender.set(Arc::downgrade(&sender));
    }

    pub(super) fn sender(&self) -> Option<Arc<dyn RunnerSends>> {
        self.sender.get().and_then(Weak::upgrade)
    }

    fn slot(&self, bot: &BotName) -> Arc<Slot> {
        lock(&self.slots)
            .entry(bot.clone())
            .or_insert_with(|| Arc::new(Slot::new()))
            .clone()
    }

    /// The node has no socket for runners: every call is unavailable with this
    /// reason, and the runtime says so.
    pub fn set_off(&self, why: String) {
        *lock(&self.off) = Some(why);
    }

    fn arc(&self) -> Arc<RunnerHub> {
        self.me.upgrade().expect("the hub is held by an Arc")
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// Why the runner of this bot cannot be used, in words for the status.
    pub fn unavailable(&self, bot: &BotName) -> Option<String> {
        lock(&self.slot(bot).unavailable).clone()
    }

    pub fn connected(&self, bot: &BotName) -> bool {
        lock(&self.slot(bot).conn).is_some()
    }

    /// How many hellos had a gap in what the runner numbers.
    pub fn gaps(&self, bot: &BotName) -> u64 {
        self.slot(bot).gaps.load(Ordering::Relaxed)
    }

    /// A call to the runner of `bot`, and its answer.
    pub async fn call<C: Call>(
        &self,
        bot: &BotName,
        request: &C::Request,
        wait: Duration,
    ) -> Result<C::Response, CallError> {
        let slot = self.slot(bot);
        let conn = lock(&slot.conn).clone();
        let Some(conn) = conn else {
            let why = lock(&slot.unavailable)
                .clone()
                .or_else(|| lock(&self.off).clone())
                .unwrap_or_else(|| format!("no runner of {bot} is connected"));
            return Err(CallError::Unavailable(why));
        };
        let id = slot.ids.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        lock(&conn.pending).insert(id, tx);
        let frame = Frame::request::<C>(bot.as_str(), id, request);
        if conn.out.send(frame.to_text()).await.is_err() {
            lock(&conn.pending).remove(&id);
            return Err(CallError::Unavailable(format!(
                "the runner of {bot} has just gone"
            )));
        }
        let got = tokio::time::timeout(wait, rx).await;
        lock(&conn.pending).remove(&id);
        match got {
            Err(_) => Err(CallError::Timeout),
            Ok(Err(_)) => Err(CallError::Lost),
            Ok(Ok(answer)) => match answer.answer::<C>() {
                Ok(Ok(response)) => Ok(response),
                Ok(Err(error)) => Err(CallError::Remote(error)),
                Err(e) => Err(CallError::Remote(ErrorBody::new(
                    zuis_runner_proto::Code::Internal,
                    e.to_string(),
                ))),
            },
        }
    }

    pub(super) fn next_conn_id(&self) -> u64 {
        self.conns.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// A runner has said hello and was accepted: it is the connection of this
    /// bot from now on, and the one before it is let go. Returns whether the
    /// numbers the runner sends have a gap.
    pub(super) fn join(
        &self,
        bot: &BotName,
        id: u64,
        out: mpsc::Sender<String>,
        pending: Pending,
        kick: Arc<tokio::sync::Notify>,
        resume_from: u64,
    ) -> bool {
        let slot = self.slot(bot);
        *lock(&slot.unavailable) = None;
        let gap = {
            let mut last = lock(&slot.last_seq);
            let gap = last.is_none_or(|last| resume_from != last + 1);
            *last = Some(resume_from.saturating_sub(1));
            gap
        };
        if gap {
            slot.gaps.fetch_add(1, Ordering::Relaxed);
        }
        // The old connection's pending calls end: their senders are dropped.
        let old = lock(&slot.conn).replace(Conn {
            id,
            out,
            pending,
            kick,
        });
        if let Some(old) = old {
            lock(&old.pending).clear();
            old.kick.notify_one();
        }
        slot.helloed.send_replace(true);
        gap
    }

    /// The connection ended; if it was still the bot's, the bot has none.
    pub(super) fn leave(&self, bot: &BotName, id: u64) {
        let slot = self.slot(bot);
        let mut conn = lock(&slot.conn);
        if let Some(gone) = conn.take_if(|c| c.id == id) {
            lock(&gone.pending).clear();
        }
    }

    /// The runner of this bot cannot be used until a better one says hello.
    pub(super) fn refuse(&self, bot: &BotName, why: String) {
        *lock(&self.slot(bot).unavailable) = Some(why);
    }
}

fn core(error: CallError) -> CoreError {
    match error {
        CallError::Unavailable(why) => CoreError::new(ErrorCode::EngineUnavailable, why),
        CallError::Timeout => CoreError::new(ErrorCode::EngineFailed, "the runner did not answer"),
        CallError::Lost => CoreError::new(ErrorCode::EngineFailed, "the runner went away"),
        CallError::Remote(body) => body.into_core_error(),
    }
}

#[async_trait]
impl RunnerLink for RunnerHub {
    fn runner_unavailable(&self) -> Option<String> {
        lock(&self.off).clone()
    }

    fn refusal(&self, bot: &BotName) -> Option<String> {
        self.unavailable(bot)
    }

    fn arm(&self, bot: &BotName) {
        self.slot(bot).helloed.send_replace(false);
    }

    async fn wait_hello(&self, bot: &BotName, wait: Duration) -> bool {
        let mut seen = self.slot(bot).helloed.subscribe();
        tokio::time::timeout(wait, seen.wait_for(|hello| *hello))
            .await
            .is_ok_and(|r| r.is_ok())
    }

    async fn provision(&self, bot: &BotName, req: ProvisionReq) -> Result<ProvisionRes, CoreError> {
        self.call::<BotProvision>(bot, &req, self.timing.provision)
            .await
            .map_err(core)
    }

    async fn prepare(&self, bot: &BotName, req: PrepareReq) -> Result<PrepareRes, CoreError> {
        self.call::<BotPrepare>(bot, &req, self.timing.request)
            .await
            .map_err(core)
    }

    fn engine(&self, bot: &BotName) -> Arc<dyn TerminalEngine> {
        Arc::new(RemoteEngine::new(self.arc(), bot.clone()))
    }

    fn files(&self, bot: &BotName) -> Arc<dyn BotFiles> {
        Arc::new(RemoteFiles::new(self.arc(), bot.clone()))
    }

    fn sessions(
        &self,
        bot: &BotName,
        kind: &Arc<dyn AgentKind>,
        hook_log: PathBuf,
    ) -> Option<Arc<dyn SessionStore>> {
        kind.sessions()?;
        Some(Arc::new(RemoteSessions::new(
            self.arc(),
            bot.clone(),
            kind.clone(),
            hook_log,
        )))
    }
}

// The status of a runner, as the node asks for it.
impl RunnerHub {
    pub async fn status(
        &self,
        bot: &BotName,
    ) -> Result<zuis_runner_proto::calls::StatusRes, CallError> {
        self.call::<BotStatus>(bot, &Empty {}, self.timing.request)
            .await
    }
}
