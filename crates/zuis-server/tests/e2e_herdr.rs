//! The core against a real Herdr, in a session of its own with its own home and
//! XDG directories, so no server of the user is touched. Ignored by default:
//! it needs `herdr` (on PATH, or in HERDR_BIN) and `python3`. Run it with
//! `cargo test -p zuis-server --test e2e_herdr -- --ignored`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use zuis_claude::ClaudeCode;
use zuis_core::terminal::{
    AgentKind, BotLabel, Found, Host, KindTable, Launch, LaunchInput, TerminalAgent,
    TerminalEngine, builtin_profiles, resolve_profile,
};
use zuis_core::{
    AgentBinding, BotName, Caller, Command, CommandOutput, Context, Core, CoreError, ErrorCode,
    Input, Key, PaneSize, ProfileName, ProfileSpec, ScreenRequest, StartMode, StatusReason, Window,
};
use zuis_grok::Grok;
use zuis_herdr::{ENGINE, HerdrConfig, HerdrEngine};
use zuis_server::home::HomeDirs;
use zuis_server::registry::{ProfileBase, SqliteRegistry};

mod common;

/// Runs `cat`, which no engine takes for an agent.
struct Cat;

impl AgentKind for Cat {
    fn name(&self) -> &'static str {
        "cat"
    }

    fn process(&self) -> &'static str {
        "cat"
    }

    fn engine_agent(&self) -> Option<&'static str> {
        None
    }

    fn instruction_file(&self) -> &'static str {
        "AGENTS.md"
    }

    fn launch(&self, input: &LaunchInput) -> Result<Launch, CoreError> {
        Ok(Launch {
            argv: input.profile.argv.clone(),
            env: input.profile.env.clone(),
            session: None,
        })
    }
}

struct Sandbox {
    herdr: common::Herdr,
    engine: Arc<HerdrEngine>,
    core: Core,
}

impl Sandbox {
    async fn new() -> Self {
        let herdr = common::Herdr::new();
        let base = herdr.base().to_owned();
        let stand_in = herdr.stand_in();
        let grok = herdr.grok_stand_in();

        let config = HerdrConfig::session(&herdr.session, &base.join("c"), base.join("herdr.log"))
            .with_program(herdr.program.clone())
            .with_env(herdr.env.clone());
        let engine = Arc::new(HerdrEngine::new(config));

        let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())])
            .with(Arc::new(Cat))
            .with(Arc::new(Grok::new()));
        let mut profiles = builtin_profiles(&kinds).expect("builtins");
        for (name, kind, command) in [
            ("cat", "cat", "cat".to_owned()),
            (
                "stand-in",
                "claude-code",
                stand_in.to_str().expect("utf8").to_owned(),
            ),
            (
                "stand-in-grok",
                "grok",
                grok.to_str().expect("utf8").to_owned(),
            ),
        ] {
            let spec = ProfileSpec {
                kind: kind.into(),
                command,
                ..ProfileSpec::default()
            };
            let name = ProfileName::new(name).expect("name");
            profiles.insert(resolve_profile(&name, spec, &kinds, &base).expect("profile"));
        }
        let base_profiles = ProfileBase {
            fixed: profiles,
            kinds: kinds.clone(),
            user_home: base.clone(),
        };
        let registry = Arc::new(
            SqliteRegistry::open(&base.join("state"), &[ENGINE], base_profiles)
                .await
                .expect("state"),
        );
        let runtimes = Arc::new(zuis_core::RuntimeSet::new(vec![Arc::new(
            zuis_server::local::LocalRuntime::new(
                vec![engine.clone()],
                Arc::new(HomeDirs::in_dir(base.join("homes"))),
                base.join("state/sessions"),
            ),
        )]));
        let core = Core::new(
            registry.clone(),
            runtimes.clone(),
            registry,
            vec![Arc::new(TerminalAgent::new(runtimes, kinds).with_host(
                Host {
                    // The HOME of the Herdr server, and so of the agents.
                    user_home: base.join("h"),
                    env: Vec::new(),
                },
            ))],
        );
        Self {
            herdr,
            engine,
            core,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.herdr.base().join(name)
    }

    async fn run(&self, command: Command) -> Result<CommandOutput, CoreError> {
        let context = Context {
            caller: Caller::Local,
        };
        self.core.execute(&context, command).await
    }

    async fn status(&self, bot: &str) -> StatusReason {
        match self.run(Command::GetBot { bot: name(bot) }).await {
            Ok(CommandOutput::Bot(view)) => view.reason,
            other => panic!("{other:?}"),
        }
    }

    async fn wait_for(&self, bot: &str, status: StatusReason) {
        for _ in 0..100 {
            if self.status(bot).await == status {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{bot} did not become {}", status.as_str());
    }

    async fn create(&self, bot: &str, profile: &str) -> BotLabel {
        let command = Command::CreateBot {
            runtime: None,
            bot: name(bot),
            profile: ProfileName::new(profile).expect("name"),
            home: None,
        };
        let Ok(CommandOutput::Bot(view)) = self.run(command).await else {
            panic!("not created");
        };
        let AgentBinding::Terminal(terminal) = view.binding.agent else {
            panic!("not a terminal bot");
        };
        terminal.label
    }

    async fn start(&self, bot: &str, mode: StartMode) -> (StatusReason, u32) {
        let command = Command::StartBot {
            bot: name(bot),
            mode,
            message: None,
            from_bot: None,
        };
        match self.run(command).await {
            Ok(CommandOutput::Bot(view)) => (view.reason, view.binding.epoch),
            other => panic!("start: {other:?}"),
        }
    }

    async fn send(&self, bot: &str, text: &str) -> Result<CommandOutput, CoreError> {
        self.run(Command::SendMessage {
            bot: name(bot),
            text: text.into(),
            from_bot: None,
            mode: None,
        })
        .await
    }

    async fn keys(&self, bot: &str, keys: &[Key]) -> Result<CommandOutput, CoreError> {
        self.run(Command::SendKeys {
            bot: name(bot),
            keys: keys.iter().copied().map(Input::Key).collect(),
            epoch: None,
        })
        .await
    }

    async fn screen(&self, bot: &str) -> String {
        let command = Command::PeekBot {
            bot: name(bot),
            screen: ScreenRequest::text(100),
        };
        match self.run(command).await {
            Ok(CommandOutput::Screen { text, .. }) => text,
            other => panic!("peek: {other:?}"),
        }
    }

    async fn panes(&self, label: &BotLabel) -> Vec<Found> {
        self.engine.find(label).await.expect("find")
    }

    async fn stop_and_remove(&self, bot: &str, label: &BotLabel) {
        let stopped = self.run(Command::StopBot { bot: name(bot) }).await;
        let Ok(CommandOutput::Stopped { detail: None, .. }) = stopped else {
            panic!("stop: {stopped:?}");
        };
        assert_eq!(self.status(bot).await, StatusReason::Stopped);
        assert!(self.panes(label).await.is_empty());
        let remove = Command::RemoveBot {
            bot: name(bot),
            force: false,
        };
        self.run(remove).await.expect("remove");
        assert!(self.path("homes").join(bot).is_dir(), "the home stays");
    }
}

fn name(bot: &str) -> BotName {
    BotName::new(bot).expect("name")
}

fn refused(result: Result<CommandOutput, CoreError>) -> ErrorCode {
    result.expect_err("an error").code
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_default()
}

fn has(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(700)).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_nothing_is_typed_into_a_shell() {
    let s = Sandbox::new().await;
    assert!(s.engine.check().await.is_err(), "no server yet");
    let label = s.create("a", "cat").await;
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (StatusReason::Unknown, 1)
    );

    // A second server for the session leaves the first one running.
    let second = s.herdr.run(&["server"]);
    assert!(!second.status.success());
    assert!(has(&second.stderr, "already running"));
    s.engine.check().await.expect("still running");

    assert_eq!(refused(s.send("a", "never").await), ErrorCode::BotNotReady);
    assert!(!s.screen("a").await.contains("never"));
    s.keys("a", &[Key::Char('q'), Key::Enter])
        .await
        .expect("keys");
    settle().await;
    // Once echoed by the terminal and once written by cat.
    let screen = s.screen("a").await;
    assert_eq!(screen.lines().filter(|l| *l == "q").count(), 2, "{screen}");

    let pane = s.panes(&label).await[0].session.clone();
    s.keys("a", &[Key::Ctrl('d')]).await.expect("end cat");
    s.wait_for("a", StatusReason::NotRunning).await;
    let target = s.path("pwned");
    let mut keys: Vec<Key> = format!("touch {}", target.display())
        .chars()
        .map(Key::Char)
        .collect();
    keys.push(Key::Enter);
    assert_eq!(refused(s.keys("a", &keys).await), ErrorCode::BotNotRunning);
    let text = format!("touch {}", target.display());
    assert_eq!(refused(s.send("a", &text).await), ErrorCode::BotNotRunning);
    settle().await;
    assert!(!target.exists());

    // The same pane takes the next start.
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (StatusReason::Unknown, 2)
    );
    assert_eq!(s.panes(&label).await[0].session, pane);

    // A server that went away: the panes come back as plain shells.
    assert!(s.herdr.run(&["server", "stop"]).status.success());
    assert_eq!(s.status("a").await, StatusReason::Missing);
    s.engine.ensure_running().await.expect("restart");
    s.wait_for("a", StatusReason::NotRunning).await;
    assert!(!s.screen("a").await.contains("never"));
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (StatusReason::Unknown, 3)
    );

    // And a start alone brings the server back.
    assert!(s.herdr.run(&["server", "stop"]).status.success());
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (StatusReason::Unknown, 4)
    );
    assert_eq!(s.panes(&label).await.len(), 1);

    s.stop_and_remove("a", &label).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_a_recognised_agent_goes_from_start_to_resume() {
    let s = Sandbox::new().await;
    let label = s.create("b", "stand-in").await;
    assert_eq!(
        s.start("b", StartMode::Fresh).await,
        (StatusReason::Ready, 1)
    );

    s.send("b", "line one\nบรรทัด two\x1b[201~")
        .await
        .expect("send");
    s.keys("b", &[Key::Down, Key::Ctrl('c'), Key::Char(' ')])
        .await
        .expect("keys");
    settle().await;
    let input = read(&s.path("input"));
    assert!(has(&input, "line one\nบรรทัด two[201~\r"), "{input:?}");
    assert!(has(&input, "\x1b[B\x03 "), "{input:?}");

    // The exact bytes of every wider key, in order, between texts.
    let mut keys: Vec<Input> = [
        "Delete",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "Insert",
        "Backspace",
        "F1",
        "F5",
        "F12",
        "C-a",
        "C-y",
        "M-b",
        "M-B",
        "M-ก",
        "M-Enter",
        "M-Backspace",
        "M-Left",
    ]
    .iter()
    .map(|k| Input::Key(k.parse().expect("key")))
    .collect();
    keys.insert(0, Input::Text("<สวัสดี 👍🏽 Enter".to_owned()));
    keys.push(Input::Text(">".to_owned()));
    let command = Command::SendKeys {
        bot: name("b"),
        keys,
        epoch: None,
    };
    s.run(command).await.expect("wider keys");
    settle().await;
    let input = read(&s.path("input"));
    let exact = "<สวัสดี 👍🏽 Enter\x1b[3~\x1b[H\x1b[F\x1b[5~\x1b[6~\x1b[2~\x7f\x1bOP\x1b[15~\x1b[24~\
                 \x01\x19\x1bb\x1bB\x1bก\x1b\r\x1b\x7f\x1b[1;3D>";
    assert!(has(&input, exact), "{input:?}");

    // The pane takes a new size, the program in it sees it, and the screen
    // says it. This guards the one Herdr command zuis runs.
    let size = PaneSize { cols: 93, rows: 27 };
    s.run(Command::ResizeBot {
        bot: name("b"),
        size,
    })
    .await
    .expect("resize");
    settle().await;
    assert_eq!(read(&s.path("size")), b"93x27\n");
    let request = ScreenRequest {
        size: true,
        ..ScreenRequest::text(10)
    };
    let screen = s
        .run(Command::PeekBot {
            bot: name("b"),
            screen: request,
        })
        .await;
    let Ok(CommandOutput::Screen { size: said, .. }) = screen else {
        panic!("screen: {screen:?}");
    };
    assert_eq!(said, Some(size));

    let stopped = s.run(Command::StopBot { bot: name("b") }).await;
    assert!(matches!(
        stopped,
        Ok(CommandOutput::Stopped { detail: None, .. })
    ));
    assert!(has(&read(&s.path("input")), "/exit\r"), "asked to leave");
    assert!(s.panes(&label).await.is_empty());

    assert_eq!(
        s.start("b", StartMode::Continue).await,
        (StatusReason::Ready, 2)
    );
    let argv = String::from_utf8(read(&s.path("argv"))).expect("utf8");
    let runs: Vec<Vec<&str>> = argv.lines().map(|l| l.split(' ').collect()).collect();
    assert_eq!(runs.len(), 2);
    assert_eq!(
        runs[0][..3],
        ["--permission-mode", "manual", "--session-id"]
    );
    assert_eq!(runs[1][..3], ["--permission-mode", "manual", "--resume"]);
    assert_eq!(runs[0][3], runs[1][3]);

    s.stop_and_remove("b", &label).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_a_grok_goes_from_trust_to_continue() {
    let s = Sandbox::new().await;
    let label = s.create("g", "stand-in-grok").await;
    // Herdr calls the question idle; the screen says what it is.
    assert_eq!(
        s.start("g", StartMode::Fresh).await,
        (StatusReason::Blocked, 1)
    );
    assert_eq!(refused(s.send("g", "never").await), ErrorCode::BotBlocked);
    assert!(!has(&read(&s.path("grok-input")), "never"));
    s.keys("g", &[Key::Enter]).await.expect("a person answers");
    s.wait_for("g", StatusReason::Ready).await;

    s.send("g", "hello").await.expect("send");
    s.wait_for("g", StatusReason::Working).await;
    assert_eq!(
        refused(s.send("g", "too soon").await),
        ErrorCode::BotWorking
    );
    s.wait_for("g", StatusReason::Ready).await;
    let transcript = s
        .run(Command::GetTranscript {
            bot: name("g"),
            window: Window::default(),
        })
        .await;
    let Ok(CommandOutput::Transcript(transcript)) = transcript else {
        panic!("transcript: {transcript:?}");
    };
    let said: Vec<_> = transcript
        .turns
        .iter()
        .filter_map(|t| t.text.as_deref())
        .collect();
    assert_eq!(said, ["hello", "heard: hello"]);
    let first = transcript.session_id.expect("session");

    // Another conversation, asked for through zuis, is followed.
    s.send("g", "/new").await.expect("new");
    s.wait_for("g", StatusReason::Ready).await;
    let second = session(&s, "g").await;
    assert_ne!(second, first);
    s.send("g", "again").await.expect("send");
    s.wait_for("g", StatusReason::Ready).await;

    let stopped = s.run(Command::StopBot { bot: name("g") }).await;
    assert!(matches!(
        stopped,
        Ok(CommandOutput::Stopped { detail: None, .. })
    ));
    let input = read(&s.path("grok-input"));
    assert!(has(&input, "/session-info\r"), "asked which conversation");
    assert!(has(&input, "/quit\r"), "asked to leave");
    assert_eq!(
        s.start("g", StartMode::Continue).await,
        (StatusReason::Ready, 2)
    );
    let argv = String::from_utf8(read(&s.path("grok-argv"))).expect("utf8");
    let runs: Vec<&str> = argv.lines().collect();
    assert_eq!(runs, [format!("-s {first}"), format!("-r {second}")]);
    // Each start was given the start text with the name of the bot (@ref CLI-4).
    let rules = String::from_utf8(read(&s.path("grok-rules"))).expect("utf8");
    assert_eq!(rules.lines().count(), 2);
    assert!(rules.lines().all(|l| l.starts_with("You are the bot g, ")));

    s.stop_and_remove("g", &label).await;
}

async fn session(s: &Sandbox, bot: &str) -> String {
    let Ok(CommandOutput::Bot(view)) = s.run(Command::GetBot { bot: name(bot) }).await else {
        panic!("no bot");
    };
    let AgentBinding::Terminal(terminal) = view.binding.agent else {
        panic!("not a terminal bot");
    };
    terminal.agent_session.expect("session")
}
