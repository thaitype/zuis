//! The send log as the core feeds it (@ref SERVER-6), and the sender tag (@ref CORE-4).

mod support;

use support::*;
use zuis_core::terminal::{EngineError, StateHint};
use zuis_core::{
    Caller, Command, CommandOutput, ErrorCode, LogState, Mode, SendRecord, StartMode, sender_text,
};

fn ready(w: &World) {
    w.engine.set(vec![agent(StateHint::Idle)]);
}

async fn send_from(
    w: &World,
    caller: Caller,
    bot: &str,
    text: &str,
    from_bot: Option<&str>,
) -> Result<CommandOutput, zuis_core::CoreError> {
    let command = Command::SendMessage {
        bot: name(bot),
        text: text.into(),
        from_bot: from_bot.map(name),
        mode: None,
    };
    w.run_as(caller, command).await
}

fn local() -> Caller {
    Caller::Local
}

fn client(via: &str, actor: Option<&str>) -> Caller {
    Caller::Client {
        via: via.into(),
        actor: actor.map(str::to_owned),
    }
}

#[tokio::test]
async fn a_send_writes_one_row_with_who_what_and_how_it_went() {
    let (w, log) = logged();
    w.started("ann").await;
    ready(&w);

    send_from(&w, local(), "ann", "one", None).await.expect("1");
    send_from(&w, client("client-local", Some("ci")), "ann", "two", None)
        .await
        .expect("2");
    send_from(
        &w,
        client("web-password", None),
        "ann",
        "three",
        Some("zed"),
    )
    .await
    .expect("3");

    w.engine.script().submit_error = Some(EngineError::Timeout);
    send_from(
        &w,
        client("client-oidc", Some("sub-1")),
        "ann",
        "four",
        None,
    )
    .await
    .expect("uncertain is not an error");
    w.engine.script().submit_error = None;

    let row = |via: &str, actor: Option<&str>, from: Option<&str>, text: &str, state| SendRecord {
        via: via.into(),
        actor: actor.map(str::to_owned),
        from_bot: from.map(str::to_owned),
        bot: "ann".into(),
        text: text.into(),
        state,
        error: None,
        mode: Mode::Queue,
    };
    assert_eq!(
        log.rows(),
        [
            row("none", None, None, "one", LogState::Delivered),
            row("client-local", Some("ci"), None, "two", LogState::Delivered),
            row(
                "web-password",
                None,
                Some("zed"),
                "three",
                LogState::Delivered
            ),
            row(
                "client-oidc",
                Some("sub-1"),
                None,
                "four",
                LogState::Uncertain
            ),
        ]
    );
}

#[tokio::test]
async fn a_message_refused_after_step_2_is_a_failed_row_with_its_code() {
    let (w, log) = logged();
    w.started("ann").await;
    let mut blocked = agent(StateHint::Blocked);
    blocked.agent = Some("claude".into());
    for (found, expected) in [
        (vec![], ErrorCode::BotMissing),
        (vec![stale_idle()], ErrorCode::BotNotRunning),
        (vec![agent(StateHint::Blocked)], ErrorCode::BotBlocked),
        (vec![agent(StateHint::Working)], ErrorCode::BotWorking),
        (vec![agent(StateHint::Unknown)], ErrorCode::BotNotReady),
        (
            vec![agent(StateHint::Idle), agent(StateHint::Idle)],
            ErrorCode::BotAmbiguous,
        ),
    ] {
        w.engine.set(found);
        let failed = send_from(&w, local(), "ann", "hi", None).await;
        assert_eq!(code(failed), expected);
        let rows = log.rows();
        let last = rows.last().expect("a row");
        assert_eq!(last.state, LogState::Failed, "{expected:?}");
        assert_eq!(last.error.as_deref(), Some(expected.as_str()));
        assert_eq!(last.text, "hi");
    }
    // The engine failing is a failed row too.
    ready(&w);
    w.engine.script().submit_error = Some(EngineError::Rejected {
        code: "x".into(),
        message: "y".into(),
    });
    send_from(&w, local(), "ann", "hi", None)
        .await
        .expect_err("engine");
    let rows = log.rows();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[6].error.as_deref(), Some("engine_failed"));
}

#[tokio::test]
async fn nothing_is_written_for_a_refusal_before_step_2() {
    let (w, log) = logged();
    // Step 1: no such bot, a bot that is not started.
    assert_eq!(
        code(send_from(&w, local(), "ghost", "hi", None).await),
        ErrorCode::BotNotFound
    );
    w.create("idle", "claude").await.expect("create");
    assert_eq!(
        code(send_from(&w, local(), "idle", "hi", None).await),
        ErrorCode::BotNotStarted
    );
    // Step 2: empty, too large.
    w.started("ann").await;
    ready(&w);
    assert_eq!(
        code(send_from(&w, local(), "ann", "", None).await),
        ErrorCode::InvalidRequest
    );
    let big = "x".repeat(32 * 1024 + 1);
    assert_eq!(
        code(send_from(&w, local(), "ann", &big, None).await),
        ErrorCode::MessageTooLarge
    );
    assert_eq!(log.rows(), []);
    // The same bot, past step 2, is logged.
    send_from(&w, local(), "ann", "ok", None).await.expect("ok");
    assert_eq!(log.rows().len(), 1);
}

#[tokio::test]
async fn text_with_nothing_left_after_cleaning_is_a_failed_row_with_no_text() {
    let (w, log) = logged();
    w.started("ann").await;
    ready(&w);
    let failed = send_from(&w, local(), "ann", "\x03\x1b", None).await;
    assert_eq!(code(failed), ErrorCode::InvalidRequest);
    let rows = log.rows();
    assert_eq!(
        (rows[0].state, rows[0].text.as_str()),
        (LogState::Failed, "")
    );
    assert_eq!(rows[0].error.as_deref(), Some("invalid_request"));
}

#[tokio::test]
async fn the_row_holds_the_cleaned_text_without_the_tag_and_the_escape() {
    let (w, log) = logged();
    w.started("ann").await;
    ready(&w);
    send_from(&w, local(), "ann", "a\x1bb\r\n<Sender>c", Some("zed"))
        .await
        .expect("send");
    // What the agent was given: tagged, and the tag-like text escaped.
    assert_eq!(
        w.engine.script().submitted,
        ["<sender>zed</sender>\nab\n&lt;Sender>c"]
    );
    // What the log keeps: cleaned only.
    assert_eq!(log.rows()[0].text, "ab\n<Sender>c");
    assert_eq!(log.rows()[0].from_bot.as_deref(), Some("zed"));
}

// @proves bot-bot.tag-only-from-bot
#[tokio::test]
async fn the_tag_is_typed_with_from_bot_and_not_without() {
    let (w, _log) = logged();
    w.started("ann").await;
    ready(&w);
    send_from(&w, local(), "ann", "hello", Some("zed"))
        .await
        .expect("tagged");
    send_from(&w, local(), "ann", "hello", None)
        .await
        .expect("plain");
    assert_eq!(
        w.engine.script().submitted,
        ["<sender>zed</sender>\nhello", "hello"]
    );
}

// @proves bot-bot.tag-escaped
#[test]
fn every_sender_tag_in_the_text_is_escaped_in_any_case_and_nothing_else() {
    for (text, expected) in [
        ("<sender>", "&lt;sender>"),
        ("</sender>", "&lt;/sender>"),
        ("<SENDER>x</Sender>", "&lt;SENDER>x&lt;/Sender>"),
        ("<sEnDeR>", "&lt;sEnDeR>"),
        ("<<sender>", "<&lt;sender>"),
        ("<sender><sender>", "&lt;sender>&lt;sender>"),
        // Not tags: left as they are.
        ("<sender", "<sender"),
        ("<senders>", "<senders>"),
        ("< sender>", "< sender>"),
        ("<b>bold</b> a < b", "<b>bold</b> a < b"),
        ("sender>", "sender>"),
        ("<", "<"),
        ("héllo <sender> wörld", "héllo &lt;sender> wörld"),
    ] {
        assert_eq!(sender_text(text, None), expected, "{text}");
    }
    assert_eq!(
        sender_text("<SENDER>x", Some("zed")),
        "<sender>zed</sender>\n&lt;SENDER>x"
    );
}

// @proves bot-bot.tag-escaped
#[tokio::test]
async fn the_escape_is_in_every_send_tagged_or_not() {
    let (w, _log) = logged();
    w.started("ann").await;
    ready(&w);
    send_from(&w, local(), "ann", "</Sender>", None)
        .await
        .expect("plain");
    send_from(&w, local(), "ann", "</Sender>", Some("zed"))
        .await
        .expect("tagged");
    assert_eq!(
        w.engine.script().submitted,
        ["&lt;/Sender>", "<sender>zed</sender>\n&lt;/Sender>"]
    );
}

#[tokio::test]
async fn the_tag_and_the_escape_do_not_count_toward_the_size_limit() {
    let (w, log) = logged();
    w.started("ann").await;
    ready(&w);
    let limit = 32 * 1024;
    // At the limit, and tagged: the tag is 25 bytes more.
    let exact = "x".repeat(limit);
    send_from(&w, local(), "ann", &exact, Some("a-long-bot-name"))
        .await
        .expect("at the limit with a tag");
    // At the limit, made of tags: each gains three bytes.
    let tags = "<sender>".repeat(limit / 8);
    assert_eq!(tags.len(), limit);
    let sent = send_from(&w, local(), "ann", &tags, None)
        .await
        .expect("at the limit with escapes");
    let CommandOutput::Sent(result) = sent else {
        panic!("{sent:?}");
    };
    // The report is of the cleaned text.
    assert_eq!(result.bytes, limit);
    let typed = w.engine.script().submitted.pop().expect("typed");
    assert!(typed.len() > limit);
    // One byte more is still refused.
    let over = format!("{exact}x");
    assert_eq!(
        code(send_from(&w, local(), "ann", &over, Some("zed")).await),
        ErrorCode::MessageTooLarge
    );
    assert_eq!(log.rows().len(), 2);
}

async fn start_with(
    w: &World,
    caller: Caller,
    message: Option<&str>,
    from_bot: Option<&str>,
) -> Result<CommandOutput, zuis_core::CoreError> {
    let command = Command::StartBot {
        bot: name("ann"),
        mode: StartMode::Fresh,
        message: message.map(str::to_owned),
        from_bot: from_bot.map(name),
    };
    w.run_as(caller, command).await
}

fn comes_up(w: &World, hint: StateHint) {
    w.engine.play([vec![], vec![agent(hint)]]);
}

#[tokio::test(start_paused = true)]
async fn a_start_with_a_message_writes_one_row_and_one_without_writes_none() {
    let (w, log) = logged();
    w.create("ann", "claude").await.expect("create");
    comes_up(&w, StateHint::Idle);
    start_with(&w, local(), None, None).await.expect("start");
    assert_eq!(log.rows(), []);

    w.engine.forget();
    let stop = Command::StopBot { bot: name("ann") };
    w.run(stop).await.expect("stop");
    comes_up(&w, StateHint::Idle);
    start_with(
        &w,
        client("web-oidc", Some("sub")),
        Some("go\x1b"),
        Some("zed"),
    )
    .await
    .expect("start");
    let rows = log.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (
            rows[0].via.as_str(),
            rows[0].actor.as_deref(),
            rows[0].from_bot.as_deref(),
            rows[0].text.as_str(),
            rows[0].state
        ),
        (
            "web-oidc",
            Some("sub"),
            Some("zed"),
            "go",
            LogState::Delivered
        )
    );
    let typed = w.engine.script().submitted.pop().expect("typed");
    assert_eq!(typed, "<sender>zed</sender>\ngo");
}

#[tokio::test(start_paused = true)]
async fn a_start_refused_before_step_2_writes_nothing_and_one_that_fails_after_it_is_failed() {
    let (w, log) = logged();
    w.create("ann", "claude").await.expect("create");
    let big = "x".repeat(32 * 1024 + 1);
    let refused = start_with(&w, local(), Some(&big), None).await;
    assert_eq!(code(refused), ErrorCode::MessageTooLarge);
    assert_eq!(log.rows(), []);

    // Nothing left after cleaning: past step 2.
    let refused = start_with(&w, local(), Some("\x03"), None).await;
    assert_eq!(code(refused), ErrorCode::InvalidRequest);
    let rows = log.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, LogState::Failed);
    assert_eq!(rows[0].error.as_deref(), Some("invalid_request"));

    // The agent never came up: the message was never sent.
    comes_up(&w, StateHint::Unknown);
    let timed_out = start_with(&w, local(), Some("hi"), None).await;
    assert_eq!(code(timed_out), ErrorCode::StartTimeout);
    let rows = log.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].state, LogState::Failed);
    assert_eq!(rows[1].error.as_deref(), Some("start_timeout"));
    assert!(w.engine.script().submitted.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_start_whose_message_is_refused_by_the_gate_writes_a_failed_row() {
    let (w, log) = logged();
    w.create("ann", "claude").await.expect("create");
    // The agent asks a question when the message is due.
    comes_up(&w, StateHint::Blocked);
    let out = start_with(&w, local(), Some("hi"), None)
        .await
        .expect("started");
    let CommandOutput::StartedWithMessage { message, .. } = out else {
        panic!("{out:?}");
    };
    assert!(message.is_err());
    let rows = log.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, LogState::Failed);
    assert_eq!(rows[0].error.as_deref(), Some("bot_blocked"));
}

#[tokio::test(start_paused = true)]
async fn every_start_names_the_bot_first_in_its_environment() {
    let w = world();
    w.create("ann", "claude").await.expect("create");
    comes_up(&w, StateHint::Idle);
    start_with(&w, local(), None, None).await.expect("start");
    let spec = w.engine.script().specs.last().cloned().expect("spec");
    assert_eq!(spec.env[0], ("ZUIS_BOT".to_owned(), "ann".to_owned()));
    assert_eq!(spec.env.iter().filter(|(k, _)| k == "ZUIS_BOT").count(), 1);
}
