//! What the core keeps in memory for each bot: its lock, and what a delivery
//! has to know of the one before it (@ref CORE-14).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{Notify, OwnedMutexGuard, watch};
use tokio::time::Instant;

use crate::status::Observed;

/// Never two Ctrl+C that zuis typed within this: a second one soon after the
/// first quits Claude Code (@ref CLAUDE-4).
pub(crate) const CTRL_C_APART: Duration = Duration::from_secs(3);

/// A message follows a delivery only once the bot was seen busy since, or this
/// much later.
pub(crate) const AFTER_DELIVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, Default)]
enum Gap {
    #[default]
    Open,
    Since(Instant),
}

#[derive(Default)]
pub(crate) struct Memory {
    gap: Gap,
    /// When zuis last typed Ctrl+C, whoever asked for it.
    ctrl_c: Option<Instant>,
    /// Zuis typed a steer and has not seen the bot ready since: the line may
    /// run on after an interrupt.
    pub steered: bool,
    /// Since when the agent has been seen gone.
    pub gone_since: Option<Instant>,
    /// For each message, how often it was typed at a ready bot in vain.
    pub failed: HashMap<i64, u32>,
    /// Whether a worker runs, and whether something was added since it looked.
    pub working: bool,
    pub added: bool,
    /// A message that starts a new conversation was delivered, and the agent is
    /// still to be asked which one it is in.
    pub owed: Option<String>,
    /// The message a failing look was last reported for.
    pub reported: Option<Option<i64>>,
    /// What the worker last saw the bot to be, for a reader that must not ask
    /// the agent.
    pub seen: Option<Observed>,
}

impl Memory {
    /// Whether the next message may be typed, given that the bot is ready.
    pub fn may_type(&mut self) -> bool {
        match self.gap {
            Gap::Open => true,
            Gap::Since(at) => at.elapsed() >= AFTER_DELIVERY,
        }
    }

    pub fn typed_ctrl_c(&mut self) {
        self.ctrl_c = Some(Instant::now());
    }

    /// How long until a Ctrl+C is `apart` from the last one, if it is not yet.
    pub fn ctrl_c_wait(&self, apart: Duration) -> Option<Duration> {
        let since = self.ctrl_c?.elapsed();
        apart.checked_sub(since).filter(|wait| !wait.is_zero())
    }

    pub fn delivered(&mut self) {
        self.gap = Gap::Since(Instant::now());
    }

    /// A look that began at `looked` saw the bot busy.
    pub fn busy(&mut self, looked: Instant) {
        match self.gap {
            Gap::Since(at) if looked <= at => {}
            _ => self.gap = Gap::Open,
        }
    }

    /// A new run: nothing of the one before counts.
    pub fn new_run(&mut self) {
        self.gap = Gap::Open;
        self.gone_since = None;
        self.failed.clear();
        self.owed = None;
        self.seen = None;
        self.steered = false;
    }
}

#[derive(Default)]
pub(crate) struct Gate {
    /// The stops and removes that wait or run.
    leaving: watch::Sender<usize>,
    mutex: Arc<tokio::sync::Mutex<()>>,
    /// The operations that hold the mutex or wait for it. A read is not one.
    operations: AtomicUsize,
    /// Held while it is decided whether a message is taken, and while it is
    /// added, and by what ends that.
    pub intake: tokio::sync::Mutex<()>,
    /// A stop or a remove is under way: no message is taken.
    closed: AtomicBool,
    /// A start is under way: a message is taken though the bot is not started.
    starting: AtomicBool,
    memory: Mutex<Memory>,
    pub nudge: Notify,
    /// One Send now at a time, in the order their messages were stored. It is
    /// fair, so the first to ask is the first to have it.
    turn: Arc<tokio::sync::Mutex<()>>,
    /// The Sends now under way: while there is one the worker takes nothing.
    nows: AtomicUsize,
}

type Place = Pin<Box<dyn Future<Output = OwnedMutexGuard<()>> + Send>>;

/// A Send now: it stands in the row of them, and counts as under way, until
/// this is dropped.
pub(crate) struct SendNow {
    gate: Arc<Gate>,
    waits: Option<Place>,
    turn: Option<OwnedMutexGuard<()>>,
}

impl SendNow {
    /// Until the Sends now before this one are done.
    pub async fn come(&mut self) {
        if let Some(waits) = self.waits.as_mut() {
            self.turn = Some(waits.await);
            self.waits = None;
        }
    }
}

impl Drop for SendNow {
    fn drop(&mut self) {
        self.gate.nows.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One operation at a time per bot.
pub(crate) struct Operation {
    _guard: OwnedMutexGuard<()>,
    _count: Count,
}

struct Count(Arc<Gate>);

impl Drop for Count {
    fn drop(&mut self) {
        self.0.operations.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Flag {
    Closed,
    Starting,
}

/// Held by a stop or a remove from before it waits for the bot.
pub(crate) struct Leaving(Arc<Gate>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.leaving.send_modify(|n| *n -= 1);
    }
}

/// A flag of the gate that is set for as long as this is held.
pub(crate) struct Raised(Arc<Gate>, Flag);

impl Drop for Raised {
    fn drop(&mut self) {
        self.0.flag(self.1).store(false, Ordering::SeqCst);
    }
}

impl Gate {
    /// A gate of a core made at `began`: what an earlier process typed is older
    /// than that, so the first gap begins there.
    pub fn since(began: Instant) -> Self {
        let gate = Self::default();
        gate.memory().gap = Gap::Since(began);
        gate.memory().ctrl_c = Some(began);
        gate
    }

    /// Takes the next place in the row of Sends now. Called in the same step
    /// as the message is added, so that both have one order.
    pub async fn send_now(self: &Arc<Self>) -> SendNow {
        self.nows.fetch_add(1, Ordering::SeqCst);
        let mut now = SendNow {
            gate: self.clone(),
            waits: Some(Box::pin(self.turn.clone().lock_owned())),
            turn: None,
        };
        // One poll is what takes the place.
        tokio::select! {
            biased;
            () = now.come() => {}
            () = std::future::ready(()) => {}
        }
        now
    }

    pub fn sends_now(&self) -> bool {
        self.nows.load(Ordering::SeqCst) > 0
    }

    pub fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn leave(self: &Arc<Self>) -> Leaving {
        self.leaving.send_modify(|n| *n += 1);
        Leaving(self.clone())
    }

    pub fn is_leaving(&self) -> bool {
        *self.leaving.borrow() > 0
    }

    /// Until no stop or remove waits or runs.
    pub async fn left(&self) {
        // The sender is in `self`, so the wait cannot fail.
        let _ = self.leaving.subscribe().wait_for(|n| *n == 0).await;
    }

    /// Runs what only reads, or asks the agent something that can be asked
    /// again, and drops it when a stop or a remove waits: `None` then. Never
    /// for the typing of a message.
    pub async fn give_way<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut leaving = self.leaving.subscribe();
        tokio::select! {
            biased;
            _ = leaving.wait_for(|n| *n > 0) => None,
            done = work => Some(done),
        }
    }

    /// `None` if it was not free within `wait`.
    pub async fn operation(self: &Arc<Self>, wait: Duration) -> Option<Operation> {
        self.operations.fetch_add(1, Ordering::SeqCst);
        let count = Count(self.clone());
        let guard = tokio::time::timeout(wait, self.mutex.clone().lock_owned());
        Some(Operation {
            _guard: guard.await.ok()?,
            _count: count,
        })
    }

    /// Only if no operation holds the bot or waits for it. A read may hold it
    /// for a moment, which is waited out: a read never turns a send away.
    pub async fn operation_if_idle(self: &Arc<Self>, wait: Duration) -> Option<Operation> {
        self.operations
            .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        let count = Count(self.clone());
        let guard = tokio::time::timeout(wait, self.mutex.clone().lock_owned());
        Some(Operation {
            _guard: guard.await.ok()?,
            _count: count,
        })
    }

    /// Waits like an operation and is not counted as one: for what types nothing.
    pub async fn quiet(&self, wait: Duration) -> Option<OwnedMutexGuard<()>> {
        let guard = tokio::time::timeout(wait, self.mutex.clone().lock_owned());
        guard.await.ok()
    }

    /// For a read, which never waits.
    pub fn read(&self) -> Option<OwnedMutexGuard<()>> {
        self.mutex.clone().try_lock_owned().ok()
    }

    fn flag(&self, flag: Flag) -> &AtomicBool {
        match flag {
            Flag::Closed => &self.closed,
            Flag::Starting => &self.starting,
        }
    }

    pub fn raise(self: &Arc<Self>, flag: Flag) -> Raised {
        self.flag(flag).store(true, Ordering::SeqCst);
        Raised(self.clone(), flag)
    }

    pub fn is(&self, flag: Flag) -> bool {
        self.flag(flag).load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Also when the later one asks first.
    #[tokio::test(start_paused = true)]
    async fn sends_now_have_the_turn_in_the_order_they_took_their_places() {
        let gate = Arc::new(Gate::default());
        let first = gate.send_now().await;
        let mut second = gate.send_now().await;
        let mut third = gate.send_now().await;
        let wait = Duration::from_secs(1);
        drop(first);
        let early = tokio::time::timeout(wait, third.come()).await;
        assert!(early.is_err());
        second.come().await;
        drop(second);
        third.come().await;
        drop(third);
        assert!(!gate.sends_now());
    }
}
