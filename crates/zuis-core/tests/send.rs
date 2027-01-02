mod support;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use support::*;
use zuis_core::terminal::Found;
use zuis_core::terminal::{EngineError, StateHint, builtin_profiles};
use zuis_core::{
    AgentProvider, Binding, BotName, Command, CommandOutput, Core, CoreError, Delivery, ErrorCode,
    Input, Key, NewAgent, Observed, PaneSize, Profile, Ready, ScreenRequest, ScreenText,
    SendOutcome, StartMode, Started, StatusReason,
};

/// A provider with no terminal, no label and no process.
struct PlainProvider;

#[async_trait]
impl AgentProvider for PlainProvider {
    fn provider_kind(&self) -> &'static str {
        "terminal"
    }
    fn bind(
        &self,
        _bot: &BotName,
        _profile: &Profile,
        _runtime: &zuis_core::RuntimeName,
    ) -> Option<NewAgent> {
        None
    }
    async fn start(
        &self,
        _binding: &Binding,
        _profile: &Profile,
        _mode: StartMode,
    ) -> Result<Started, CoreError> {
        Err(CoreError::new(ErrorCode::Unsupported, "plain"))
    }
    async fn stop(&self, _binding: &Binding) -> Result<Option<String>, CoreError> {
        Ok(None)
    }
    async fn prepare(&self, _binding: &Binding) -> Result<Ready, CoreError> {
        Ok(Ready {
            session: "plain".into(),
        })
    }
    async fn type_in(
        &self,
        _binding: &Binding,
        _ready: &Ready,
        text: &str,
        _from_bot: Option<&BotName>,
    ) -> Result<Delivery, CoreError> {
        Ok(Delivery {
            outcome: SendOutcome::Delivered,
            bytes: text.len(),
            removed_chars: 0,
            detail: Some("plain".into()),
        })
    }
    async fn observe(&self, _binding: &Binding) -> Observed {
        StatusReason::Ready.into()
    }
    async fn peek(
        &self,
        _binding: &Binding,
        _request: &ScreenRequest,
    ) -> Result<ScreenText, CoreError> {
        Ok(ScreenText {
            text: "plain".into(),
            size: None,
        })
    }
}

#[tokio::test]
async fn t1_the_shared_layer_only_needs_a_provider() {
    let w = world();
    assert_eq!(code(w.send("ghost", "hi").await), ErrorCode::BotNotFound);
    assert!(w.engine.calls().is_empty());

    w.started("a").await;
    let profiles = builtin_profiles(&kinds()).expect("profiles");
    let core = Core::new(
        w.registry.clone(),
        w.runtimes(Arc::new(Saved::everything())),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(PlainProvider)],
    );
    let other = World { core, ..w };
    let sent = other.send("a", "hi").await.expect("send");
    let CommandOutput::Sent(result) = sent else {
        panic!("{sent:?}");
    };
    assert_eq!(result.detail.as_deref(), Some("plain"));
    assert!(other.engine.calls().is_empty());
    let keys = other.keys("a", &[Key::Enter], None).await;
    assert_eq!(code(keys), ErrorCode::Unsupported);
}

#[tokio::test]
async fn t2_look_before_writing() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    w.send("a", "hi").await.expect("send");
    // Two looks, each with one read of the screen.
    assert_eq!(w.engine.calls(), ["find", "peek", "find", "peek", "submit"]);
}

#[tokio::test]
async fn t3_no_text_once_the_agent_has_gone() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![stale_idle()]);
    assert_eq!(code(w.send("a", "rm x").await), ErrorCode::BotNotRunning);
    assert!(w.engine.writes().is_empty());
    assert_eq!(w.view("a").await.reason, StatusReason::NotRunning);
}

#[tokio::test]
async fn t4_only_an_idle_agent_gets_text() {
    let w = world();
    w.started("a").await;
    let mut other_agent = agent(StateHint::Idle);
    other_agent.agent = Some("other".into());
    let mut no_name = agent(StateHint::Idle);
    no_name.agent = None;
    for (found, expected, status) in [
        (
            agent(StateHint::Blocked),
            ErrorCode::BotBlocked,
            StatusReason::Blocked,
        ),
        (
            agent(StateHint::Working),
            ErrorCode::BotWorking,
            StatusReason::Working,
        ),
        (
            agent(StateHint::Unknown),
            ErrorCode::BotNotReady,
            StatusReason::Unknown,
        ),
        (other_agent, ErrorCode::BotNotReady, StatusReason::Unknown),
        (no_name, ErrorCode::BotNotReady, StatusReason::Unknown),
    ] {
        w.engine.set(vec![found]);
        assert_eq!(code(w.send("a", "hi").await), expected);
        assert_eq!(w.view("a").await.reason, status);
    }
    assert!(w.engine.writes().is_empty());
}

#[tokio::test]
async fn t5_one_pane_exactly() {
    let w = world();
    w.started("a").await;
    for (found, expected, status) in [
        (vec![], ErrorCode::BotMissing, StatusReason::Missing),
        (
            vec![agent(StateHint::Idle), agent(StateHint::Idle)],
            ErrorCode::BotAmbiguous,
            StatusReason::Ambiguous,
        ),
    ] {
        w.engine.set(found);
        assert_eq!(code(w.send("a", "hi").await), expected);
        assert_eq!(code(w.keys("a", &[Key::Enter], None).await), expected);
        assert_eq!(w.view("a").await.reason, status);
    }
    assert!(w.engine.writes().is_empty());
}

#[tokio::test]
async fn t6_size_limit_and_cleaned_text() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    let exact = "x".repeat(32 * 1024);
    w.send("a", &exact).await.expect("at the limit");
    let over = format!("{exact}x");
    assert_eq!(code(w.send("a", &over).await), ErrorCode::MessageTooLarge);

    w.engine.forget();
    let sent = w.send("a", "a\x1bb\r\nc").await.expect("send");
    let CommandOutput::Sent(result) = sent else {
        panic!("{sent:?}");
    };
    assert_eq!((result.bytes, result.removed_chars), (4, 1));
    assert_eq!(w.engine.script().submitted, ["ab\nc"]);
    for empty in ["", "\x03\x1b"] {
        assert_eq!(code(w.send("a", empty).await), ErrorCode::InvalidRequest);
    }
    assert_eq!(w.engine.script().submitted.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn t7_one_send_at_a_time_per_bot() {
    let w = world();
    w.started("a").await;
    w.started("b").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    w.engine.script().submit_delay = Duration::from_secs(1);
    let (one, two) = tokio::join!(w.send("a", "1"), w.send("a", "2"));
    one.expect("first");
    two.expect("second");
    assert_eq!(w.engine.script().most_running, 1);

    w.engine.script().submit_delay = Duration::from_secs(60);
    w.engine.script().slow_label = Some("zuis-a-".into());
    let slow = w.send("a", "slow");
    let others = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        let quick = tokio::time::timeout(Duration::from_secs(1), w.send("b", "quick")).await;
        quick.expect("b is not held up").expect("b");
        assert_eq!(code(w.send("a", "waits").await), ErrorCode::BotBusy);
    };
    let (slow, ()) = tokio::join!(slow, others);
    slow.expect("slow");
}

#[tokio::test]
async fn t8_no_answer_is_uncertain() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    for error in [EngineError::Timeout, EngineError::Lost] {
        w.engine.script().submit_error = Some(error);
        w.engine.forget();
        let sent = w.send("a", "hi").await.expect("not an error");
        let CommandOutput::Sent(result) = sent else {
            panic!("{sent:?}");
        };
        assert_eq!(result.outcome, SendOutcome::Uncertain);
        assert_eq!(w.engine.writes(), ["submit"], "sent once");
    }
    let rejected = EngineError::Rejected {
        code: "x".into(),
        message: "y".into(),
    };
    for (error, expected) in [
        (EngineError::NotFound, ErrorCode::BotMissing),
        (rejected, ErrorCode::EngineFailed),
        (
            EngineError::Unavailable("z".into()),
            ErrorCode::EngineUnavailable,
        ),
    ] {
        w.engine.script().submit_error = Some(error);
        assert_eq!(code(w.send("a", "hi").await), expected);
    }
}

#[tokio::test]
async fn t9_create_makes_a_record_and_touches_no_engine() {
    let w = world();
    let mut labels = HashSet::new();
    for i in 0..1000 {
        let bot = format!("b{i}");
        w.create(&bot, "claude").await.expect("create");
        let label = w.label(&bot);
        let random = label.strip_prefix(&format!("zuis-{bot}-")).expect("prefix");
        assert!(random.len() == 8 && random.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(labels.insert(random.to_owned()), "repeated {random}");
    }
    w.create("x", "other").await.expect("other");
    let made = w.homes.0.lock().expect("homes").clone();
    assert_eq!(made[0].1, "CLAUDE.md");
    assert_eq!(made[1000].1, "AGENTS.md");
    assert_eq!(code(w.create("x", "claude").await), ErrorCode::BotExists);
    assert_eq!(code(w.create("y", "nope").await), ErrorCode::ProfileUnknown);
    assert_eq!(w.homes.0.lock().expect("homes").len(), 1001);
    let view = w.view("x").await;
    assert_eq!(
        (view.reason, view.binding.epoch),
        (StatusReason::Created, 0)
    );
    assert!(w.engine.calls().is_empty());
}

#[tokio::test]
async fn t15_bots_come_in_pages_of_50() {
    let w = world();
    for i in 0..120 {
        w.create(&format!("b{i:03}"), "claude")
            .await
            .expect("create");
    }
    let mut after = None;
    let mut sizes = Vec::new();
    let mut seen = HashSet::new();
    loop {
        let command = Command::ListBots {
            query: None,
            after,
            limit: 200,
        };
        let Ok(CommandOutput::Bots { items, next }) = w.run(command).await else {
            panic!("not a list");
        };
        sizes.push(items.len());
        assert!(sizes.len() <= 3, "the cursor does not move on");
        seen.extend(items.into_iter().map(|v| v.binding.bot));
        after = next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(sizes, [50, 50, 20]);
    assert_eq!(seen.len(), 120);
    let command = Command::ListBots {
        query: Some("b11".into()),
        after: None,
        limit: 10,
    };
    let Ok(CommandOutput::Bots { items, next }) = w.run(command).await else {
        panic!("not a list");
    };
    assert_eq!((items.len(), next), (10, None));
}

#[tokio::test]
async fn t19_keys_check_epoch_and_process_but_not_the_hint() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Blocked)]);
    let stale = w.keys("a", &[Key::Enter], Some(0)).await;
    assert_eq!(code(stale), ErrorCode::StaleEpoch);
    assert!(w.engine.calls().is_empty());
    for hint in [StateHint::Blocked, StateHint::Unknown, StateHint::Working] {
        w.engine.set(vec![agent(hint)]);
        w.keys("a", &[Key::Down, Key::Enter], Some(1))
            .await
            .expect("keys");
    }
    assert_eq!(w.engine.writes(), ["keys", "keys", "keys"]);

    w.engine.forget();
    w.engine.set(vec![stale_idle()]);
    let gone = w.keys("a", &[Key::Char('t')], None).await;
    assert_eq!(code(gone), ErrorCode::BotNotRunning);
    let many = w.keys("a", &[Key::Enter; 65], None).await;
    assert_eq!(code(many), ErrorCode::InvalidRequest);
    let control = w.keys("a", &[Key::Char('\x03')], None).await;
    assert_eq!(code(control), ErrorCode::InvalidKey);
    let alt = w.keys("a", &[Key::Alt('\x1b')], None).await;
    assert_eq!(code(alt), ErrorCode::InvalidKey);
    assert!(w.engine.writes().is_empty());

    w.engine.set(vec![agent(StateHint::Idle)]);
    w.engine.script().keys_error = Some(EngineError::Lost);
    let error = w.keys("a", &[Key::Enter], None).await.expect_err("lost");
    assert!(!error.retry_safe);
}

#[tokio::test]
async fn t19_text_prints_and_has_a_limit() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Blocked)]);
    let typed = |text: &str| Command::SendKeys {
        bot: name("a"),
        keys: vec![Input::Text(text.to_owned())],
        epoch: None,
    };
    for bad in ["", "a\nb", "a\tb", "\x1b[A", "a\u{9b}"] {
        assert_eq!(
            code(w.run(typed(bad)).await),
            ErrorCode::InvalidKey,
            "{bad:?}"
        );
    }
    let long = "ก".repeat(10_001);
    assert_eq!(code(w.run(typed(&long)).await), ErrorCode::InvalidRequest);
    let split = Command::SendKeys {
        bot: name("a"),
        keys: vec![
            Input::Text("a".repeat(5_000)),
            Input::Text("b".repeat(5_001)),
        ],
        epoch: None,
    };
    assert_eq!(code(w.run(split).await), ErrorCode::InvalidRequest);
    assert!(w.engine.writes().is_empty());

    w.run(typed(&"ก".repeat(10_000))).await.expect("the limit");
    w.run(typed("สวัสดี 👍🏽")).await.expect("text");
    assert_eq!(w.engine.writes(), ["keys", "keys"]);
}

#[tokio::test]
async fn t19_ctrl_z_is_refused_for_claude_code_only() {
    let w = world();
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    let batch = [Key::Char('y'), Key::Ctrl('z'), Key::Enter];
    let refused = w.keys("a", &batch, None).await;
    assert_eq!(code(refused), ErrorCode::KeyNotAllowed);
    assert!(
        w.engine.writes().is_empty(),
        "nothing of the request is typed"
    );
    w.keys("a", &[Key::Ctrl('y')], None).await.expect("C-y");

    w.create("x", "other").await.expect("other");
    let mut binding = w.record("x");
    binding.lifecycle = zuis_core::Lifecycle::Started;
    zuis_core::BotRegistry::save(&*w.registry, &binding).expect("save");
    w.engine.set(vec![Found {
        foreground: vec!["other".into()],
        agent: Some("other".into()),
        ..agent(StateHint::Idle)
    }]);
    w.keys("x", &[Key::Ctrl('z')], None)
        .await
        .expect("the other kind takes it");
    assert_eq!(w.engine.writes(), ["keys", "keys"]);
}

#[tokio::test]
async fn t19_resize_has_limits_and_needs_a_running_agent() {
    let w = world();
    let resize = |cols, rows| Command::ResizeBot {
        bot: name("a"),
        size: PaneSize { cols, rows },
    };
    w.create("b", "claude").await.expect("create");
    let never = w
        .run(Command::ResizeBot {
            bot: name("b"),
            size: PaneSize {
                cols: 100,
                rows: 30,
            },
        })
        .await;
    assert_eq!(code(never), ErrorCode::BotNotRunning);
    w.started("a").await;
    w.engine.set(vec![agent(StateHint::Idle)]);
    w.engine.forget();
    for (cols, rows) in [(39, 30), (301, 30), (100, 9), (100, 101)] {
        let refused = w.run(resize(cols, rows)).await;
        assert_eq!(code(refused), ErrorCode::InvalidRequest, "{cols}x{rows}");
    }
    assert!(w.engine.writes().is_empty());

    w.run(resize(40, 10)).await.expect("smallest");
    // Not a message: a working or blocked agent takes it too.
    for hint in [StateHint::Working, StateHint::Blocked] {
        w.engine.set(vec![agent(hint)]);
        w.run(resize(300, 100)).await.expect("largest");
    }
    assert_eq!(
        w.engine.writes(),
        ["resize 40x10", "resize 300x100", "resize 300x100"]
    );

    w.engine.forget();
    w.engine.set(vec![stale_idle()]);
    let gone = w.run(resize(100, 30)).await;
    assert_eq!(code(gone), ErrorCode::BotNotRunning);
    w.run(Command::StopBot { bot: name("a") })
        .await
        .expect("stop");
    w.engine.forget();
    let stopped = w.run(resize(100, 30)).await;
    assert_eq!(code(stopped), ErrorCode::BotNotRunning);
    assert!(w.engine.writes().is_empty());
}

#[tokio::test]
async fn t23_nothing_reaches_a_bot_that_is_not_started() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    let mut binding = w.record("a");
    for lifecycle in [zuis_core::Lifecycle::Created, zuis_core::Lifecycle::Stopped] {
        binding.lifecycle = lifecycle;
        zuis_core::BotRegistry::save(&*w.registry, &binding).expect("save");
        let peek = Command::PeekBot {
            bot: name("a"),
            screen: ScreenRequest::text(10),
        };
        assert_eq!(code(w.send("a", "hi").await), ErrorCode::BotNotStarted);
        assert_eq!(
            code(w.keys("a", &[Key::Enter], None).await),
            ErrorCode::BotNotStarted
        );
        assert_eq!(code(w.run(peek).await), ErrorCode::BotNotStarted);
    }
    assert!(w.engine.calls().is_empty());
}
