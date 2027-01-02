//! The queue and its worker over the fake engine (@ref CORE-14): what is typed,
//! when, and what becomes of a message that is not.

mod support;

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use support::*;
use tokio::time::{Instant, sleep};
use zuis_core::terminal::{EngineError, Found, StateHint, TerminalAgent, builtin_profiles};
use zuis_core::{
    Added, BotName, BotRegistry, CancelReason, Command, CommandOutput, Core, CoreError, ErrorCode,
    Input, Key, Lifecycle, Mode, NewMessage, Outcome, Queued, SendOutcome, SendQueue, SendResult,
    StartMode, StatusReason, WhileWorking,
};
use zuis_grok::Grok;

struct Row {
    bot: BotName,
    message: Queued,
}

/// A queue in memory. `left` is what has left it, as `text: word`.
#[derive(Default)]
struct MemoryQueue {
    rows: Mutex<Vec<Row>>,
    left: Mutex<Vec<String>>,
    next: AtomicI64,
    /// While set, `take` panics.
    broken: AtomicBool,
    /// While set, `places` fails.
    uncounted: AtomicBool,
    /// While set, the next `take` fails.
    take_fails: AtomicBool,
    /// While set, the next `finish` fails.
    finish_fails: AtomicBool,
    /// When messages were last cancelled.
    cancelled_at: Mutex<Option<zuis_core::Timestamp>>,
}

impl MemoryQueue {
    fn rows(&self) -> MutexGuard<'_, Vec<Row>> {
        self.rows.lock().expect("rows")
    }

    fn left(&self) -> Vec<String> {
        self.left.lock().expect("left").clone()
    }

    fn waiting(&self) -> Vec<String> {
        self.rows().iter().map(|r| r.message.text.clone()).collect()
    }

    fn leave(&self, text: &str, how: &str) {
        let row = format!("{text}: {how}");
        self.left.lock().expect("left").push(row);
    }

    fn remove(&self, id: i64, how: &str) {
        let mut rows = self.rows();
        let at = rows.iter().position(|r| r.message.id == id).expect("row");
        let row = rows.remove(at);
        self.leave(&row.message.text, how);
    }
}

#[async_trait]
impl SendQueue for MemoryQueue {
    async fn add(&self, message: &NewMessage) -> Result<Added, CoreError> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let mut rows = self.rows();
        // As the store does: a `now` message goes behind earlier `now` ones only.
        let place = rows.iter().position(|r| {
            message.mode == Mode::Now && r.bot == message.bot && r.message.mode != Mode::Now
        });
        let place = place.unwrap_or(rows.len());
        let row = Row {
            bot: message.bot.clone(),
            message: Queued {
                id,
                text: message.text.clone(),
                from_bot: message.from_bot.clone(),
                via: message.via.clone(),
                actor: message.actor.clone(),
                mode: message.mode,
                queued_at: String::new(),
                sending: false,
            },
        };
        rows.insert(place, row);
        let ahead = rows[..=place].iter();
        let position = ahead.filter(|r| r.bot == message.bot).count() as i64;
        Ok(Added { id, position })
    }

    async fn list(&self, bot: &BotName) -> Result<Vec<Queued>, CoreError> {
        let rows = self.rows();
        let mine = rows.iter().filter(|r| r.bot == *bot);
        Ok(mine.map(|r| r.message.clone()).collect())
    }

    async fn bots(&self) -> Result<Vec<BotName>, CoreError> {
        let mut bots: Vec<_> = self.rows().iter().map(|r| r.bot.clone()).collect();
        bots.sort();
        bots.dedup();
        Ok(bots)
    }

    async fn places(&self, bot: &BotName) -> Result<Vec<(i64, bool)>, CoreError> {
        if self.uncounted.load(Ordering::SeqCst) {
            return Err(CoreError::new(ErrorCode::Internal, "no count"));
        }
        let list = self.list(bot).await?;
        Ok(list.iter().map(|m| (m.id, m.sending)).collect())
    }

    async fn take(&self, bot: &BotName) -> Result<Option<Queued>, CoreError> {
        assert!(!self.broken.load(Ordering::SeqCst), "the queue is broken");
        if self.take_fails.swap(false, Ordering::SeqCst) {
            return Err(CoreError::new(ErrorCode::Internal, "the store failed"));
        }
        let mut rows = self.rows();
        if rows.iter().any(|r| r.bot == *bot && r.message.sending) {
            return Ok(None);
        }
        let head = rows.iter_mut().find(|r| r.bot == *bot);
        Ok(head.map(|row| {
            row.message.sending = true;
            row.message.clone()
        }))
    }

    async fn put_back(&self, id: i64) -> Result<(), CoreError> {
        for row in self.rows().iter_mut().filter(|r| r.message.id == id) {
            row.message.sending = false;
        }
        Ok(())
    }

    async fn finish(&self, id: i64, outcome: Outcome) -> Result<(), CoreError> {
        if self.finish_fails.swap(false, Ordering::SeqCst) {
            return Err(CoreError::new(ErrorCode::Internal, "the store failed"));
        }
        let how = match outcome {
            Outcome::Delivered => "delivered",
            Outcome::Uncertain => "uncertain",
            Outcome::Failed(_) => "failed",
        };
        self.remove(id, how);
        Ok(())
    }

    async fn delete(&self, bot: &BotName, id: i64) -> Result<bool, CoreError> {
        let waits = self
            .rows()
            .iter()
            .any(|r| r.bot == *bot && r.message.id == id && !r.message.sending);
        if waits {
            self.remove(id, "deleted");
        }
        Ok(waits)
    }

    async fn move_before(
        &self,
        bot: &BotName,
        id: i64,
        before: Option<i64>,
    ) -> Result<bool, CoreError> {
        let mut rows = self.rows();
        let waiting = |rows: &[Row], id: i64| {
            rows.iter()
                .position(|r| r.bot == *bot && r.message.id == id && !r.message.sending)
        };
        let Some(at) = waiting(&rows, id) else {
            return Ok(false);
        };
        if before.is_some_and(|b| waiting(&rows, b).is_none()) {
            return Ok(false);
        }
        let row = rows.remove(at);
        let to = before.and_then(|b| waiting(&rows, b)).unwrap_or(rows.len());
        rows.insert(to, row);
        Ok(true)
    }

    async fn cancel_all(&self, bot: &BotName, reason: CancelReason) -> Result<usize, CoreError> {
        let how = match reason {
            CancelReason::Deleted => "deleted",
            CancelReason::BotStopped => "bot_stopped",
            CancelReason::BotRemoved => "bot_removed",
        };
        let ids: Vec<i64> = self
            .rows()
            .iter()
            .filter(|r| r.bot == *bot && !r.message.sending)
            .map(|r| r.message.id)
            .collect();
        if !ids.is_empty() {
            *self.cancelled_at.lock().expect("when") = Some(zuis_core::Timestamp::now_utc());
        }
        for id in &ids {
            self.remove(*id, how);
        }
        Ok(ids.len())
    }

    async fn recover(&self) -> Result<usize, CoreError> {
        let ids: Vec<i64> = self
            .rows()
            .iter()
            .filter(|r| r.message.sending)
            .map(|r| r.message.id)
            .collect();
        for id in &ids {
            self.remove(*id, "uncertain");
        }
        Ok(ids.len())
    }
}

const GROK_READY: &str = "minimal · /help\n❯\nstatus";
const GROK_WORKING: &str = "⠸ Waiting for response… 1.1s\n❯\nstatus";
const OLD: &str = "11111111-1111-4111-8111-111111111111";
const NEW: &str = "22222222-2222-4222-8222-222222222222";

fn report(id: &str) -> String {
    format!(
        "  Shell version: 2.0.25 [unified]\n  Session ID: {id}\n  Context: 0 / 1 tokens\n{GROK_READY}"
    )
}

fn idle() -> Found {
    agent(StateHint::Idle)
}

fn working() -> Found {
    agent(StateHint::Working)
}

fn grok(hint: StateHint) -> Found {
    Found {
        foreground: vec!["grok".into()],
        agent: Some("grok".into()),
        ..agent(hint)
    }
}

struct Queue {
    w: World,
    queue: Arc<MemoryQueue>,
    core: Arc<Core>,
    log: Arc<MemoryLog>,
    /// The lines for the operator.
    said: Arc<Mutex<Vec<String>>>,
}

impl Queue {
    async fn send(&self, bot: &str, text: &str) -> Result<SendResult, CoreError> {
        let command = Command::SendMessage {
            bot: name(bot),
            text: text.into(),
            from_bot: None,
            mode: None,
        };
        match run(&self.core, command).await? {
            CommandOutput::Sent(sent) => Ok(sent),
            other => panic!("not a send: {other:?}"),
        }
    }

    async fn stop(&self) -> Result<CommandOutput, CoreError> {
        self.w.engine.script().after_submit = None;
        run(&self.core, Command::StopBot { bot: name("a") }).await
    }

    /// Waits until `text` was typed `times` times.
    async fn until_typed(&self, text: &str, times: usize) {
        for _ in 0..600 {
            if self.typed().iter().filter(|t| *t == text).count() >= times {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!(
            "{text} not typed {times} times: typed {:?}, calls {:?}",
            self.typed(),
            self.w
                .engine
                .calls()
                .iter()
                .rev()
                .take(20)
                .collect::<Vec<_>>()
        );
    }

    fn typed(&self) -> Vec<String> {
        self.w.engine.script().submitted.clone()
    }
}

async fn run(core: &Core, command: Command) -> Result<CommandOutput, CoreError> {
    let context = zuis_core::Context {
        caller: zuis_core::Caller::Local,
    };
    core.execute(&context, command).await
}

/// A started bot `a` of `profile` on a ready screen, and a core with a queue
/// that has not looked at the bot yet.
async fn setup(profile: &str) -> Queue {
    let mut w = world();
    let kinds = kinds().with(Arc::new(Grok::new()));
    let profiles = Arc::new(MemoryProfiles::new(
        builtin_profiles(&kinds).expect("profiles"),
    ));
    let runtimes = w.runtimes(Arc::new(Saved::everything()));
    let agent = TerminalAgent::new(runtimes.clone(), kinds);
    let queue = Arc::new(MemoryQueue::default());
    let core = Core::new(
        w.registry.clone(),
        runtimes.clone(),
        profiles.clone(),
        vec![Arc::new(agent)],
    );
    let log = Arc::new(MemoryLog::default());
    let said = Arc::new(Mutex::new(Vec::new()));
    let lines = said.clone();
    let core = core
        .with_queue(queue.clone())
        .with_send_log(log.clone())
        .with_say(move |line| lines.lock().expect("said").push(line.to_owned()));
    let core = Arc::new(core);
    core.start_queue().await.expect("queue");
    let create = Command::CreateBot {
        bot: name("a"),
        profile: zuis_core::ProfileName::new(profile).expect("profile"),
        home: None,
        runtime: None,
    };
    run(&core, create).await.expect("create");
    let found = if profile == "grok" {
        w.engine.script().screen = Some(GROK_READY.into());
        grok(StateHint::Idle)
    } else {
        idle()
    };
    w.engine.play([vec![], vec![found.clone()]]);
    let start = Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: None,
        from_bot: None,
    };
    run(&core, start).await.expect("start");
    w.engine.set(vec![found]);
    w.engine.forget();
    // Unused from here: the core above is the one under test.
    w.core = Core::new(w.registry.clone(), runtimes, profiles, Vec::new());
    Queue {
        w,
        queue,
        core,
        log,
        said,
    }
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[tokio::test(start_paused = true)]
async fn a_ready_bot_takes_one_message_and_the_next_waits_the_gap() {
    let q = setup("claude").await;
    let first = q.send("a", "one").await.expect("one");
    assert_eq!(first.outcome, SendOutcome::Delivered);
    let second = q.send("a", "two").await.expect("two");
    assert_eq!(second.outcome, SendOutcome::Queued);
    let waiting = second.queued.expect("waiting");
    assert_eq!((waiting.position, waiting.reason), (1, StatusReason::Ready));
    sleep(Duration::from_millis(1900)).await;
    assert_eq!(q.typed(), ["one"]);
    sleep(secs(2)).await;
    assert_eq!(q.typed(), ["one", "two"]);
    assert_eq!(q.queue.left(), ["two: delivered"]);
}

#[tokio::test(start_paused = true)]
async fn a_bot_seen_working_since_takes_the_next_at_once_when_ready() {
    let q = setup("claude").await;
    q.send("a", "one").await.expect("one");
    q.w.engine.set(vec![working()]);
    let queued = q.send("a", "two").await.expect("two");
    assert_eq!(
        queued.queued.expect("waiting").reason,
        StatusReason::Working
    );
    sleep(secs(10)).await;
    assert_eq!(q.typed(), ["one"]);
    q.w.engine.set(vec![idle()]);
    sleep(Duration::from_millis(900)).await;
    assert_eq!(q.typed(), ["one", "two"]);
}

#[tokio::test(start_paused = true)]
async fn waiting_messages_keep_their_order() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    for text in ["1", "2", "3"] {
        q.send("a", text).await.expect("queued");
    }
    q.w.engine.set(vec![idle()]);
    sleep(secs(20)).await;
    assert_eq!(q.typed(), ["1", "2", "3"]);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_did_not_take_it_fails_the_message_at_the_third_try() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("queued");
    q.w.engine.script().submit_error = Some(EngineError::Unavailable("p1".into()));
    q.w.engine.set(vec![idle()]);
    sleep(secs(20)).await;
    assert_eq!(q.typed(), ["one", "one", "one"]);
    assert_eq!(q.queue.left(), ["one: failed"]);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_may_have_arrived_is_never_typed_again() {
    for error in [
        EngineError::Timeout,
        EngineError::Lost,
        EngineError::Rejected {
            code: "x".into(),
            message: "y".into(),
        },
    ] {
        let q = setup("claude").await;
        q.w.engine.set(vec![working()]);
        q.send("a", "one").await.expect("queued");
        q.w.engine.script().submit_error = Some(error);
        q.w.engine.set(vec![idle()]);
        sleep(secs(20)).await;
        assert_eq!(q.typed(), ["one"]);
        assert_eq!(q.queue.left(), ["one: uncertain"]);
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_seen_gone_for_five_seconds_cancels_what_waits() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    for text in ["1", "2", "3"] {
        q.send("a", text).await.expect("queued");
    }
    q.w.engine.set(vec![stale_idle()]);
    sleep(Duration::from_millis(4500)).await;
    assert_eq!(q.queue.waiting(), ["1", "2", "3"]);
    sleep(secs(2)).await;
    assert_eq!(
        q.queue.left(),
        ["1: bot_stopped", "2: bot_stopped", "3: bot_stopped"]
    );
    let refused = q.send("a", "4").await.expect_err("gone");
    assert_eq!(refused.code, ErrorCode::BotNotRunning);
}

#[tokio::test(start_paused = true)]
async fn an_engine_without_an_answer_cancels_nothing() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("queued");
    q.w.engine.script().down = true;
    sleep(secs(3600)).await;
    assert_eq!(q.queue.waiting(), ["one"]);
    q.w.engine.script().down = false;
    q.w.engine.set(vec![idle()]);
    sleep(secs(5)).await;
    assert_eq!(q.typed(), ["one"]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_looks_goes_first_and_types_nothing() {
    // Once for a message of the worker, once for a send typed at once.
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("queued");
    q.w.engine.script().peek_delay = secs(4);
    q.w.engine.set(vec![idle()]);
    sleep(secs(6)).await;
    // The look in hand still has seconds to go; the stop's own reads are quick.
    q.w.engine.script().peek_delay = Duration::ZERO;
    q.w.engine.script().after_submit = Some(vec![stale_idle()]);
    let began = Instant::now();
    run(&q.core, Command::StopBot { bot: name("a") })
        .await
        .expect("stop");
    assert!(began.elapsed() < secs(1), "{:?}", began.elapsed());
    assert_eq!(q.queue.left(), ["one: bot_stopped"]);
    assert!(!q.typed().contains(&"one".to_owned()));

    let q = setup("claude").await;
    q.w.engine.script().peek_delay = secs(4);
    let (sent, stopped) = tokio::join!(q.send("a", "now"), async {
        sleep(secs(1)).await;
        q.stop().await
    });
    stopped.expect("stop");
    assert_eq!(sent.expect_err("stopped").code, ErrorCode::BotNotStarted);
    assert!(!q.typed().contains(&"now".to_owned()));
    assert!(q.queue.waiting().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_typing_waits_for_it() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("queued");
    q.send("a", "two").await.expect("queued");
    q.w.engine.script().submit_delay = secs(5);
    q.w.engine.set(vec![idle()]);
    q.until_typed("one", 1).await;
    q.stop().await.expect("stop");
    assert_eq!(q.queue.left(), ["one: delivered", "two: bot_stopped"]);
    assert_eq!(q.typed().iter().filter(|t| *t == "one").count(), 1);
}

/// `/new` is delivered to a Grok bot and the question after it is under way.
async fn asking(q: &Queue) {
    let mut record = q.w.registry.get(&name("a")).expect("record");
    let zuis_core::AgentBinding::Terminal(terminal) = &mut record.agent else {
        panic!("not in a terminal");
    };
    terminal.agent_session = Some(OLD.into());
    q.w.registry.save(&record).expect("save");
    // Queued behind a working screen, so that the worker types it and asks.
    q.w.engine.script().screen = Some(GROK_WORKING.into());
    let sent = q.send("a", "/new").await.expect("queued");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    q.w.engine.script().screen = Some(GROK_READY.into());
    q.until_typed("/session-info", 1).await;
}

fn session(q: &Queue) -> Option<String> {
    let record = q.w.registry.get(&name("a")).expect("record");
    let zuis_core::AgentBinding::Terminal(terminal) = record.agent else {
        panic!("not in a terminal");
    };
    terminal.agent_session
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_session_question_finds_the_new_conversation() {
    let q = setup("grok").await;
    asking(&q).await;
    // The delivery's question has no answer. The stop asks at once for itself,
    // and only that one is answered.
    let began = Instant::now();
    let (stopped, ()) = tokio::join!(q.stop(), async {
        q.until_typed("/session-info", 2).await;
        assert!(began.elapsed() < secs(1), "{:?}", began.elapsed());
        q.w.engine.script().screen = Some(report(NEW));
    });
    stopped.expect("stop");
    assert_eq!(session(&q).as_deref(), Some(NEW));
    assert_eq!(q.queue.left(), ["/new: delivered"]);
}

#[tokio::test(start_paused = true)]
async fn a_question_that_gave_way_is_asked_again_when_the_stop_fails() {
    let q = setup("grok").await;
    asking(&q).await;
    q.w.engine.script().close_error = Some(EngineError::Unavailable("p1".into()));
    // Two panes: the stop is refused and nothing is ended.
    q.w.engine
        .set(vec![grok(StateHint::Idle), grok(StateHint::Idle)]);
    let refused = q.stop().await.expect_err("ambiguous");
    assert_eq!(refused.code, ErrorCode::BotAmbiguous);
    q.w.engine.set(vec![grok(StateHint::Idle)]);
    assert_eq!(session(&q).as_deref(), Some(OLD));
    q.w.engine.forget();
    q.until_typed("/session-info", 1).await;
    q.w.engine.script().screen = Some(report(NEW));
    sleep(secs(2)).await;
    assert_eq!(session(&q).as_deref(), Some(NEW));
}

#[tokio::test(start_paused = true)]
async fn a_start_of_the_process_ends_what_no_bot_can_take() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "held").await.expect("queued");
    let orphan = NewMessage {
        bot: name("nobody"),
        text: "orphan".into(),
        via: "none".into(),
        actor: None,
        from_bot: None,
        mode: zuis_core::Mode::Queue,
    };
    q.queue.add(&orphan).await.expect("add");
    let mut record = q.w.registry.get(&name("a")).expect("record");
    record.lifecycle = Lifecycle::Stopped;
    q.w.registry.save(&record).expect("save");
    q.core.start_queue().await.expect("again");
    assert_eq!(q.queue.left(), ["held: bot_stopped", "orphan: bot_removed"]);
}

#[tokio::test(start_paused = true)]
async fn a_core_that_just_started_does_not_know_what_was_typed_last() {
    let mut q = setup("claude").await;
    let kinds = kinds();
    let profiles = Arc::new(MemoryProfiles::new(
        builtin_profiles(&kinds).expect("profiles"),
    ));
    let runtimes = q.w.runtimes(Arc::new(Saved::everything()));
    let agent = TerminalAgent::new(runtimes.clone(), kinds);
    let core = Core::new(
        q.w.registry.clone(),
        runtimes,
        profiles,
        vec![Arc::new(agent)],
    );
    q.core = Arc::new(core.with_queue(q.queue.clone()));
    q.core.start_queue().await.expect("queue");
    let sent = q.send("a", "one").await.expect("one");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    sleep(Duration::from_millis(1900)).await;
    assert!(q.typed().is_empty());
    sleep(secs(1)).await;
    assert_eq!(q.typed(), ["one"]);
}

#[tokio::test(start_paused = true)]
async fn the_gap_ends_as_soon_as_the_bot_was_seen_busy() {
    let q = setup("claude").await;
    q.send("a", "one").await.expect("one");
    q.w.engine.set(vec![working()]);
    q.send("a", "two").await.expect("two");
    sleep(Duration::from_millis(600)).await;
    q.w.engine.set(vec![idle()]);
    sleep(Duration::from_millis(900)).await;
    assert_eq!(q.typed(), ["one", "two"]);
}

#[tokio::test(start_paused = true)]
async fn a_send_to_a_ready_bot_does_not_pass_what_waits() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("one");
    sleep(secs(3)).await;
    q.w.engine.set(vec![idle()]);
    let sent = q.send("a", "two").await.expect("two");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    sleep(secs(10)).await;
    assert_eq!(q.typed(), ["one", "two"]);
}

#[tokio::test(start_paused = true)]
async fn two_seconds_after_a_core_started_a_send_is_typed_at_once() {
    let mut q = setup("claude").await;
    let kinds = kinds();
    let profiles = Arc::new(MemoryProfiles::new(
        builtin_profiles(&kinds).expect("profiles"),
    ));
    let runtimes = q.w.runtimes(Arc::new(Saved::everything()));
    let agent = TerminalAgent::new(runtimes.clone(), kinds);
    let core = Core::new(
        q.w.registry.clone(),
        runtimes,
        profiles,
        vec![Arc::new(agent)],
    );
    q.core = Arc::new(core.with_queue(q.queue.clone()));
    q.core.start_queue().await.expect("queue");
    sleep(secs(2)).await;
    let sent = q.send("a", "one").await.expect("one");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
}

/// Stops the bot of `setup`, and starts it again over `finds` with `during`
/// sent while it starts.
async fn restart(
    q: &Queue,
    finds: Vec<Vec<Found>>,
    during: Option<&str>,
) -> Result<CommandOutput, CoreError> {
    q.w.engine.script().after_submit = Some(vec![stale_idle()]);
    run(&q.core, Command::StopBot { bot: name("a") })
        .await
        .expect("stop");
    q.w.engine.forget();
    q.w.engine.play(finds);
    let start = Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: None,
        from_bot: None,
    };
    let (started, ()) = tokio::join!(run(&q.core, start), async {
        if let Some(text) = during {
            sleep(Duration::from_millis(50)).await;
            let sent = q.send("a", text).await.expect("queued");
            assert_eq!(sent.outcome, SendOutcome::Queued);
        }
    });
    started
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_cancels_what_was_sent_during_it() {
    let q = setup("claude").await;
    let finds = vec![vec![], vec![agent(StateHint::Unknown)], vec![stale_idle()]];
    let failed = restart(&q, finds, Some("during")).await;
    assert_eq!(failed.expect_err("failed").code, ErrorCode::StartFailed);
    assert_eq!(q.queue.left(), ["during: bot_stopped"]);
}

#[tokio::test(start_paused = true)]
async fn a_start_that_timed_out_keeps_it_and_types_it_when_ready() {
    let q = setup("claude").await;
    let finds = vec![vec![], vec![agent(StateHint::Unknown)]];
    let slow = restart(&q, finds, Some("during")).await;
    assert_eq!(slow.expect_err("slow").code, ErrorCode::StartTimeout);
    sleep(secs(60)).await;
    assert_eq!(q.queue.waiting(), ["during"]);
    q.w.engine.set(vec![idle()]);
    sleep(secs(5)).await;
    assert_eq!(q.typed(), ["during"]);
    assert_eq!(q.queue.left(), ["during: delivered"]);
}

/// A start ends at a question, a person answers it, and the send typed at once
/// is the first to see the agent.
#[tokio::test(start_paused = true)]
async fn an_agent_first_seen_by_a_send_can_be_gone() {
    let q = setup("claude").await;
    let finds = vec![vec![], vec![agent(StateHint::Unknown)]];
    let slow = restart(&q, finds, None).await;
    assert_eq!(slow.expect_err("slow").code, ErrorCode::StartTimeout);
    q.w.engine.set(vec![idle()]);
    let sent = q.send("a", "one").await.expect("one");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    q.w.engine.set(vec![stale_idle()]);
    let refused = q.send("a", "two").await.expect_err("gone");
    assert_eq!(refused.code, ErrorCode::BotNotRunning);
    assert!(q.queue.waiting().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stop_and_a_start_say_how_many_they_cancelled() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    for text in ["1", "2"] {
        q.send("a", text).await.expect("queued");
    }
    let Ok(CommandOutput::Stopped { bot, .. }) = q.stop().await else {
        panic!("not stopped");
    };
    assert_eq!(bot.cancelled, 2);
    // A row an earlier run left behind.
    let left = NewMessage {
        bot: name("a"),
        text: "left".into(),
        via: "none".into(),
        actor: None,
        from_bot: None,
        mode: zuis_core::Mode::Queue,
    };
    q.queue.add(&left).await.expect("add");
    q.w.engine.play([vec![], vec![idle()]]);
    let start = Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: None,
        from_bot: None,
    };
    let Ok(CommandOutput::Bot(bot)) = run(&q.core, start).await else {
        panic!("not started");
    };
    assert_eq!(bot.cancelled, 1);
}

#[tokio::test(start_paused = true)]
async fn a_look_that_panics_is_said_once_and_the_message_waits_for_the_next() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("queued");
    q.queue.broken.store(true, Ordering::SeqCst);
    q.w.engine.set(vec![idle()]);
    sleep(secs(20)).await;
    assert_eq!(q.said.lock().expect("said").len(), 1, "{:?}", q.said);
    assert!(q.typed().is_empty());
    q.queue.broken.store(false, Ordering::SeqCst);
    sleep(secs(2)).await;
    assert_eq!(q.typed(), ["one"]);
}

#[tokio::test(start_paused = true)]
async fn a_delivered_message_is_logged_though_the_record_cannot_be_saved_after() {
    let q = setup("grok").await;
    q.w.registry.2.store(true, Ordering::SeqCst);
    let (sent, ()) = tokio::join!(q.send("a", "/new"), async {
        q.until_typed("/session-info", 1).await;
        q.w.engine.script().screen = Some(report(NEW));
    });
    assert_eq!(sent.expect("sent").outcome, SendOutcome::Delivered);
    let rows = q.log.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].state, zuis_core::LogState::Delivered);
}

/// The same within one send: it finds the agent working, and gone a moment
/// later.
#[tokio::test(start_paused = true)]
async fn an_agent_seen_and_gone_within_one_send_is_refused() {
    let q = setup("claude").await;
    let finds = vec![vec![], vec![agent(StateHint::Unknown)]];
    let slow = restart(&q, finds, None).await;
    assert_eq!(slow.expect_err("slow").code, ErrorCode::StartTimeout);
    q.w.engine.play([vec![working()], vec![stale_idle()]]);
    let refused = q.send("a", "one").await.expect_err("gone");
    assert_eq!(refused.code, ErrorCode::BotNotRunning);
    assert!(q.queue.waiting().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_message_being_typed_is_listed_and_is_not_deleted_or_moved() {
    let q = setup("claude").await;
    q.w.engine.set(vec![working()]);
    q.send("a", "one").await.expect("queued");
    q.send("a", "two").await.expect("queued");
    q.w.engine.script().submit_delay = secs(5);
    q.w.engine.set(vec![idle()]);
    q.until_typed("one", 1).await;

    let bot = || name("a");
    let list = run(&q.core, Command::ListQueue { bot: bot() }).await;
    let Ok(CommandOutput::Queue(view)) = list else {
        panic!("not a queue: {list:?}");
    };
    let states: Vec<bool> = view.messages.iter().map(|m| m.sending).collect();
    assert_eq!(states, [true, false]);
    let first = view.messages[0].id;
    for command in [
        Command::DeleteQueued {
            bot: bot(),
            id: Some(first),
        },
        Command::MoveQueued {
            bot: bot(),
            id: first,
            before: None,
        },
    ] {
        let refused = run(&q.core, command).await;
        assert_eq!(code(refused), ErrorCode::QueueItemGone);
    }
    let all = Command::DeleteQueued {
        bot: bot(),
        id: None,
    };
    run(&q.core, all).await.expect("delete all");
    assert_eq!(q.queue.left(), ["two: deleted"]);
    sleep(secs(6)).await;
    assert_eq!(q.queue.left(), ["two: deleted", "one: delivered"]);
}

#[tokio::test(start_paused = true)]
async fn a_count_that_cannot_be_read_does_not_undo_a_start() {
    for message in [None, Some("hello".to_owned())] {
        let q = setup("claude").await;
        q.stop().await.expect("stop");
        q.queue.uncounted.store(true, Ordering::SeqCst);
        q.w.engine.play([vec![], vec![idle()]]);
        let start = Command::StartBot {
            bot: name("a"),
            mode: StartMode::Fresh,
            message: message.clone(),
            from_bot: None,
        };
        let started = run(&q.core, start).await;
        let bot = match started {
            Ok(CommandOutput::Bot(bot)) => bot,
            Ok(CommandOutput::StartedWithMessage { bot, message }) => {
                message.expect("sent");
                bot
            }
            other => panic!("not started: {other:?}"),
        };
        assert_eq!(bot.waiting, 0);
        assert_eq!(q.said.lock().expect("said").len(), 1, "{:?}", q.said);
    }
}

const BUSY: &str = include_str!("../../zuis-claude/tests/screens/working.ansi");

/// `send` with a mode named, or none.
async fn send_as(q: &Queue, text: &str, mode: Option<Mode>) -> Result<SendResult, CoreError> {
    let command = Command::SendMessage {
        bot: name("a"),
        text: text.into(),
        from_bot: None,
        mode,
    };
    match run(&q.core, command).await? {
        CommandOutput::Sent(sent) => Ok(sent),
        other => panic!("not a send: {other:?}"),
    }
}

/// Claude Code in a turn that takes text, with one message waiting for its end.
async fn in_a_turn() -> Queue {
    let q = setup("claude").await;
    q.w.engine.script().screen = Some(BUSY.into());
    q.w.engine.set(vec![working()]);
    let waits = send_as(&q, "waits", None).await.expect("queued");
    assert_eq!(waits.outcome, SendOutcome::Queued);
    assert_eq!(waits.mode, Mode::Queue);
    q
}

#[tokio::test(start_paused = true)]
async fn a_steer_is_typed_into_the_turn_past_what_waits() {
    let q = in_a_turn().await;
    let steered = send_as(&q, "look here", Some(Mode::Steer));
    let steered = steered.await.expect("steered");
    assert_eq!(steered.outcome, SendOutcome::Delivered);
    assert_eq!(steered.mode, Mode::Steer);
    assert_eq!(q.typed(), ["look here"]);
    let rows = q.log.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].mode, rows[0].text.as_str()),
        (Mode::Steer, "look here")
    );
    // A delivery: the message that waits is not typed on its heels.
    q.w.engine.script().screen = None;
    q.w.engine.set(vec![idle()]);
    sleep(Duration::from_millis(900)).await;
    assert_eq!(q.typed(), ["look here"]);
    q.until_typed("waits", 1).await;
}

#[tokio::test(start_paused = true)]
async fn a_bot_started_to_steer_steers_a_send_with_no_mode() {
    let q = in_a_turn().await;
    let mut record = q.w.record("a");
    record.while_working = WhileWorking::Steer;
    q.w.registry.save(&record).expect("save");
    let sent = send_as(&q, "by default", None).await.expect("sent");
    assert_eq!(sent.mode, Mode::Steer);
    // A mode that is named wins.
    let sent = send_as(&q, "named", Some(Mode::Queue)).await.expect("sent");
    assert_eq!(
        (sent.outcome, sent.mode),
        (SendOutcome::Queued, Mode::Queue)
    );
    assert_eq!(q.typed(), ["by default"]);
}

// A card shows before the engine's hint says so: the screen decides.
#[tokio::test(start_paused = true)]
async fn a_steer_types_nothing_at_a_screen_that_takes_no_text() {
    let screens = [
        include_str!("../../zuis-claude/tests/screens/permission.ansi"),
        include_str!("../../zuis-claude/tests/screens/trust.ansi"),
        include_str!("../../zuis-claude/tests/screens/sign-in.ansi"),
        include_str!("../../zuis-claude/tests/screens/rewind-list.ansi"),
        include_str!("../../zuis-claude/tests/screens/draft.ansi"),
        // It has the box, so only the words under it say.
        include_str!("../../zuis-claude/tests/screens/signed-out.ansi"),
        // No box to read, and no screen the kind knows.
        "something new\n  press a key\n",
    ];
    for screen in screens {
        let q = in_a_turn().await;
        q.w.engine.script().screen = Some(screen.into());
        let sent = send_as(&q, "steered", Some(Mode::Steer)).await;
        let sent = sent.expect("queued");
        assert_eq!(
            (sent.outcome, sent.mode),
            (SendOutcome::Queued, Mode::Queue),
            "{screen}"
        );
        assert!(q.typed().is_empty(), "{screen}");
        let calls = q.w.engine.calls();
        assert!(!calls.iter().any(|c| c.starts_with("keys")), "{calls:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_kind_that_cannot_steer_is_not_steered() {
    for can_steer in [Some(false), None] {
        let q = in_a_turn().await;
        let mut record = q.w.record("a");
        record.can_steer = can_steer;
        q.w.registry.save(&record).expect("save");
        let sent = send_as(&q, "steered", Some(Mode::Steer)).await;
        assert_eq!(sent.expect("queued").mode, Mode::Queue, "{can_steer:?}");
        assert!(q.typed().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_steer_to_a_ready_bot_keeps_the_order_and_the_gap() {
    let q = setup("claude").await;
    let first = send_as(&q, "first", Some(Mode::Steer)).await.expect("sent");
    assert_eq!(
        (first.outcome, first.mode),
        (SendOutcome::Delivered, Mode::Steer)
    );
    // Inside the gap it waits, as any message.
    let second = send_as(&q, "second", Some(Mode::Steer))
        .await
        .expect("sent");
    assert_eq!(
        (second.outcome, second.mode),
        (SendOutcome::Queued, Mode::Queue)
    );
    sleep(secs(10)).await;
    assert_eq!(q.typed(), ["first", "second"]);
}

#[tokio::test(start_paused = true)]
async fn a_steer_that_may_have_arrived_is_uncertain_and_not_queued() {
    let q = in_a_turn().await;
    q.w.engine.script().submit_error = Some(EngineError::Lost);
    let sent = send_as(&q, "steered", Some(Mode::Steer))
        .await
        .expect("sent");
    assert_eq!(
        (sent.outcome, sent.mode),
        (SendOutcome::Uncertain, Mode::Steer)
    );
    assert_eq!(q.queue.rows().len(), 1, "only the one that waited");
}

#[tokio::test(start_paused = true)]
async fn grok_steers_only_with_its_option_and_not_into_a_new_conversation() {
    let q = setup("grok").await;
    assert_eq!(q.w.record("a").can_steer, Some(false));
    let mut record = q.w.record("a");
    record.can_steer = Some(true);
    q.w.registry.save(&record).expect("save");
    q.w.engine.script().screen = Some(GROK_WORKING.into());
    q.w.engine.set(vec![grok(StateHint::Idle)]);
    let sent = send_as(&q, "steered", Some(Mode::Steer))
        .await
        .expect("sent");
    assert_eq!(sent.mode, Mode::Steer);
    let sent = send_as(&q, "/new", Some(Mode::Steer)).await.expect("sent");
    assert_eq!(
        (sent.outcome, sent.mode),
        (SendOutcome::Queued, Mode::Queue)
    );
    assert_eq!(q.typed(), ["steered"]);
}

// A person may type while Grok works, and the spinner stays.
#[tokio::test(start_paused = true)]
async fn a_steer_does_not_join_what_a_person_is_typing() {
    let q = setup("grok").await;
    let mut record = q.w.record("a");
    record.can_steer = Some(true);
    q.w.registry.save(&record).expect("save");
    q.w.engine.script().screen = Some(GROK_WORKING.replace("\n❯\n", "\n❯ held\n"));
    q.w.engine.set(vec![grok(StateHint::Idle)]);
    let sent = send_as(&q, "steered", Some(Mode::Steer)).await;
    assert_eq!(sent.expect("queued").mode, Mode::Queue);
    assert!(q.typed().is_empty());
}

const RULE: &str = "────────────────────────────────────────";
const ESCAPE: Input = Input::Key(Key::Escape);
const CTRL_C: Input = Input::Key(Key::Ctrl('c'));

/// Claude Code's input box with `text` in it.
fn boxed(text: &str) -> String {
    format!("{RULE}\n❯\u{a0}{text}\n{RULE}\n  ? for shortcuts\n")
}

/// Claude Code in a turn, whose screen and hint after each key are `after`.
async fn turn(after: impl IntoIterator<Item = (String, Found)>) -> Queue {
    let q = setup("claude").await;
    let mut script = q.w.engine.script();
    script.screen = Some(BUSY.into());
    script.after_keys = after.into_iter().map(|(s, f)| (s, vec![f])).collect();
    drop(script);
    q.w.engine.set(vec![working()]);
    q
}

async fn interrupt(q: &Queue) -> Result<CommandOutput, CoreError> {
    run(&q.core, Command::Interrupt { bot: name("a") }).await
}

fn pressed(q: &Queue) -> Vec<Input> {
    let script = q.w.engine.script();
    script.pressed.iter().map(|(_, key)| key.clone()).collect()
}

// @ref CORE-5
#[tokio::test(start_paused = true)]
async fn what_an_interrupt_brings_back_into_the_box_is_cleared() {
    let q = turn([(boxed("the old prompt"), idle()), (boxed(""), idle())]).await;
    interrupt(&q).await.expect("interrupt");
    assert_eq!(pressed(&q), [ESCAPE, CTRL_C]);

    // Nothing came back.
    let q = turn([(boxed(""), idle())]).await;
    interrupt(&q).await.expect("interrupt");
    assert_eq!(pressed(&q), [ESCAPE]);
}

#[tokio::test(start_paused = true)]
async fn a_draft_from_before_the_key_and_an_unread_box_are_not_cleared() {
    for before in [boxed("held"), "no box".to_owned()] {
        let q = turn([(boxed("held"), idle())]).await;
        q.w.engine.script().screen = Some(before.clone());
        interrupt(&q).await.expect("interrupt");
        assert_eq!(pressed(&q), [ESCAPE], "{before}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_answers_when_the_turn_goes_on() {
    let q = turn([]).await;
    let began = Instant::now();
    interrupt(&q).await.expect("interrupt");
    assert_eq!(pressed(&q), [ESCAPE]);
    assert!(
        (secs(3)..secs(4)).contains(&began.elapsed()),
        "{:?}",
        began.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_cleared_at_a_card_that_came_up_after_the_key() {
    let card = format!("{RULE}\n Do you want to proceed?\n ❯ 1. Yes\n esc to cancel\n");
    let q = turn([(card, idle())]).await;
    interrupt(&q).await.expect("interrupt");
    assert_eq!(pressed(&q), [ESCAPE]);
}

// @ref CORE-15
#[tokio::test(start_paused = true)]
async fn an_interrupt_presses_nothing_where_the_screen_or_the_hint_forbids_it() {
    let card = format!("{RULE}\n Do you want to proceed?\n ❯ 1. Yes\n esc to cancel\n");
    let unknown = Found {
        hint: StateHint::Unknown,
        ..idle()
    };
    for (screen, found, code) in [
        // The hint is late with a new card.
        (card, working(), ErrorCode::BotBlocked),
        (boxed("held"), idle(), ErrorCode::BotBlocked),
        (boxed(""), unknown, ErrorCode::BotNotReady),
    ] {
        let q = setup("claude").await;
        q.w.engine.script().screen = Some(screen.clone());
        q.w.engine.set(vec![found]);
        let refused = interrupt(&q).await.expect_err("refused");
        assert_eq!(refused.code, code, "{screen}");
        assert!(pressed(&q).is_empty(), "{screen}");
    }
}

// @ref CLAUDE-4
#[tokio::test(start_paused = true)]
async fn zuis_types_no_ctrl_c_soon_after_one_it_passed_on() {
    let q = turn([]).await;
    let keys = Command::SendKeys {
        bot: name("a"),
        keys: vec![CTRL_C],
        epoch: None,
    };
    run(&q.core, keys).await.expect("keys");
    q.w.engine.script().after_keys = [
        (boxed("the old prompt"), vec![idle()]),
        (boxed(""), vec![idle()]),
    ]
    .into();
    interrupt(&q).await.expect("interrupt");
    assert_eq!(pressed(&q), [CTRL_C, ESCAPE, CTRL_C]);
    let script = q.w.engine.script();
    let apart = script.pressed[2].0 - script.pressed[0].0;
    assert!(apart >= secs(3), "{apart:?}");
}

#[tokio::test(start_paused = true)]
async fn the_clean_up_of_an_interrupt_gives_way_to_a_stop() {
    let q = turn([]).await;
    let began = Instant::now();
    let first = async {
        let done = interrupt(&q).await;
        (done, began.elapsed())
    };
    let stop = async {
        sleep(Duration::from_millis(500)).await;
        run(&q.core, Command::StopBot { bot: name("a") }).await
    };
    let ((interrupted, took), stopped) = tokio::join!(first, stop);
    interrupted.expect("interrupt");
    stopped.expect("stop");
    assert!(took < secs(1), "{took:?}");
}

// @ref GROK-3
#[tokio::test(start_paused = true)]
async fn groks_interrupts_are_apart_and_clear_nothing() {
    let q = setup("grok").await;
    q.w.engine.script().screen = Some(GROK_WORKING.into());
    q.w.engine.set(vec![grok(StateHint::Working)]);
    interrupt(&q).await.expect("one");
    interrupt(&q).await.expect("two");
    assert_eq!(pressed(&q), [CTRL_C, CTRL_C]);
    let script = q.w.engine.script();
    let apart = script.pressed[1].0 - script.pressed[0].0;
    assert!(apart >= secs(3), "{apart:?}");
}

// The read right before the Ctrl+C is the one that counts.
#[tokio::test(start_paused = true)]
async fn the_box_is_read_once_more_right_before_it_is_cleared() {
    let card = format!("{RULE}\n Do you want to proceed?\n ❯ 1. Yes\n esc to cancel\n");
    for last in [card, boxed(""), BUSY.to_owned()] {
        let back = boxed("the old prompt");
        // What the fresh read saw stays.
        let q = turn([(last.clone(), idle())]).await;
        q.w.engine.script().screens = [BUSY.to_owned(), back.clone(), back, last.clone()].into();
        interrupt(&q).await.expect("interrupt");
        assert_eq!(pressed(&q), [ESCAPE], "{last}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_look_that_fails_does_not_end_the_clean_up() {
    // The first look after the key, and the fresh read before the Ctrl+C.
    for fails in [vec![true], vec![false, false, true]] {
        let back = (boxed("the old prompt"), idle());
        let q = turn([back, (boxed(""), idle())]).await;
        q.w.engine.script().fails_after_key = fails.clone();
        interrupt(&q).await.expect("interrupt");
        assert_eq!(pressed(&q), [ESCAPE, CTRL_C], "{fails:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_look_that_cannot_tell_does_not_end_the_clean_up() {
    let unknown = Found {
        hint: StateHint::Unknown,
        ..idle()
    };
    let back = (boxed("the old prompt"), unknown);
    let q = turn([back, (boxed(""), idle())]).await;
    let settles = async {
        sleep(Duration::from_millis(500)).await;
        q.w.engine.set(vec![idle()]);
    };
    let (done, ()) = tokio::join!(interrupt(&q), settles);
    done.expect("interrupt");
    assert_eq!(pressed(&q), [ESCAPE, CTRL_C]);
}

// A menu, and a composer under words zuis does not know, with a hint that says
// working.
#[tokio::test(start_paused = true)]
async fn a_grok_screen_zuis_does_not_know_gets_no_key_and_no_steer() {
    let menu = include_str!("../../zuis-grok/tests/screens/menu.txt");
    for screen in [menu, "new words\n❯\nstatus"] {
        let q = setup("grok").await;
        let mut record = q.w.record("a");
        record.can_steer = Some(true);
        q.w.registry.save(&record).expect("save");
        q.w.engine.script().screen = Some(screen.to_owned());
        q.w.engine.set(vec![grok(StateHint::Working)]);
        let refused = interrupt(&q).await.expect_err("refused");
        assert_eq!(refused.code, ErrorCode::BotNotReady, "{screen}");
        let sent = send_as(&q, "steered", Some(Mode::Steer)).await;
        assert_eq!(sent.expect("queued").mode, Mode::Queue, "{screen}");
        assert!(pressed(&q).is_empty(), "{screen}");
        assert!(q.typed().is_empty(), "{screen}");
    }
}

// Grok's Ctrl+C empties a box that holds text, and the turn goes on.
// @ref GROK-3
#[tokio::test(start_paused = true)]
async fn groks_key_does_not_go_to_a_box_with_text() {
    let draft = GROK_WORKING.replace("\n❯\n", "\n❯ held\n");
    let no_box = GROK_WORKING.replace("\n❯\n", "\n");
    let clear = "there is text in its input box, and the key would clear it; no key was \
                 pressed. Clear or send the text in the terminal, then interrupt again.";
    let look = "its input box cannot be read; no key was pressed. Look at the terminal.";
    for (screen, code, says) in [
        (draft, ErrorCode::BotBlocked, clear),
        // A Grok screen without a box is one zuis does not know.
        (no_box, ErrorCode::BotNotReady, look),
    ] {
        let q = setup("grok").await;
        q.w.engine.script().screen = Some(screen.clone());
        q.w.engine.set(vec![grok(StateHint::Working)]);
        let refused = interrupt(&q).await.expect_err("refused");
        assert_eq!(refused.code, code, "{screen}");
        assert_eq!(refused.message, format!("a: {says}"));
        assert!(pressed(&q).is_empty(), "{screen}");
    }
}

async fn now(q: &Queue, text: &str) -> Result<SendResult, CoreError> {
    send_as(q, text, Some(Mode::Now)).await
}

fn ready_box() -> (String, Found) {
    (boxed(""), idle())
}

// @ref CORE-14
#[tokio::test(start_paused = true)]
async fn send_now_stops_the_turn_and_goes_before_what_waits() {
    let q = turn([ready_box()]).await;
    let waits = send_as(&q, "B", None).await.expect("queued");
    assert_eq!(waits.outcome, SendOutcome::Queued);
    let sent = now(&q, "C").await.expect("now");
    assert_eq!(
        (sent.outcome, sent.mode),
        (SendOutcome::Delivered, Mode::Now)
    );
    assert_eq!(pressed(&q), [ESCAPE]);
    assert_eq!(q.typed(), ["C"]);
    sleep(secs(5)).await;
    assert_eq!(q.typed(), ["C", "B"]);
}

#[tokio::test(start_paused = true)]
async fn two_sends_now_are_typed_in_their_order() {
    let q = turn([ready_box()]).await;
    let (one, two) = tokio::join!(now(&q, "one"), now(&q, "two"));
    assert_eq!(one.expect("one").outcome, SendOutcome::Delivered);
    assert_eq!(two.expect("two").outcome, SendOutcome::Delivered);
    assert_eq!(q.typed(), ["one", "two"]);
    assert_eq!(pressed(&q), [ESCAPE]);
}

// The gap holds for a Send now too.
#[tokio::test(start_paused = true)]
async fn a_send_now_to_a_ready_bot_waits_out_the_gap() {
    let q = setup("claude").await;
    q.send("a", "one").await.expect("one");
    let began = Instant::now();
    let sent = now(&q, "two").await.expect("two");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    assert!(began.elapsed() >= Duration::from_millis(1700));
    assert!(pressed(&q).is_empty());
}

// @ref CORE-15
#[tokio::test(start_paused = true)]
async fn send_now_presses_no_key_at_a_screen_that_is_not_a_turn() {
    let card = format!("{RULE}\n Do you want to proceed?\n ❯ 1. Yes\n esc to cancel\n");
    let unknown = Found {
        hint: StateHint::Unknown,
        ..idle()
    };
    for (screen, found) in [
        (card, working()),
        (boxed("held"), idle()),
        (boxed(""), unknown),
    ] {
        let q = setup("claude").await;
        q.w.engine.script().screen = Some(screen.clone());
        q.w.engine.set(vec![found]);
        let sent = now(&q, "C").await.expect("queued");
        assert_eq!(
            (sent.outcome, sent.mode),
            (SendOutcome::Queued, Mode::Now),
            "{screen}"
        );
        assert_eq!(sent.queued.expect("waiting").position, 1);
        assert!(pressed(&q).is_empty(), "{screen}");
        assert!(q.typed().is_empty(), "{screen}");
    }
}

#[tokio::test(start_paused = true)]
async fn send_now_keeps_a_draft_and_waits() {
    let q = turn([(boxed("held"), idle())]).await;
    q.w.engine.script().screen = Some(boxed("held"));
    let sent = now(&q, "C").await.expect("queued");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    assert_eq!(pressed(&q), [ESCAPE]);
    assert!(q.typed().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_steered_line_that_had_joined_is_cleared_and_one_key_is_all() {
    let q = turn([(boxed("line"), idle()), ready_box()]).await;
    send_as(&q, "line", Some(Mode::Steer)).await.expect("steer");
    let sent = now(&q, "C").await.expect("now");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    assert_eq!(pressed(&q), [ESCAPE, CTRL_C]);
    assert_eq!(q.typed(), ["line", "C"]);
}

#[tokio::test(start_paused = true)]
async fn a_steered_line_that_runs_on_is_stopped_once_more() {
    let q = turn([(BUSY.to_owned(), working()), ready_box()]).await;
    send_as(&q, "line", Some(Mode::Steer)).await.expect("steer");
    let sent = now(&q, "C").await.expect("now");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    assert_eq!(pressed(&q), [ESCAPE, ESCAPE]);
    let script = q.w.engine.script();
    assert!(script.pressed[1].0 - script.pressed[0].0 >= secs(1));
}

// A line a person typed in the terminal is not stopped, and neither is one the
// screen does not show to run.
#[tokio::test(start_paused = true)]
async fn there_is_no_second_key_without_a_steer_or_without_work_on_the_screen() {
    let quiet = format!("{RULE}\n❯\u{a0}\n{RULE}\n");
    for (steered, after) in [(false, BUSY.to_owned()), (true, quiet)] {
        let q = turn([(after, working())]).await;
        if steered {
            send_as(&q, "line", Some(Mode::Steer)).await.expect("steer");
        }
        let began = Instant::now();
        let sent = now(&q, "C").await.expect("queued");
        assert_eq!(sent.outcome, SendOutcome::Queued);
        assert_eq!(pressed(&q), [ESCAPE], "{steered}");
        assert!(began.elapsed() >= secs(10));
    }
}

// @ref GROK-3
#[tokio::test(start_paused = true)]
async fn groks_second_key_goes_after_two_seconds() {
    let q = setup("grok").await;
    let mut record = q.w.record("a");
    record.can_steer = Some(true);
    q.w.registry.save(&record).expect("save");
    q.w.engine.script().screen = Some(GROK_WORKING.into());
    q.w.engine.set(vec![grok(StateHint::Working)]);
    send_as(&q, "line", Some(Mode::Steer)).await.expect("steer");
    q.w.engine.script().after_keys = [
        (GROK_WORKING.to_owned(), vec![grok(StateHint::Working)]),
        (GROK_READY.to_owned(), vec![grok(StateHint::Idle)]),
    ]
    .into();
    let sent = now(&q, "C").await.expect("now");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    assert_eq!(pressed(&q), [CTRL_C, CTRL_C]);
    let script = q.w.engine.script();
    let apart = script.pressed[1].0 - script.pressed[0].0;
    assert!((secs(2)..secs(3)).contains(&apart), "{apart:?}");
}

// @ref CLAUDE-4
#[tokio::test(start_paused = true)]
async fn the_clean_up_of_a_send_now_keeps_its_distance_from_a_persons_ctrl_c() {
    let q = turn([]).await;
    let keys = Command::SendKeys {
        bot: name("a"),
        keys: vec![CTRL_C],
        epoch: None,
    };
    run(&q.core, keys).await.expect("keys");
    q.w.engine.script().after_keys = [(boxed("old"), vec![idle()]), {
        let (screen, found) = ready_box();
        (screen, vec![found])
    }]
    .into();
    let sent = now(&q, "C").await.expect("now");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    assert_eq!(pressed(&q), [CTRL_C, ESCAPE, CTRL_C]);
    let script = q.w.engine.script();
    assert!(script.pressed[2].0 - script.pressed[0].0 >= secs(3));
}

#[tokio::test(start_paused = true)]
async fn a_deleted_send_now_still_has_its_clean_up_done() {
    let q = turn([(boxed("old"), idle()), ready_box()]).await;
    let delete = async {
        sleep(Duration::from_millis(100)).await;
        let all = Command::DeleteQueued {
            bot: name("a"),
            id: None,
        };
        run(&q.core, all).await.expect("delete");
        send_as(&q, "B", None).await.expect("B");
    };
    let (gone, ()) = tokio::join!(now(&q, "C"), delete);
    assert_eq!(gone.expect_err("gone").code, ErrorCode::QueueItemGone);
    assert_eq!(pressed(&q), [ESCAPE, CTRL_C]);
    sleep(secs(5)).await;
    assert_eq!(q.typed(), ["B"]);
}

// A stop during each wait: for the turn to end, and for the gap to be over.
#[tokio::test(start_paused = true)]
async fn a_stop_ends_a_send_now_and_its_message() {
    for gap in [false, true] {
        let q = if gap {
            let q = setup("claude").await;
            q.send("a", "one").await.expect("one");
            q
        } else {
            turn([]).await
        };
        let stop = async {
            sleep(Duration::from_millis(500)).await;
            run(&q.core, Command::StopBot { bot: name("a") }).await
        };
        let (sent, stopped) = tokio::join!(now(&q, "C"), stop);
        stopped.expect("stop");
        let refused = sent.expect_err("cancelled");
        assert_eq!(refused.code, ErrorCode::BotNotStarted, "{gap}");
        assert!(refused.message.contains("cancelled"), "{}", refused.message);
        assert!(!q.typed().contains(&"C".to_owned()));
        assert!(
            q.queue.left().contains(&"C: bot_stopped".to_owned()),
            "{:?}",
            q.queue.left()
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_look_of_a_steer_leaves_nothing() {
    let q = turn([]).await;
    q.w.engine.script().peek_delay = secs(2);
    let stop = async {
        sleep(Duration::from_millis(500)).await;
        run(&q.core, Command::StopBot { bot: name("a") }).await
    };
    let (sent, stopped) = tokio::join!(send_as(&q, "S", Some(Mode::Steer)), stop);
    stopped.expect("stop");
    let refused = sent.expect_err("refused");
    assert_eq!(refused.code, ErrorCode::BotNotStarted);
    assert!(!q.typed().contains(&"S".to_owned()));
    let listed = q.queue.list(&name("a")).await.expect("list");
    assert!(listed.is_empty(), "{listed:?}");
}

// The message is stored by then, so the sender must not send it again.
#[tokio::test(start_paused = true)]
async fn a_send_now_that_waits_too_long_for_the_bot_answers_queued() {
    let q = turn([]).await;
    q.w.engine.script().peek_delay = secs(40);
    let (_, sent) = tokio::join!(send_as(&q, "S", Some(Mode::Steer)), async {
        sleep(Duration::from_millis(500)).await;
        now(&q, "C").await
    });
    assert_eq!(sent.expect("queued").outcome, SendOutcome::Queued);
    assert!(pressed(&q).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_send_now_that_fails_gives_its_place_back() {
    let q = turn([]).await;
    q.w.engine.script().keys_error = Some(EngineError::Timeout);
    let sent = now(&q, "C").await.expect("queued");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    q.w.engine.script().screen = Some(boxed(""));
    q.w.engine.set(vec![idle()]);
    sleep(secs(5)).await;
    assert_eq!(q.typed(), ["C"]);
}

// @ref GROK-3
#[tokio::test(start_paused = true)]
async fn a_send_now_keeps_groks_draft_and_waits_first() {
    let draft = GROK_WORKING.replace("\n❯\n", "\n❯ held\n");
    let no_box = GROK_WORKING.replace("\n❯\n", "\n");
    for screen in [draft, no_box] {
        let q = setup("grok").await;
        q.w.engine.script().screen = Some(screen.clone());
        q.w.engine.set(vec![grok(StateHint::Working)]);
        let sent = now(&q, "C").await.expect("queued");
        assert_eq!(sent.outcome, SendOutcome::Queued, "{screen}");
        assert_eq!(sent.queued.expect("waiting").position, 1);
        assert!(pressed(&q).is_empty(), "{screen}");
        assert!(q.typed().is_empty(), "{screen}");
    }
}

#[tokio::test(start_paused = true)]
async fn groks_second_key_does_not_go_to_a_box_with_text() {
    let q = setup("grok").await;
    let mut record = q.w.record("a");
    record.can_steer = Some(true);
    q.w.registry.save(&record).expect("save");
    q.w.engine.script().screen = Some(GROK_WORKING.into());
    q.w.engine.set(vec![grok(StateHint::Working)]);
    send_as(&q, "line", Some(Mode::Steer)).await.expect("steer");
    // A person types right after the first key, and the turn goes on.
    let draft = GROK_WORKING.replace("\n❯\n", "\n❯ held\n");
    q.w.engine.script().after_keys = [(draft, vec![grok(StateHint::Working)])].into();
    let sent = now(&q, "C").await.expect("queued");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    assert_eq!(pressed(&q), [CTRL_C]);
    assert_eq!(q.typed(), ["line"]);
}

// Sent again after an error, it would arrive twice.
#[tokio::test(start_paused = true)]
async fn a_send_now_that_still_waits_is_not_answered_with_an_error() {
    let q = setup("claude").await;
    q.queue.take_fails.store(true, Ordering::SeqCst);
    let sent = now(&q, "C").await.expect("queued");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    sleep(secs(10)).await;
    assert_eq!(q.typed(), ["C"]);
}

#[tokio::test(start_paused = true)]
async fn a_send_now_ends_what_was_steered() {
    let q = turn([ready_box()]).await;
    send_as(&q, "line", Some(Mode::Steer)).await.expect("steer");
    now(&q, "C").await.expect("C");
    // C's turn goes on after D's key.
    q.w.engine.script().screen = Some(BUSY.into());
    q.w.engine.script().after_keys = [(BUSY.to_owned(), vec![working()])].into();
    q.w.engine.set(vec![working()]);
    let sent = now(&q, "D").await.expect("D");
    assert_eq!(sent.outcome, SendOutcome::Queued);
    assert_eq!(pressed(&q), [ESCAPE, ESCAPE]);
}

#[tokio::test(start_paused = true)]
async fn a_typed_send_now_is_delivered_though_its_row_cannot_be_finished() {
    let q = setup("claude").await;
    q.queue.finish_fails.store(true, Ordering::SeqCst);
    let sent = now(&q, "C").await.expect("delivered");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    sleep(secs(10)).await;
    assert_eq!(q.typed(), ["C"]);
    assert_eq!(q.queue.left(), ["C: uncertain"]);
}

#[tokio::test(start_paused = true)]
async fn a_typed_send_now_is_delivered_though_the_question_after_it_fails() {
    let q = setup("grok").await;
    q.w.registry.2.store(true, Ordering::SeqCst);
    let (sent, ()) = tokio::join!(now(&q, "/new"), async {
        q.until_typed("/session-info", 1).await;
        q.w.engine.script().screen = Some(report(NEW));
    });
    assert_eq!(sent.expect("delivered").outcome, SendOutcome::Delivered);
    sleep(secs(10)).await;
    assert_eq!(q.typed().iter().filter(|t| *t == "/new").count(), 1);
}

// What is cancelled after `started_at` is of this run, and the leftovers of the
// run before are not.
#[tokio::test(start_paused = true)]
async fn the_time_of_a_start_is_after_what_it_cancels_of_the_run_before() {
    let q = setup("claude").await;
    let before = q.w.record("a").started_at.expect("set by the first start");
    q.w.engine.set(vec![working()]);
    q.send("a", "left").await.expect("queued");
    let start = Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: None,
        from_bot: None,
    };
    // Nothing is found at the looks before the agent is started.
    q.w.engine.play([vec![], vec![], vec![idle()]]);
    run(&q.core, start).await.expect("start");
    assert_eq!(q.queue.left(), ["left: bot_stopped"]);
    let cancelled = q.queue.cancelled_at.lock().expect("when").expect("one");
    let started = q.w.record("a").started_at.expect("started");
    assert!(
        started >= cancelled && started > before,
        "{started:?} {cancelled:?}"
    );
    // A stop leaves it.
    q.stop().await.expect("stop");
    assert_eq!(q.w.record("a").started_at, Some(started));
}
