//! What is typed and pressed, by what two looks at a Claude Code bot say.

mod support;

use support::*;
use tokio::time::Instant;
use zuis_core::terminal::StateHint;
use zuis_core::{Command, CommandOutput, ErrorCode, StartMode, StatusReason, WaitingFor};

const RULE: &str = "────────────────────────────────────────";

fn boxed(text: &str, below: &str) -> String {
    format!("{RULE}\n❯\u{a0}{text}\n{RULE}\n{below}\n")
}

fn ready() -> String {
    boxed("", "  ? for shortcuts")
}

/// The screens that are not ready, and what the bot waits for at each.
fn waiting() -> [(String, WaitingFor); 5] {
    let card = |rows: &str| format!("{RULE}\n{rows}\n");
    [
        (
            card(" Trust this folder?\n ❯ No, exit\n enter to confirm · esc to cancel"),
            WaitingFor::Trust,
        ),
        (card(" Select login method:"), WaitingFor::SignIn),
        (
            card(" Do you want to proceed?\n ❯ 1. Yes\n esc to cancel"),
            WaitingFor::Permission,
        ),
        (
            card("  Rewind\n  ↑/↓ to navigate · enter to continue · esc to cancel"),
            WaitingFor::Picker,
        ),
        (boxed("held", "  ? for shortcuts"), WaitingFor::Draft),
    ]
}

/// A started bot whose screen is this, with an idle hint.
async fn bot_at(screen: &str) -> World {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    w.engine.script().screen = Some(screen.to_owned());
    w.engine.forget();
    w
}

// @ref CORE-15
#[tokio::test]
async fn one_ready_look_is_not_enough_to_type() {
    for (second, refused) in [
        (boxed("", "  esc to interrupt"), ErrorCode::BotWorking),
        (boxed("held", ""), ErrorCode::BotBlocked),
    ] {
        let w = bot_at(&second).await;
        w.engine.script().screens = [ready()].into();
        assert_eq!(code(w.send("a", "hi").await), refused);
        assert!(w.engine.writes().is_empty(), "{:?}", w.engine.writes());
    }
}

#[tokio::test(start_paused = true)]
async fn the_two_looks_are_apart() {
    let w = bot_at(&ready()).await;
    let began = Instant::now();
    w.send("a", "hi").await.expect("send");
    assert!(began.elapsed().as_millis() >= 300, "{:?}", began.elapsed());
    assert_eq!(w.engine.calls(), ["find", "peek", "find", "peek", "submit"]);
    // A status that is only shown takes one look.
    w.engine.forget();
    assert_eq!(w.view("a").await.reason, StatusReason::Ready);
    assert_eq!(w.engine.calls(), ["find", "peek"]);
}

#[tokio::test]
async fn a_screen_that_is_not_ready_wins_over_the_hint() {
    for hint in [StateHint::Idle, StateHint::Blocked] {
        for (screen, expected) in waiting() {
            let w = bot_at(&screen).await;
            w.engine.set(vec![agent(hint)]);
            let view = w.view("a").await;
            assert_eq!(
                (view.reason, view.waiting_for),
                (StatusReason::Blocked, Some(expected))
            );
        }
    }
    // A question the engine saw and the screen does not name.
    let w = bot_at("new words").await;
    w.engine.set(vec![agent(StateHint::Blocked)]);
    let view = w.view("a").await;
    assert_eq!(view.waiting_for, Some(WaitingFor::Other));
    // A working hint always counts.
    let w = bot_at(&waiting()[4].0).await;
    w.engine.set(vec![agent(StateHint::Working)]);
    let view = w.view("a").await;
    assert_eq!(
        (view.reason, view.waiting_for),
        (StatusReason::Working, None)
    );
}

async fn interrupt(w: &World) -> Result<CommandOutput, zuis_core::CoreError> {
    let bot = name("a");
    w.run(Command::Interrupt { bot }).await
}

// @ref CORE-15
#[tokio::test]
async fn an_interrupt_answers_no_question() {
    for (screen, _) in waiting() {
        let w = bot_at(&screen).await;
        assert_eq!(code(interrupt(&w).await), ErrorCode::BotBlocked, "{screen}");
        assert!(w.engine.writes().is_empty(), "{screen}");
    }
    // At a bot that works the key goes, and at one whose state cannot be told
    // it does not.
    let w = bot_at(&ready()).await;
    w.engine.set(vec![agent(StateHint::Working)]);
    interrupt(&w).await.expect("interrupt");
    assert_eq!(w.engine.writes(), ["keys"]);
    let w = bot_at(&ready()).await;
    w.engine.set(vec![agent(StateHint::Unknown)]);
    assert_eq!(code(interrupt(&w).await), ErrorCode::BotNotReady);
    assert!(w.engine.writes().is_empty());
    let w = bot_at(&ready()).await;
    interrupt(&w).await.expect("interrupt");
    assert!(w.engine.writes().is_empty());
}

fn start_with(message: Option<&str>) -> Command {
    Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: message.map(str::to_owned),
        from_bot: None,
    }
}

// @ref CORE-15
#[tokio::test(start_paused = true)]
async fn nothing_is_typed_at_a_sign_in_or_into_a_draft() {
    let [_, sign_in, .., draft] = waiting();
    for (screen, expected) in [sign_in, draft] {
        // A stop types no exit command, and still closes the pane.
        let w = bot_at(&screen).await;
        w.run(Command::StopBot { bot: name("a") })
            .await
            .expect("stop");
        assert_eq!(w.engine.writes(), ["close"], "{screen}");

        // A start, without and with a message.
        for message in [None, Some("hi")] {
            let w = bot_at(&screen).await;
            // No agent when the start looks, one once it has typed the command.
            w.engine.play([
                vec![stale_idle()],
                vec![stale_idle()],
                vec![agent(StateHint::Idle)],
            ]);
            let output = w.run(start_with(message)).await.expect("start");
            let view = match output {
                CommandOutput::Bot(view) => view,
                CommandOutput::StartedWithMessage { bot, message } => {
                    let refused = message.expect_err("not sent");
                    assert_eq!(refused.code, ErrorCode::BotBlocked);
                    bot
                }
                other => panic!("{other:?}"),
            };
            assert_eq!(view.waiting_for, Some(expected));
            assert_eq!(w.engine.writes(), ["start"], "{screen}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_types_no_exit_into_a_draft_of_a_working_bot() {
    let w = bot_at(&boxed("held", "")).await;
    w.engine.set(vec![agent(StateHint::Working)]);
    w.run(Command::StopBot { bot: name("a") })
        .await
        .expect("stop");
    assert_eq!(w.engine.writes(), ["close"]);
}
