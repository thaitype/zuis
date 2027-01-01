mod support;

use std::collections::VecDeque;

use support::*;
use tokio::time::Instant;
use zuis_core::terminal::{EngineError, StateHint};
use zuis_core::{
    BotRegistry, Command, CommandOutput, CoreError, ErrorCode, Lifecycle, StartMode, StatusReason,
};

async fn start(w: &World, bot: &str, mode: StartMode) -> Result<CommandOutput, CoreError> {
    w.run(Command::StartBot {
        bot: name(bot),
        mode,
        message: None,
        from_bot: None,
    })
    .await
}

async fn stop(w: &World, bot: &str) -> Option<String> {
    match w.run(Command::StopBot { bot: name(bot) }).await {
        Ok(CommandOutput::Stopped { detail, .. }) => detail,
        other => panic!("not stopped: {other:?}"),
    }
}

async fn remove(w: &World, bot: &str, force: bool) -> Result<CommandOutput, CoreError> {
    w.run(Command::RemoveBot {
        bot: name(bot),
        force,
    })
    .await
}

fn comes_up(w: &World) {
    w.engine.play([vec![], vec![agent(StateHint::Idle)]]);
}

/// The values given to `flag` in the last command typed.
fn flag(w: &World, flag: &str) -> Vec<String> {
    let script = w.engine.script();
    let argv = &script.specs.last().expect("a start").argv;
    argv.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
        .collect()
}

fn exits_on_request(w: &World) {
    w.engine.script().after_submit = Some(vec![stale_idle()]);
}

#[tokio::test(start_paused = true)]
async fn t18_start_waits_for_all_three_signs() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    assert_eq!(w.view("a").await.reason, StatusReason::Created);
    assert!(w.engine.calls().is_empty());

    let mut unnamed = agent(StateHint::Idle);
    unnamed.agent = None;
    w.engine.play([
        vec![],
        vec![stale_idle()],
        vec![unnamed],
        vec![agent(StateHint::Unknown)],
        vec![agent(StateHint::Idle)],
    ]);
    let started = start(&w, "a", StartMode::Fresh).await.expect("start");
    let CommandOutput::Bot(view) = started else {
        panic!("{started:?}");
    };
    assert_eq!((view.reason, view.binding.epoch), (StatusReason::Ready, 1));
    assert_eq!(
        w.engine.calls(),
        [
            "find", "start", "find", "find", "peek", "find", "find", "peek"
        ]
    );
    assert_eq!(w.record("a"), view.binding);

    let again = start(&w, "a", StartMode::Fresh).await;
    assert_eq!(code(again), ErrorCode::BotRunning);

    // The agent has gone, so it can be started again in the same pane.
    w.engine.play([
        vec![stale_idle()],
        vec![stale_idle()],
        vec![agent(StateHint::Blocked)],
    ]);
    start(&w, "a", StartMode::Fresh).await.expect("restart");
    assert_eq!(w.record("a").epoch, 2);

    w.engine.set(vec![]);
    stop(&w, "a").await;
    stop(&w, "a").await;
    w.engine.forget();
    assert_eq!(w.view("a").await.reason, StatusReason::Stopped);
    assert!(w.engine.calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn t18_a_failed_start_changes_nothing() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    let before = w.record("a");

    w.engine
        .play([vec![], vec![agent(StateHint::Unknown)], vec![stale_idle()]]);
    let failed = start(&w, "a", StartMode::Fresh).await.expect_err("exit");
    assert_eq!(failed.code, ErrorCode::StartFailed);
    assert_eq!(failed.detail.as_deref(), Some("screen"));

    // Exits before it was ever seen.
    w.engine.play([vec![], vec![stale_idle()]]);
    let began = Instant::now();
    let failed = start(&w, "a", StartMode::Fresh).await;
    assert_eq!(code(failed), ErrorCode::StartFailed);
    assert!(began.elapsed().as_secs() < 6);
    assert_eq!(w.record("a"), before);

    let mut editor = stale_idle();
    editor.foreground = vec!["vim".into()];
    w.engine.forget();
    w.engine.set(vec![editor]);
    let refused = start(&w, "a", StartMode::Fresh).await.expect_err("vim");
    assert_eq!(refused.code, ErrorCode::StartFailed);
    assert!(refused.message.contains("vim"));
    assert!(w.engine.writes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn t18_a_slow_start_is_recorded_without_a_new_epoch() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    w.engine.play([vec![], vec![agent(StateHint::Unknown)]]);
    let began = Instant::now();
    let slow = start(&w, "a", StartMode::Fresh).await;
    assert_eq!(code(slow), ErrorCode::StartTimeout);
    assert_eq!(began.elapsed().as_secs(), 30);
    let record = w.record("a");
    assert_eq!((record.lifecycle, record.epoch), (Lifecycle::Started, 0));
    assert!(record.last_active_at.is_some());
    assert_eq!(flag(&w, "--session-id").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn t20_remove_stops_first_and_only_when_forced() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    assert_eq!(code(remove(&w, "a", false).await), ErrorCode::BotRunning);
    assert!(w.engine.writes().is_empty());

    w.engine.script().close_error = Some(EngineError::Lost);
    assert_eq!(code(remove(&w, "a", true).await), ErrorCode::EngineFailed);
    assert!(w.registry.get(&name("a")).is_some());

    w.engine.script().close_error = None;
    w.engine.script().down = true;
    assert_eq!(
        code(remove(&w, "a", true).await),
        ErrorCode::EngineUnavailable
    );
    assert!(w.registry.get(&name("a")).is_some());

    w.engine.script().down = false;
    w.engine.forget();
    exits_on_request(&w);
    remove(&w, "a", true).await.expect("force");
    assert_eq!(w.engine.writes(), ["submit", "close"]);
    assert!(w.registry.get(&name("a")).is_none());

    // Never started, but a failed start left an agent in its pane.
    w.create("b", "claude").await.expect("create");
    w.engine.set(vec![agent(StateHint::Idle)]);
    assert_eq!(code(remove(&w, "b", false).await), ErrorCode::BotRunning);
    w.engine.forget();
    exits_on_request(&w);
    remove(&w, "b", true).await.expect("force");
    assert_eq!(w.engine.writes(), ["submit", "close"]);

    w.create("c", "claude").await.expect("create");
    w.engine.script().down = true;
    remove(&w, "c", false).await.expect("nothing to close");
}

#[tokio::test(start_paused = true)]
async fn t24_only_its_own_session_is_resumed() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    let none = start(&w, "a", StartMode::Continue).await;
    assert_eq!(code(none), ErrorCode::NoSession);
    assert!(w.engine.calls().is_empty());

    let mut ids = Vec::new();
    for _ in 0..2 {
        comes_up(&w);
        start(&w, "a", StartMode::Fresh).await.expect("start");
        ids.extend(flag(&w, "--session-id"));
        assert!(flag(&w, "--resume").is_empty());
        w.engine.set(vec![]);
        stop(&w, "a").await;
    }
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);

    comes_up(&w);
    start(&w, "a", StartMode::Continue).await.expect("continue");
    assert_eq!(flag(&w, "--resume"), ids[1..]);
    assert!(flag(&w, "--session-id").is_empty());
    let argv = w.engine.script().specs.last().expect("spec").argv.clone();
    assert!(!argv.iter().any(|a| a == "--continue"));

    w.engine.set(vec![]);
    stop(&w, "a").await;
    w.engine
        .play([vec![], vec![agent(StateHint::Unknown)], vec![stale_idle()]]);
    let failed = start(&w, "a", StartMode::Continue).await;
    assert_eq!(code(failed), ErrorCode::ContinueFailed);

    w.create("c", "other").await.expect("other");
    let unsupported = start(&w, "c", StartMode::Continue).await;
    assert_eq!(code(unsupported), ErrorCode::Unsupported);
}

#[tokio::test(start_paused = true)]
async fn t25_every_start_sets_the_permission_mode_once() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    for mode in [StartMode::Fresh, StartMode::Continue] {
        comes_up(&w);
        start(&w, "a", mode).await.expect("start");
        assert_eq!(flag(&w, "--permission-mode"), ["manual"]);
        w.engine.set(vec![]);
        stop(&w, "a").await;
    }
}

#[tokio::test(start_paused = true)]
async fn t26_stop_types_exit_only_into_a_listening_agent() {
    let w = world();
    w.started("a").await;
    for hint in [StateHint::Idle, StateHint::Working] {
        w.engine.forget();
        w.engine.set(vec![agent(hint)]);
        exits_on_request(&w);
        assert_eq!(stop(&w, "a").await, None);
        assert_eq!(w.engine.writes(), ["submit", "close"]);
        assert_eq!(w.engine.script().submitted, ["/exit"]);
    }

    let mut unnamed = agent(StateHint::Idle);
    unnamed.agent = None;
    for found in [
        agent(StateHint::Blocked),
        agent(StateHint::Unknown),
        unnamed,
        stale_idle(),
    ] {
        w.engine.forget();
        w.engine.script().finds = VecDeque::from([vec![found.clone()]]);
        stop(&w, "a").await;
        assert_eq!(w.engine.writes(), ["close"], "{found:?}");
    }

    // Never exits: closed after the wait.
    w.engine.forget();
    w.engine.set(vec![agent(StateHint::Idle)]);
    let began = Instant::now();
    stop(&w, "a").await;
    assert_eq!(began.elapsed().as_secs(), 20);
    assert_eq!(w.engine.writes(), ["submit", "close"]);

    w.engine.set(vec![stale_idle()]);
    w.engine.script().close_error = Some(EngineError::Timeout);
    let detail = stop(&w, "a").await.expect("a note");
    assert!(detail.contains("could not be closed"), "{detail}");
    assert_eq!(w.view("a").await.reason, StatusReason::Stopped);
}

#[tokio::test(start_paused = true)]
async fn t18_a_start_brings_a_gone_engine_back() {
    let w = world();
    w.started("a").await;
    w.engine.script().down = true;
    let failed = start(&w, "a", StartMode::Fresh).await;
    assert_eq!(code(failed), ErrorCode::EngineUnavailable);

    w.engine.script().can_start = true;
    comes_up(&w);
    start(&w, "a", StartMode::Fresh).await.expect("start");

    // Also for the first start of a bot.
    w.create("b", "claude").await.expect("create");
    w.engine.script().down = true;
    comes_up(&w);
    start(&w, "b", StartMode::Fresh).await.expect("first start");
}

#[tokio::test(start_paused = true)]
async fn a_bot_whose_server_is_gone_is_stopped_and_can_be_started() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    comes_up(&w);
    start(&w, "a", StartMode::Fresh).await.expect("start");

    // A server that does not answer may still hold the agent.
    w.engine.script().down = true;
    assert_eq!(reason(&w, "a").await, StatusReason::Unavailable);
    w.engine.script().down = false;

    w.engine.script().gone = true;
    assert_eq!(reason(&w, "a").await, StatusReason::Missing);

    // It can be started again, which may bring the server back.
    w.engine.script().can_start = true;
    comes_up(&w);
    start(&w, "a", StartMode::Continue).await.expect("continue");

    w.engine.script().can_start = false;
    w.engine.script().gone = true;
    stop(&w, "a").await;
    assert_eq!(reason(&w, "a").await, StatusReason::Stopped);
    let command = Command::RemoveBot {
        bot: name("a"),
        force: true,
    };
    w.run(command).await.expect("remove");
}

#[tokio::test(start_paused = true)]
async fn a_second_start_is_refused_while_one_is_under_way() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    w.create("b", "claude").await.expect("create");
    // The agent is typed and leaves at once: the first start fails after a while.
    w.engine
        .play([vec![], vec![agent(StateHint::Unknown)], vec![stale_idle()]]);
    let first = start(&w, "a", StartMode::Fresh);
    let second = async {
        tokio::task::yield_now().await;
        let began = tokio::time::Instant::now();
        let refused = start(&w, "a", StartMode::Fresh).await;
        (refused, began.elapsed())
    };
    let (first, (second, waited)) = tokio::join!(first, second);
    assert_eq!(code(first), ErrorCode::StartFailed);
    let second = second.expect_err("refused");
    assert_eq!(second.code, ErrorCode::BotBusy);
    assert_eq!(waited, std::time::Duration::ZERO, "it did not queue");
    assert_eq!(w.engine.script().specs.len(), 1);

    // Once the first has ended, another try is taken. Another bot never waits.
    comes_up(&w);
    start(&w, "a", StartMode::Fresh).await.expect("start");
    comes_up(&w);
    start(&w, "b", StartMode::Fresh).await.expect("start");
}

async fn reason(w: &World, bot: &str) -> StatusReason {
    match w.run(Command::GetBot { bot: name(bot) }).await {
        Ok(CommandOutput::Bot(view)) => view.reason,
        other => panic!("{other:?}"),
    }
}
