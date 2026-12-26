//! Following the conversation the agent is in.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use support::*;
use zuis_claude::SessionFiles;
use zuis_core::terminal::{Host, StateHint, TerminalAgent, builtin_profiles};
use zuis_core::{
    AgentBinding, Command, CommandOutput, Core, ErrorCode, ProfileName, SessionSummary, StartMode,
    Timestamp, Transcript, Window,
};

const S1: &str = "00000000-0000-4000-8000-000000000001";
const S2: &str = "00000000-0000-4000-8000-000000000002";
const S3: &str = "00000000-0000-4000-8000-000000000003";

/// Transcripts and hook logs in memory.
#[derive(Default)]
struct Files {
    /// By id: when it was written, and what is in it.
    saved: Mutex<BTreeMap<String, (i64, String)>>,
    logs: Mutex<BTreeMap<String, String>>,
}

impl Files {
    fn save(&self, id: &str, at: i64, raw: String) {
        self.saved
            .lock()
            .expect("lock")
            .insert(id.into(), (at, raw));
    }

    /// What the hook would append for the one bot there is.
    fn tell(&self, id: &str) {
        let mut logs = self.logs.lock().expect("lock");
        let log = logs.values_mut().next().expect("a bot was started");
        log.push_str(&format!("{{\"session_id\":\"{id}\"}}\n"));
    }
}

impl SessionFiles for Files {
    fn exists(&self, _: &Path, _: &Path, id: &str) -> bool {
        self.saved.lock().expect("lock").contains_key(id)
    }

    fn read(&self, _: &Path, _: &Path, id: &str) -> Option<String> {
        Some(self.saved.lock().expect("lock").get(id)?.1.clone())
    }

    fn head(&self, config: &Path, home: &Path, id: &str) -> Option<String> {
        self.read(config, home, id)
    }

    fn list(&self, _: &Path, _: &Path) -> Vec<(String, Timestamp)> {
        let saved = self.saved.lock().expect("lock");
        let at = |s| Timestamp::from_unix_timestamp(s).expect("time");
        saved.iter().map(|(id, f)| (id.clone(), at(f.0))).collect()
    }

    fn log_path(&self, label: &str) -> Option<PathBuf> {
        Some(format!("/srv/st'ate/{label}.jsonl").into())
    }

    fn clear_log(&self, label: &str) -> std::io::Result<()> {
        let mut logs = self.logs.lock().expect("lock");
        logs.insert(label.into(), String::new());
        Ok(())
    }

    fn log(&self, label: &str) -> Option<String> {
        self.logs.lock().expect("lock").get(label).cloned()
    }

    fn remove_log(&self, label: &str) {
        self.logs.lock().expect("lock").remove(label);
    }
}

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
    files: Arc<Files>,
}

async fn setup() -> Setup {
    let mut w = world();
    let files = Arc::new(Files::default());
    let kinds = kinds_with(files.clone());
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds).with_host(Host {
        user_home: "/srv/u".into(),
        env: Vec::new(),
    });
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    w.create("a", "claude").await.expect("create");
    Setup { w, files }
}

impl Setup {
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
async fn a_removed_bot_leaves_no_log() {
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
