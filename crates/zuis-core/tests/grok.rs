//! Grok over the fake engine: its screen decides the status, and it is asked
//! which conversation it is in.

mod support;

use std::sync::Arc;

use support::*;
use zuis_core::terminal::{Found, StateHint, TerminalAgent, builtin_profiles};
use zuis_core::{Command, Core, CoreError, ErrorCode, StartMode, StatusReason};
use zuis_grok::Grok;

const READY: &str = "minimal · /help\n❯\nstatus";
const WORKING: &str = "⠸ Waiting for response… 1.1s\n❯\nstatus";
const TRUST: &str = "Do you trust the contents of this directory?\ny Yes, proceed\nn No, quit";
const ID: &str = "22222222-2222-4222-8222-222222222222";

fn report() -> String {
    format!(
        "  Shell version: 2.0.25 [unified]\n  Session ID: {ID}\n  Context: 0 / 1 tokens\n{READY}"
    )
}

/// Herdr's answer, which is idle for nearly every screen of Grok.
fn grok(hint: StateHint) -> Found {
    Found {
        foreground: vec!["grok".into()],
        agent: Some("grok".into()),
        ..agent(hint)
    }
}

async fn start(w: &World, mode: StartMode) -> Result<(), CoreError> {
    w.engine.play([vec![], vec![grok(StateHint::Idle)]]);
    let command = Command::StartBot {
        bot: name("a"),
        mode,
        message: None,
        from_bot: None,
    };
    w.run(command).await.map(|_| ())
}

/// A started bot `a` on a screen that is ready.
async fn setup() -> World {
    let mut w = world();
    let kinds = kinds().with(Arc::new(Grok::new()));
    let profiles = MemoryProfiles::new(builtin_profiles(&kinds).expect("profiles"));
    let agent = TerminalAgent::new(w.runtimes(Arc::new(Saved::everything())), kinds);
    w.core = Core::new(
        w.registry.clone(),
        w.runtimes(Arc::new(Saved::everything())),
        Arc::new(profiles),
        vec![Arc::new(agent)],
    );
    w.create("a", "grok").await.expect("create");
    w.engine.script().screen = Some(READY.into());
    start(&w, StartMode::Fresh).await.expect("start");
    w.engine.set(vec![grok(StateHint::Idle)]);
    w.engine.forget();
    w
}

async fn stored(w: &World) -> Option<String> {
    let view = w.view("a").await;
    let zuis_core::AgentBinding::Terminal(terminal) = view.binding.agent else {
        panic!("not in a terminal");
    };
    terminal.agent_session
}

fn stop(w: &World) -> impl Future<Output = Result<zuis_core::CommandOutput, CoreError>> {
    w.engine.script().after_submit = None;
    w.run(Command::StopBot { bot: name("a") })
}

#[tokio::test(start_paused = true)]
async fn a_working_screen_refuses_a_send_though_the_engine_says_idle() {
    let w = setup().await;
    w.engine.script().screen = Some(WORKING.into());
    assert_eq!(w.view("a").await.reason, StatusReason::Working);
    let refused = w.send("a", "hi").await.expect_err("working");
    assert_eq!(refused.code, ErrorCode::BotWorking);
    assert!(w.engine.script().submitted.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_question_or_an_unknown_screen_is_never_typed_at() {
    let w = setup().await;
    for (screen, hint, code) in [
        (TRUST, StateHint::Idle, ErrorCode::BotBlocked),
        ("something new", StateHint::Idle, ErrorCode::BotNotReady),
        ("something new", StateHint::Blocked, ErrorCode::BotBlocked),
    ] {
        w.engine.script().screen = Some(screen.into());
        w.engine.set(vec![grok(hint)]);
        let refused = w.send("a", "hi").await.expect_err("refused");
        assert_eq!(refused.code, code, "{screen}");
    }
    assert!(w.engine.script().submitted.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_start_at_the_trust_question_ends_blocked_and_types_nothing() {
    let w = setup().await;
    stop(&w).await.expect("stop");
    w.engine.forget();
    w.engine.script().screen = Some(TRUST.into());
    start(&w, StartMode::Fresh).await.expect("start");
    assert_eq!(w.view("a").await.reason, StatusReason::Blocked);
    assert!(w.engine.script().submitted.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stop_asks_for_the_session_and_keeps_the_answer() {
    let w = setup().await;
    let started = stored(&w).await;
    w.engine.script().screen = Some(report());
    stop(&w).await.expect("stop");
    assert_eq!(w.engine.script().submitted, ["/session-info", "/quit"]);
    assert_ne!(started.as_deref(), Some(ID));
    assert_eq!(stored(&w).await.as_deref(), Some(ID));
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_working_asks_nothing() {
    let w = setup().await;
    w.engine.script().screen = Some(WORKING.into());
    stop(&w).await.expect("stop");
    assert_eq!(w.engine.script().submitted, ["/quit"]);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_starts_a_conversation_is_followed_by_the_question() {
    let w = setup().await;
    w.send("a", "hello").await.expect("sent");
    assert_eq!(w.engine.script().submitted, ["hello"]);
    w.engine.forget();
    w.engine.script().screen = Some(report());
    w.send("a", "/new").await.expect("sent");
    assert_eq!(w.engine.script().submitted, ["/new", "/session-info"]);
    assert_eq!(stored(&w).await.as_deref(), Some(ID));
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_types_the_kinds_key_and_nothing_at_a_ready_agent() {
    let w = setup().await;
    let interrupt = || w.run(Command::Interrupt { bot: name("a") });
    interrupt().await.expect("nothing to end");
    assert!(w.engine.writes().is_empty(), "{:?}", w.engine.writes());
    w.engine.script().screen = Some(WORKING.into());
    interrupt().await.expect("interrupt");
    assert_eq!(w.engine.writes(), ["keys"]);
}
