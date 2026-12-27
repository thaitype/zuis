//! Following the conversation the agent is in.

mod support;

use std::path::Path;
use std::sync::Arc;

use support::*;
use zuis_core::terminal::{Host, StateHint, TerminalAgent, builtin_profiles};
use zuis_core::{
    AgentBinding, Command, CommandOutput, Core, ErrorCode, ProfileName, SessionSummary, StartMode,
    Transcript, Window,
};

const S1: &str = "00000000-0000-4000-8000-000000000001";
const S2: &str = "00000000-0000-4000-8000-000000000002";
const S3: &str = "00000000-0000-4000-8000-000000000003";

fn said(text: &str) -> String {
    format!("{{\"type\":\"user\",\"message\":{{\"content\":{text:?}}}}}\n")
}

fn cleared(parent: &str, via: &str) -> String {
    format!(
        "{{\"type\":\"derived-from\",\"sessions\":[{{\"id\":\"{parent}\",\"via\":\"{via}\"}}]}}\n"
    )
}

struct Setup {
    w: World,
    files: Arc<Saved>,
    local: Arc<TestLocal>,
}

async fn setup() -> Setup {
    setup_with(Vec::new()).await
}

async fn setup_with(defaults: Vec<(String, String)>) -> Setup {
    setup_host(defaults, Vec::new()).await
}

/// The same, with the defaults zuisd gives every bot (`ZUIS_URL`, `ZUIS_HOME`) and the
/// variables of zuisd's own environment.
async fn setup_host(defaults: Vec<(String, String)>, env: Vec<(String, String)>) -> Setup {
    let mut w = world();
    let files = Arc::new(Saved::default());
    let kinds = kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let (runtimes, local) = w.runtimes_saved(files.clone());
    let agent = TerminalAgent::new(runtimes.clone(), kinds)
        .with_host(Host {
            user_home: "/srv/u".into(),
            env,
        })
        .with_defaults(defaults);
    w.core = Core::new(
        w.registry.clone(),
        runtimes,
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    w.create("a", "claude").await.expect("create");
    Setup { w, files, local }
}

impl Setup {
    /// A start of the bot `bot`.
    async fn start_bot(&self, bot: &str) -> Result<CommandOutput, zuis_core::CoreError> {
        self.w.engine.play([
            vec![stale_idle()],
            vec![stale_idle()],
            vec![agent(StateHint::Idle)],
        ]);
        self.w
            .run(Command::StartBot {
                bot: name(bot),
                mode: StartMode::Fresh,
                message: None,
                from_bot: None,
            })
            .await
    }

    async fn start(&self, mode: StartMode) -> Result<CommandOutput, zuis_core::CoreError> {
        self.w.engine.play([
            vec![stale_idle()],
            vec![stale_idle()],
            vec![agent(StateHint::Idle)],
        ]);
        let command = Command::StartBot {
            bot: name("a"),
            mode,
            message: None,
            from_bot: None,
        };
        self.w.run(command).await
    }

    /// The arguments of the last start.
    fn argv(&self) -> Vec<String> {
        let script = self.w.engine.script();
        script.specs.last().expect("spec").argv.clone()
    }

    fn after(&self, flag: &str) -> Option<String> {
        let argv = self.argv();
        let at = argv.iter().position(|a| a == flag)?;
        argv.get(at + 1).cloned()
    }

    async fn session(&self) -> String {
        let bot = name("a");
        let Ok(CommandOutput::Bot(view)) = self.w.run(Command::GetBot { bot }).await else {
            panic!("no bot");
        };
        let AgentBinding::Terminal(terminal) = view.binding.agent else {
            panic!("not a terminal bot");
        };
        terminal.agent_session.expect("a session")
    }

    async fn transcript(&self) -> Transcript {
        let command = Command::GetTranscript {
            bot: name("a"),
            window: Window::default(),
        };
        match self.w.run(command).await {
            Ok(CommandOutput::Transcript(found)) => found,
            other => panic!("{other:?}"),
        }
    }

    async fn sessions(&self) -> Vec<SessionSummary> {
        match self.w.run(Command::ListSessions { bot: name("a") }).await {
            Ok(CommandOutput::Sessions(found)) => found,
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn every_start_passes_the_hook_as_json_with_the_path_quoted() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    let settings = s.after("--settings").expect("settings");
    let settings: serde_json::Value = serde_json::from_str(&settings).expect("json");
    let hook = &settings["hooks"]["SessionStart"][0]["hooks"][0];
    assert_eq!(hook["type"], "command");
    let command = hook["command"].as_str().expect("command");
    assert!(
        command.starts_with("{ cat; echo; } >> '/srv/st'\\''ate/zuis-a-"),
        "{command}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_last_id_the_hook_told_is_the_session() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    let made = s.after("--session-id").expect("id");
    assert_eq!(s.session().await, made);

    s.files.tell(&made);
    s.files.tell(S2);
    assert_eq!(s.session().await, S2);
    // Stored, so it holds without the log.
    s.files.logs.lock().expect("lock").clear();
    assert_eq!(s.session().await, S2);
}

#[tokio::test(start_paused = true)]
async fn only_a_uuid_is_taken_from_the_log() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    s.files.tell(S2);
    for bad in ["--help", "../x", "00000000-0000-4000-8000-00000000000A"] {
        s.files.tell(bad);
    }
    {
        let mut logs = s.files.logs.lock().expect("lock");
        logs.values_mut().for_each(|log| log.push_str("{half a li"));
    }
    assert_eq!(s.session().await, S2);
}

#[tokio::test(start_paused = true)]
async fn continue_resumes_the_newest_session_that_was_saved() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    let made = s.after("--session-id").expect("id");
    s.w.engine.set(vec![]);
    let nothing = s
        .start(StartMode::Continue)
        .await
        .expect_err("nothing said");
    assert_eq!(nothing.code, ErrorCode::NoSession);

    s.files.save(S1, 1, said("one"));
    s.files.tell(&made);
    s.files.tell(S1);
    // `/clear` was the last thing: there is an id and no file yet.
    s.files.tell(S2);
    s.start(StartMode::Continue).await.expect("start");
    assert_eq!(s.after("--resume").as_deref(), Some(S1));
    assert_eq!(s.session().await, S1);
    assert!(!s.argv().iter().any(|a| a == "--continue"));
}

#[tokio::test(start_paused = true)]
async fn a_start_keeps_what_the_last_run_told_and_then_empties_the_log() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    s.files.tell(S2);
    s.files.save(S2, 1, said("two"));
    s.w.engine.set(vec![]);
    // Nobody has read the bot since `/clear`, and the next start fails after
    // the log was emptied.
    s.w.engine.play([
        vec![stale_idle()],
        vec![stale_idle()],
        vec![agent(StateHint::Unknown)],
        vec![stale_idle()],
    ]);
    let command = Command::StartBot {
        bot: name("a"),
        mode: StartMode::Continue,
        message: None,
        from_bot: None,
    };
    let failed = s.w.run(command).await.expect_err("fails");
    assert_eq!(failed.code, ErrorCode::ContinueFailed);
    s.w.engine.set(vec![]);
    s.start(StartMode::Continue).await.expect("start");
    assert_eq!(s.after("--resume").as_deref(), Some(S2));

    s.w.engine.set(vec![]);
    s.start(StartMode::Fresh).await.expect("start");
    let made = s.after("--session-id").expect("id");
    assert_eq!(s.session().await, made, "not what the run before said");
}

#[tokio::test(start_paused = true)]
async fn without_the_hook_clear_is_followed_through_the_files() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    let made = s.after("--session-id").expect("id");
    s.files.save(&made, 10, said("one"));
    // Not from `/clear`, from somebody else, and older than the bot's own.
    s.files.save(S1, 30, cleared(&made, "fork"));
    s.files.save(S3, 40, cleared(S1, "clear"));
    s.files.save(
        "00000000-0000-4000-8000-000000000009",
        5,
        cleared(&made, "clear"),
    );
    assert_eq!(s.session().await, made);

    s.files.save(S2, 20, cleared(&made, "clear"));
    assert_eq!(s.session().await, S2);
}

#[tokio::test(start_paused = true)]
async fn the_transcript_and_the_sessions_are_the_bots() {
    let s = setup().await;
    let empty = s.transcript().await;
    assert_eq!((empty.total, empty.session_id), (0, None));
    assert_eq!(s.sessions().await, []);

    s.start(StartMode::Fresh).await.expect("start");
    let made = s.after("--session-id").expect("id");
    // Nothing is shown for an id without a file, however new other files are.
    let long = format!("word {}", "x".repeat(200));
    s.files.save(
        S1,
        10,
        said("<command-name>/clear</command-name>") + &said(&long),
    );
    s.files.save("not-a-session", 30, said("no"));
    let nothing = s.transcript().await;
    assert_eq!((nothing.total, nothing.session_id), (0, Some(made.clone())));

    s.files.save(&made, 20, said("hello\n there"));
    let found = s.transcript().await;
    assert_eq!(found.session_id.as_deref(), Some(made.as_str()));
    assert_eq!(found.turns[0].text.as_deref(), Some("hello\n there"));

    let list = s.sessions().await;
    let seen: Vec<_> = list.iter().map(|i| (i.id.as_str(), i.is_active)).collect();
    assert_eq!(seen, [(made.as_str(), true), (S1, false)]);
    assert_eq!(list[0].name, "hello there");
    assert_eq!(list[1].name, long[..80]);
}

#[tokio::test(start_paused = true)]
async fn another_kind_of_agent_has_no_transcript() {
    let s = setup().await;
    s.w.create("c", "other").await.expect("create");
    let bot = name("c");
    for command in [
        Command::GetTranscript {
            bot: bot.clone(),
            window: Window::default(),
        },
        Command::ListSessions { bot },
    ] {
        let failed = s.w.run(command).await.expect_err("unsupported");
        assert_eq!(failed.code, ErrorCode::Unsupported);
    }
}

#[tokio::test(start_paused = true)]
async fn a_removed_bot_has_no_log_left_because_the_runtime_destroyed_it() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    s.w.engine.set(vec![]);
    let bot = name("a");
    s.w.run(Command::StopBot { bot: bot.clone() })
        .await
        .expect("stop");
    s.w.run(Command::RemoveBot { bot, force: false })
        .await
        .expect("rm");
    // The kind only forgets what it kept; the file goes with `Runtime::destroy`
    // (@ref CORE-13), since `BotFiles` writes nothing else.
    assert_eq!(*s.local.destroyed.lock().expect("lock"), ["a"]);
    assert!(s.files.logs.lock().expect("lock").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_profile_with_settings_of_its_own_is_refused() {
    use zuis_core::ProfileSpec;
    use zuis_core::terminal::resolve_profile;
    let resolve = |kind: &str, command: &str| {
        let spec = ProfileSpec {
            kind: kind.into(),
            command: command.into(),
            ..ProfileSpec::default()
        };
        let name = ProfileName::new("p").expect("name");
        resolve_profile(&name, spec, &kinds(), Path::new("/srv/u"))
    };
    for command in ["claude --settings x.json", "claude --settings={}"] {
        let failed = resolve("claude-code", command).expect_err("refused");
        assert!(failed.reason.contains("--settings"), "{}", failed.reason);
    }
    resolve("claude-code", "claude --setting-sources project").expect("another flag");
    resolve("other", "other --settings x").expect("not its flag");
}

#[tokio::test(start_paused = true)]
async fn a_create_that_cannot_be_saved_lets_the_runtime_go_again() {
    let s = setup().await;
    s.w.registry
        .2
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(s.w.create("b", "claude").await.is_err());
    // What the runtime made for `b` (such as a volume) is not left behind.
    assert_eq!(*s.local.destroyed.lock().expect("lock"), ["b"]);
}

#[tokio::test(start_paused = true)]
async fn a_gone_runtime_is_a_stopped_bot_with_the_reason_gone_and_rm_still_works() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    *s.local.status.lock().expect("lock") =
        Some(zuis_core::RuntimeStatus::Gone(zuis_core::Missing::Volume));
    let CommandOutput::Bot(view) =
        s.w.run(Command::GetBot { bot: name("a") })
            .await
            .expect("get")
    else {
        panic!("not a bot")
    };
    assert_eq!(view.reason, zuis_core::StatusReason::Gone);
    assert_eq!(view.reason.status(), zuis_core::BotStatus::Stopped);
    s.w.run(Command::RemoveBot {
        bot: name("a"),
        force: false,
    })
    .await
    .expect("rm of a gone bot");
}

#[tokio::test(start_paused = true)]
async fn a_runtime_sets_the_environment_and_hands_credentials_in_as_files() {
    let s = setup().await;
    *s.local.agent_env.lock().expect("lock") = zuis_core::AgentEnv {
        set: vec![("ZUIS_HOME".into(), "/in/the/box".into())],
        from_files: vec![(
            "CLAUDE_CODE_OAUTH_TOKEN".into(),
            "/run/secrets/claude-oauth-token".into(),
        )],
    };
    s.start(StartMode::Fresh).await.expect("start");
    let spec = s.w.engine.script().specs.last().expect("spec").clone();
    assert!(
        spec.env
            .contains(&("ZUIS_HOME".into(), "/in/the/box".into()))
    );
    assert_eq!(spec.env.iter().filter(|(k, _)| k == "ZUIS_HOME").count(), 1);
    assert_eq!(
        spec.env_from_file,
        [(
            "CLAUDE_CODE_OAUTH_TOKEN".to_owned(),
            "/run/secrets/claude-oauth-token".to_owned()
        )]
    );
    // The profile reaches the runtime's start, so that it can pick the credentials.
    assert_eq!(
        s.local
            .started_with
            .lock()
            .expect("lock")
            .as_ref()
            .map(|p| p.to_string()),
        Some("claude".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn what_a_runtime_sets_replaces_the_defaults_of_zuisd_in_the_typed_line() {
    let s = setup_with(vec![
        ("ZUIS_URL".into(), "http://127.0.0.1:7430".into()),
        ("ZUIS_HOME".into(), "/srv/zuis".into()),
    ])
    .await;
    *s.local.agent_env.lock().expect("lock") = zuis_core::AgentEnv {
        set: vec![
            ("ZUIS_URL".into(), "unix:/in/the/box.sock".into()),
            ("ZUIS_HOME".into(), "/in/the/box".into()),
        ],
        from_files: Vec::new(),
    };
    s.start(StartMode::Fresh).await.expect("start");
    let env = s.w.engine.script().specs.last().expect("spec").env.clone();
    for (key, value) in [
        ("ZUIS_URL", "unix:/in/the/box.sock"),
        ("ZUIS_HOME", "/in/the/box"),
    ] {
        let all: Vec<_> = env.iter().filter(|(k, _)| k == key).collect();
        assert_eq!(all.len(), 1, "{key} once: {env:?}");
        assert_eq!(all[0].1, value);
    }
}

#[tokio::test(start_paused = true)]
async fn a_runtime_with_its_own_home_gets_its_config_dir_there_not_zuisds() {
    let s = setup_host(
        Vec::new(),
        vec![("CLAUDE_CONFIG_DIR".into(), "/srv/zuisd-own".into())],
    )
    .await;
    *s.local.agent_home.lock().expect("lock") = Some("/in/box".into());
    s.start(StartMode::Fresh).await.expect("start");
    let zuis_core::AgentBinding::Terminal(t) = s.w.record("a").agent else {
        panic!("no terminal bot")
    };
    let dir = t.config_dir.expect("a config dir");
    assert_eq!(
        (dir.path.as_str(), dir.explicit),
        ("/in/box/.claude", false)
    );
    let spec = s.w.engine.script().specs.last().expect("spec").clone();
    assert!(!format!("{spec:?}").contains("zuisd-own"), "{spec:?}");
}

/// A node with these profiles (`name`, command), whose runtime has a home of its own once
/// `agent_home` is set.
async fn setup_profiles(commands: &[(&str, &str)]) -> Setup {
    setup_profiles_at("/srv/u", commands).await
}

/// The same, for a zuisd whose user home is `user_home`.
async fn setup_profiles_at(user_home: &str, commands: &[(&str, &str)]) -> Setup {
    let mut w = world();
    let files = Arc::new(Saved::default());
    let kinds = kinds();
    let mut profiles = builtin_profiles(&kinds).expect("profiles");
    for (name, command) in commands {
        let spec = zuis_core::ProfileSpec {
            kind: "claude-code".into(),
            command: (*command).into(),
            ..zuis_core::ProfileSpec::default()
        };
        let name = ProfileName::new(*name).expect("name");
        profiles.insert(
            zuis_core::terminal::resolve_profile(&name, spec, &kinds, Path::new(user_home))
                .expect("profile"),
        );
    }
    let (runtimes, local) = w.runtimes_saved(files.clone());
    let agent = TerminalAgent::new(runtimes.clone(), kinds)
        .with_host(Host {
            user_home: user_home.into(),
            env: Vec::new(),
        })
        .with_defaults(vec![("ZUIS_HOME".into(), "/srv/zuis".into())]);
    w.core = Core::new(
        w.registry.clone(),
        runtimes,
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    Setup { w, files, local }
}

#[tokio::test(start_paused = true)]
async fn a_runtime_with_a_home_of_its_own_refuses_a_profile_with_a_path_of_zuisds_machine() {
    let refused = [
        ("cfg", "CLAUDE_CONFIG_DIR=/srv/own claude"),
        ("tilde", "CLAUDE_CONFIG_DIR=~/own claude"),
        ("other", "SOME_FILE=~/own/file claude"),
        ("home", "SOME_FILE=/srv/zuis/node/x claude"),
    ];
    let passing = [
        ("ca", "NODE_EXTRA_CA_CERTS=/etc/ssl/certs/x.pem claude"),
        ("rel", "CLAUDE_CONFIG_DIR=cfg claude"),
        // By components, not as text: /srv/ux is not under /srv/u.
        ("sibling", "SOME_FILE=/srv/ux/file claude"),
        // One value is one path, and a list is not split.
        ("list", "PATH=/usr/bin:/srv/u/bin claude"),
    ];
    let all: Vec<_> = refused.iter().chain(&passing).copied().collect();
    let s = setup_profiles(&all).await;
    // A runtime on zuisd's own machine takes all of them, at create.
    for (pname, _) in &all {
        s.w.create(&format!("l-{pname}"), pname)
            .await
            .expect("local");
    }
    *s.local.agent_home.lock().expect("lock") = Some("/in/box".into());
    for (pname, _) in &refused {
        let e = s.w.create(&format!("b-{pname}"), pname).await.unwrap_err();
        assert_eq!(
            e.code,
            zuis_core::ErrorCode::ProfileNotForRuntime,
            "{pname}"
        );
        assert!(
            e.message.starts_with(&format!("profile {pname} sets ")),
            "{}",
            e.message
        );
        assert!(
            e.message.contains(
                " to a path on the zuisd machine, which a local bot cannot see; use a path \
                 relative to the bot's home, or leave it out"
            ),
            "{}",
            e.message
        );
        assert!(
            zuis_core::BotRegistry::get(&*s.w.registry, &name(&format!("b-{pname}"))).is_none(),
            "{pname}: nothing was made"
        );
        // The same at start, for a bot that was made while the runtime took it.
        let e = s.start_bot(&format!("l-{pname}")).await.unwrap_err();
        assert_eq!(
            e.code,
            zuis_core::ErrorCode::ProfileNotForRuntime,
            "{pname}"
        );
    }
    for (pname, _) in &passing {
        s.w.create(&format!("b-{pname}"), pname).await.expect(pname);
        s.start_bot(&format!("l-{pname}")).await.expect(pname);
    }
}

#[tokio::test(start_paused = true)]
async fn a_zuisd_whose_user_home_is_the_root_does_not_refuse_every_path() {
    // Some service users have `/` as their home: every absolute path is under it.
    let s = setup_profiles_at(
        "/",
        &[
            ("ca", "NODE_EXTRA_CA_CERTS=/etc/ssl/certs/x.pem claude"),
            ("cfg", "CLAUDE_CONFIG_DIR=/srv/own claude"),
        ],
    )
    .await;
    *s.local.agent_home.lock().expect("lock") = Some("/in/box".into());
    s.w.create("a-ca", "ca").await.expect("a path of the image");
    let e = s.w.create("a-cfg", "cfg").await.unwrap_err();
    assert_eq!(e.code, zuis_core::ErrorCode::ProfileNotForRuntime);
}

#[tokio::test(start_paused = true)]
async fn a_start_says_whether_the_profile_names_the_config_folder() {
    let s = setup_profiles(&[("rel", "CLAUDE_CONFIG_DIR=cfg claude")]).await;
    for (profile, explicit) in [("claude", false), ("rel", true)] {
        s.w.create(profile, profile).await.expect("create");
        s.start_bot(profile).await.expect("start");
        assert_eq!(
            *s.local.started_explicit.lock().expect("lock"),
            explicit,
            "{profile}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_created_or_stopped_bot_whose_runtime_is_gone_shows_gone() {
    let s = setup().await;
    assert_eq!(reason_of(&s).await, zuis_core::StatusReason::Created);
    *s.local.status.lock().expect("lock") =
        Some(zuis_core::RuntimeStatus::Gone(zuis_core::Missing::Volume));
    assert_eq!(reason_of(&s).await, zuis_core::StatusReason::Gone);
    *s.local.status.lock().expect("lock") = None;
    s.start(StartMode::Fresh).await.expect("start");
    s.w.engine.set(vec![]);
    s.w.run(Command::StopBot { bot: name("a") })
        .await
        .expect("stop");
    assert_eq!(reason_of(&s).await, zuis_core::StatusReason::Stopped);
    *s.local.status.lock().expect("lock") =
        Some(zuis_core::RuntimeStatus::Gone(zuis_core::Missing::Volume));
    assert_eq!(reason_of(&s).await, zuis_core::StatusReason::Gone);
}

#[tokio::test(start_paused = true)]
async fn a_start_of_a_gone_bot_says_runtime_gone_whether_or_not_it_was_started() {
    let s = setup().await;
    let gone = || {
        *s.local.status.lock().expect("lock") = Some(zuis_core::RuntimeStatus::Gone(
            zuis_core::Missing::Container,
        ));
    };
    // Never started.
    gone();
    let first = s.start(StartMode::Fresh).await.expect_err("created");
    assert_eq!(first.code, ErrorCode::RuntimeGone);
    // Started, then the place goes: the same answer, not "is running".
    *s.local.status.lock().expect("lock") = None;
    s.start(StartMode::Fresh).await.expect("start");
    gone();
    let started = s.start(StartMode::Fresh).await.expect_err("started");
    assert_eq!(started.code, ErrorCode::RuntimeGone);
    assert_eq!(started.message, first.message);
    assert!(started.message.contains("Container"), "{}", started.message);
}

async fn reason_of(s: &Setup) -> zuis_core::StatusReason {
    match s
        .w
        .run(Command::GetBot { bot: name("a") })
        .await
        .expect("get")
    {
        CommandOutput::Bot(v) => v.reason,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_runtime_is_asked_about_the_program_before_it_is_typed() {
    let s = setup().await;
    s.start(StartMode::Fresh).await.expect("start");
    assert_eq!(*s.local.checked.lock().expect("lock"), ["claude"]);

    let s = setup().await;
    *s.local.command_error.lock().expect("lock") = Some(zuis_core::CoreError::new(
        zuis_core::ErrorCode::StartFailed,
        "the command `claude` is not in the image x",
    ));
    let e = s.start(StartMode::Fresh).await.expect_err("refused");
    assert!(
        e.message.contains("`claude`") && e.message.contains("image x"),
        "{}",
        e.message
    );
    // Nothing was typed.
    assert!(s.w.engine.script().specs.is_empty());
}
