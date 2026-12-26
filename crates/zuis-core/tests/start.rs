//! A first message at start, resuming a chosen session, and the config
//! directory the agent is given.

mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use support::*;
use zuis_claude::SessionFiles;
use zuis_core::terminal::{Host, StateHint, TerminalAgent, builtin_profiles, resolve_profile};
use zuis_core::{
    AgentBinding, Command, CommandOutput, Core, CoreError, ErrorCode, ProfileName, ProfileSpec,
    SessionId, StartMode, StatusReason,
};

const ID: &str = "0aa35928-0c6e-4b3b-b033-d066bf6c28ce";

/// Has the session `ID` in one config directory, and notes where it was asked.
#[derive(Default)]
struct Files {
    there: Mutex<PathBuf>,
    /// Whether that directory has every other id too.
    any: std::sync::atomic::AtomicBool,
    asked: Mutex<Vec<PathBuf>>,
}

impl SessionFiles for Files {
    fn exists(&self, config_dir: &Path, _home: &Path, id: &str) -> bool {
        self.asked.lock().expect("lock").push(config_dir.into());
        let known = id == ID || self.any.load(std::sync::atomic::Ordering::Relaxed);
        known && *self.there.lock().expect("lock") == config_dir
    }
}

/// A world whose zuisd has `inherited` as its config directory variable, with a
/// profile `work` that sets its own.
fn host(inherited: Option<&str>) -> (World, Arc<Files>) {
    let mut w = world();
    let files = Arc::new(Files::default());
    *files.there.lock().expect("lock") = "/srv/u/.claude".into();
    let kinds = kinds_with(files.clone());
    let mut profiles = builtin_profiles(&kinds).expect("profiles");
    let spec = ProfileSpec {
        kind: "claude-code".into(),
        command: "CLAUDE_CONFIG_DIR=/srv/work claude".into(),
        ..ProfileSpec::default()
    };
    let work = ProfileName::new("work").expect("name");
    profiles.insert(resolve_profile(&work, spec, &kinds, Path::new("/srv/u")).expect("profile"));
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds).with_host(Host {
        user_home: "/srv/u".into(),
        env: env(inherited.map(str::to_owned)),
    });
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    (w, files)
}

fn comes_up(w: &World, hint: StateHint) {
    w.engine.play([vec![], vec![agent(hint)]]);
}

async fn start(
    w: &World,
    bot: &str,
    mode: StartMode,
    message: Option<&str>,
) -> Result<CommandOutput, CoreError> {
    w.run(Command::StartBot {
        bot: name(bot),
        mode,
        message: message.map(str::to_owned),
        from_bot: None,
    })
    .await
}

fn resume(id: &str) -> StartMode {
    StartMode::Resume(SessionId::new(id).expect("id"))
}

/// The variable and the argv of the last command typed.
fn typed(w: &World) -> (Vec<(String, String)>, Vec<String>) {
    let script = w.engine.script();
    let spec = script.specs.last().expect("a start");
    (spec.env.clone(), spec.argv.clone())
}

fn stored(w: &World, bot: &str) -> (Option<String>, Option<(String, bool)>) {
    let AgentBinding::Terminal(t) = w.record(bot).agent else {
        panic!("not a terminal bot");
    };
    (t.agent_session, t.config_dir.map(|c| (c.path, c.explicit)))
}

#[tokio::test(start_paused = true)]
async fn start_sends_its_message_once_ready() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    comes_up(&w, StateHint::Idle);
    let out = start(&w, "a", StartMode::Fresh, Some("first\u{1b} task")).await;
    let Ok(CommandOutput::StartedWithMessage { bot, message }) = out else {
        panic!("{out:?}");
    };
    assert_eq!((bot.reason, bot.binding.epoch), (StatusReason::Ready, 1));
    assert_eq!(message.expect("sent").removed_chars, 1);
    assert_eq!(w.engine.script().submitted, ["first task"]);
}

#[tokio::test(start_paused = true)]
async fn start_does_not_answer_a_question_with_its_message() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    comes_up(&w, StateHint::Blocked);
    let out = start(&w, "a", StartMode::Fresh, Some("task")).await;
    let Ok(CommandOutput::StartedWithMessage { bot, message }) = out else {
        panic!("{out:?}");
    };
    assert_eq!(bot.reason, StatusReason::Blocked);
    assert_eq!(message.expect_err("not sent").code, ErrorCode::BotBlocked);
    assert!(w.engine.script().submitted.is_empty());
    assert_eq!(w.record("a").epoch, 1, "started all the same");
}

#[tokio::test(start_paused = true)]
async fn start_says_a_message_was_not_sent_when_it_times_out() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    comes_up(&w, StateHint::Unknown);
    let failed = start(&w, "a", StartMode::Fresh, Some("task")).await;
    let failed = failed.expect_err("slow");
    assert_eq!(failed.code, ErrorCode::StartTimeout);
    assert!(failed.message.contains("not sent"), "{}", failed.message);
}

#[tokio::test(start_paused = true)]
async fn start_refuses_a_bad_message_before_anything_starts() {
    let w = world();
    w.create("a", "claude").await.expect("create");
    w.engine.forget();
    let huge = "x".repeat(40 * 1024);
    for (text, expected) in [
        ("", ErrorCode::InvalidRequest),
        ("\u{3}\u{1b}", ErrorCode::InvalidRequest),
        (huge.as_str(), ErrorCode::MessageTooLarge),
    ] {
        let out = start(&w, "a", StartMode::Fresh, Some(text)).await;
        assert_eq!(code(out), expected);
    }
    assert!(w.engine.calls().is_empty());
    assert_eq!(w.record("a").epoch, 0);
}

#[tokio::test(start_paused = true)]
async fn a_chosen_session_is_resumed_and_kept() {
    let (w, files) = host(None);
    w.create("a", "claude").await.expect("create");
    comes_up(&w, StateHint::Idle);
    let upper = ID.to_uppercase();
    start(&w, "a", resume(&upper), Some("go on"))
        .await
        .expect("resume");
    let argv = typed(&w).1;
    assert!(argv.windows(2).any(|p| p == ["--resume", ID]), "{argv:?}");
    assert!(!argv.contains(&"--session-id".to_owned()));
    assert_eq!(stored(&w, "a").0.as_deref(), Some(ID));
    assert_eq!(w.engine.script().submitted, ["go on"]);
    assert_eq!(files.asked.lock().expect("lock").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_session_that_is_not_the_bots_is_refused() {
    let (w, _files) = host(None);
    w.create("a", "claude").await.expect("create");
    w.create("c", "other").await.expect("create");
    let before = w.record("a");
    w.engine.forget();
    let other = "9dc77da0-289e-421d-b311-fc099deca07c";
    let out = start(&w, "a", resume(other), None).await;
    assert_eq!(code(out), ErrorCode::SessionNotFound);
    assert!(w.engine.calls().is_empty(), "nothing was started");
    assert_eq!(w.record("a"), before);
    let out = start(&w, "c", resume(ID), None).await;
    assert_eq!(code(out), ErrorCode::Unsupported);
}

#[test]
fn a_session_id_is_only_a_uuid() {
    for bad in [
        "",
        "latest",
        "../../../etc/passwd",
        "0aa359280c6e4b3bb033d066bf6c28ce",
        "0aa35928-0c6e-4b3b-b033-d066bf6c28c",
        "0aa35928-0c6e-4b3b-b033-d066bf6c28cg",
        "0aa35928/0c6e-4b3b-b033-d066bf6c28ce",
    ] {
        assert!(SessionId::new(bad).is_err(), "{bad:?}");
    }
}

fn no_agent_view() -> (String, String) {
    ("CLAUDE_CODE_DISABLE_AGENT_VIEW".into(), "1".into())
}

#[tokio::test(start_paused = true)]
async fn claude_code_always_starts_without_the_agent_view() {
    let kinds = kinds();
    let mut profiles = builtin_profiles(&kinds).expect("profiles");
    let spec = ProfileSpec {
        kind: "claude-code".into(),
        command: "CLAUDE_CODE_DISABLE_AGENT_VIEW=0 OTHER=x claude".into(),
        ..ProfileSpec::default()
    };
    let on = ProfileName::new("on").expect("name");
    profiles.insert(resolve_profile(&on, spec, &kinds, Path::new("/srv/u")).expect("profile"));
    let mut w = world();
    let provider = TerminalAgent::new(vec![w.engine.clone()], kinds);
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(provider)],
    );
    for (bot, profile) in [("a", "claude"), ("b", "on"), ("c", "other")] {
        w.create(bot, profile).await.expect("create");
        let mut up = agent(StateHint::Idle);
        if profile == "other" {
            up.foreground = vec!["other".into()];
            up.agent = Some("other".into());
        }
        w.engine.play([vec![], vec![up]]);
        start(&w, bot, StartMode::Fresh, None).await.expect("start");
        let (env, _) = typed(&w);
        let view: Vec<_> = env
            .iter()
            .filter(|(k, _)| *k == no_agent_view().0)
            .collect();
        if profile == "other" {
            assert!(view.is_empty(), "{env:?}");
        } else {
            assert_eq!(view, [&no_agent_view()], "{profile}: {env:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_config_dir_is_always_said_in_the_command() {
    let var = "CLAUDE_CONFIG_DIR".to_owned();
    for (inherited, profile, expected) in [
        (None, "claude", None),
        (Some(""), "claude", None),
        (Some("/srv/own"), "claude", Some("/srv/own")),
        (Some("/srv/own"), "work", Some("/srv/work")),
    ] {
        let (w, _files) = host(inherited);
        w.create("a", profile).await.expect("create");
        comes_up(&w, StateHint::Idle);
        start(&w, "a", StartMode::Fresh, None).await.expect("start");
        let (mut env, argv) = typed(&w);
        assert_eq!(env.remove(0), ("ZUIS_BOT".to_owned(), "a".to_owned()));
        assert_eq!(env.remove(0), no_agent_view());
        match expected {
            Some(dir) => {
                assert_eq!(env, [(var.clone(), dir.to_owned())]);
                assert_eq!(argv[0], "claude");
                assert_eq!(stored(&w, "a").1, Some((dir.to_owned(), true)));
            }
            None => {
                assert!(env.is_empty(), "{env:?}");
                assert_eq!(argv[..4], ["env", "-u", var.as_str(), "claude"]);
                let default = Some(("/srv/u/.claude".to_owned(), false));
                assert_eq!(stored(&w, "a").1, default);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_conversation_is_looked_for_where_it_was_written() {
    let (mut w, files) = host(Some("/srv/first"));
    w.create("a", "claude").await.expect("create");
    comes_up(&w, StateHint::Idle);
    start(&w, "a", StartMode::Fresh, None).await.expect("start");
    files.any.store(true, std::sync::atomic::Ordering::Relaxed);

    // zuisd comes back with another variable.
    let kinds = kinds_with(files.clone());
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let provider = TerminalAgent::new(vec![w.engine.clone()], kinds).with_host(Host {
        user_home: "/srv/u".into(),
        env: env(Some("/srv/second".into())),
    });
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(provider)],
    );
    let var = "CLAUDE_CONFIG_DIR".to_owned();
    for mode in [StartMode::Continue, resume(ID)] {
        *files.there.lock().expect("lock") = "/srv/first".into();
        w.engine.play([
            vec![stale_idle()],
            vec![stale_idle()],
            vec![agent(StateHint::Idle)],
        ]);
        start(&w, "a", mode, None).await.expect("start");
        assert_eq!(typed(&w).0[2], (var.clone(), "/srv/first".to_owned()));
    }
    // A fresh start takes what holds now.
    w.engine.play([
        vec![stale_idle()],
        vec![stale_idle()],
        vec![agent(StateHint::Idle)],
    ]);
    start(&w, "a", StartMode::Fresh, None).await.expect("start");
    assert_eq!(typed(&w).0[2].1, "/srv/second");
}

#[test]
fn the_variable_inside_the_command_is_refused() {
    let spec = ProfileSpec {
        kind: "claude-code".into(),
        command: "env CLAUDE_CONFIG_DIR=/x claude".into(),
        ..ProfileSpec::default()
    };
    let name = ProfileName::new("p").expect("name");
    let failed = resolve_profile(&name, spec, &kinds(), Path::new("/srv/u"));
    assert!(failed.is_err_and(|e| e.reason.contains("before the program")));
}

#[tokio::test(start_paused = true)]
async fn zuisd_says_where_it_is_at_every_start_and_the_profile_wins() {
    let (mut w, files) = host(None);
    let kinds = kinds_with(files);
    let mut profiles = builtin_profiles(&kinds).expect("profiles");
    for (name, command) in [
        ("claude", "claude".to_owned()),
        ("own", "ZUIS_URL=http://own:1 claude".to_owned()),
        (
            "both",
            "ZUIS_HOME=/own ZUIS_URL=http://own:1 claude".to_owned(),
        ),
    ] {
        let spec = ProfileSpec {
            kind: "claude-code".into(),
            command,
            ..ProfileSpec::default()
        };
        let name = ProfileName::new(name).expect("name");
        profiles
            .insert(resolve_profile(&name, spec, &kinds, Path::new("/srv/u")).expect("profile"));
    }
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds)
        .with_host(Host {
            user_home: "/srv/u".into(),
            env: Vec::new(),
        })
        .with_defaults(vec![
            ("ZUIS_URL".into(), "http://127.0.0.1:7430".into()),
            ("ZUIS_HOME".into(), "/srv/zuis".into()),
        ]);
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    for (profile, url, home) in [
        ("claude", "http://127.0.0.1:7430", "/srv/zuis"),
        ("own", "http://own:1", "/srv/zuis"),
        ("both", "http://own:1", "/own"),
    ] {
        w.create(profile, profile).await.expect("create");
        // Two starts: the second is of a bot that was stopped.
        for mode in [StartMode::Fresh, StartMode::Fresh] {
            comes_up(&w, StateHint::Idle);
            start(&w, profile, mode, None).await.expect("start");
            let (env, _) = typed(&w);
            let get = |key: &str| {
                let all: Vec<_> = env.iter().filter(|(k, _)| k == key).collect();
                assert_eq!(all.len(), 1, "{profile}: {key} once: {env:?}");
                all[0].1.clone()
            };
            assert_eq!(get("ZUIS_URL"), url, "{profile}");
            assert_eq!(get("ZUIS_HOME"), home, "{profile}");
            assert_eq!(get("ZUIS_BOT"), profile);
            w.run(Command::StopBot { bot: name(profile) })
                .await
                .expect("stop");
        }
    }
}
