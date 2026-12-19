//! When a bot was last active: what went to it through zuis, and what its
//! agent saved since.

mod support;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use support::*;
use zuis_core::terminal::{
    Host, KindTable, SessionFiles, StateHint, TerminalAgent, builtin_profiles,
};
use zuis_core::{Command, CommandOutput, Core, Key, StartMode, Timestamp};

/// The conversation was written when the test says.
#[derive(Default)]
struct Written(Mutex<Option<SystemTime>>);

impl SessionFiles for Written {
    fn exists(&self, _: &Path, _: &Path, _: &str) -> bool {
        true
    }
    fn stamp(&self, _: &Path, _: &Path, _: &str) -> Option<(u64, SystemTime)> {
        self.0.lock().expect("lock").map(|at| (1, at))
    }
}

fn host() -> (World, Arc<Written>) {
    let mut w = world();
    let files = Arc::new(Written::default());
    let kinds = KindTable::default();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds).with_host(Host {
        user_home: "/".into(),
        config_dir: None,
        sessions: files.clone(),
    });
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    (w, files)
}

/// Later than anything before it, on any clock.
async fn tick() -> Timestamp {
    tokio::time::sleep(Duration::from_millis(5)).await;
    std::thread::sleep(Duration::from_millis(5));
    Timestamp::now_utc()
}

async fn start(w: &World, message: Option<&str>) -> CommandOutput {
    w.engine.play([
        vec![],
        vec![agent(StateHint::Idle)],
        vec![agent(StateHint::Idle)],
    ]);
    w.run(Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: message.map(str::to_owned),
    })
    .await
    .expect("start")
}

#[tokio::test(start_paused = true)]
async fn a_start_a_message_and_keys_each_count() {
    let (w, _) = host();
    w.create("a", "claude").await.expect("create");
    assert_eq!(w.view("a").await.last_active_at, None);

    let before = tick().await;
    let CommandOutput::Bot(view) = start(&w, None).await else {
        panic!("not a bot");
    };
    assert!(view.last_active_at.is_some_and(|at| at >= before));
    assert_eq!(w.record("a").last_active_at, view.last_active_at);

    w.engine.set(vec![agent(StateHint::Idle)]);
    let before = tick().await;
    w.send("a", "hi").await.expect("send");
    let sent = w.view("a").await.last_active_at;
    assert!(sent.is_some_and(|at| at >= before), "{sent:?}");

    let before = tick().await;
    w.keys("a", &[Key::Enter], None).await.expect("keys");
    let keyed = w.view("a").await.last_active_at;
    assert!(keyed.is_some_and(|at| at >= before), "{keyed:?}");
}

#[tokio::test(start_paused = true)]
async fn a_refused_message_does_not_count() {
    let (w, _) = host();
    w.create("a", "claude").await.expect("create");
    start(&w, None).await;
    let started = w.record("a").last_active_at;
    w.engine.set(vec![agent(StateHint::Blocked)]);
    tick().await;
    w.send("a", "hi").await.expect_err("blocked");
    assert_eq!(w.view("a").await.last_active_at, started);
}

#[tokio::test(start_paused = true)]
async fn a_start_with_a_message_answers_with_when_it_went() {
    let (w, _) = host();
    w.create("a", "claude").await.expect("create");
    let CommandOutput::StartedWithMessage { bot, message } = start(&w, Some("hi")).await else {
        panic!("no message");
    };
    assert_eq!(bot.last_active_at, Some(message.expect("sent").at));
}

#[tokio::test(start_paused = true)]
async fn what_the_agent_saved_counts_when_it_is_newer() {
    let (w, files) = host();
    w.create("a", "claude").await.expect("create");
    start(&w, None).await;
    let started = w.record("a").last_active_at.expect("started");
    for (offset, expected) in [(60, 60), (-60, 0)] {
        let at = started + time::Duration::seconds(offset);
        *files.0.lock().expect("lock") = Some(at.into());
        let want = started + time::Duration::seconds(expected);
        assert_eq!(w.view("a").await.last_active_at, Some(want), "{offset}");
    }
}
