//! The core against a real Herdr, in a session of its own with its own home and
//! XDG directories, so no server of the user is touched. Ignored by default:
//! it needs `herdr` (on PATH, or in HERDR_BIN) and `python3`. Run it with
//! `cargo test -p zuis-server --test e2e_herdr -- --ignored`.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use zuis_core::terminal::{
    BotLabel, Found, KindSpec, KindTable, TerminalAgent, TerminalEngine, builtin_profiles,
    resolve_profile,
};
use zuis_core::{
    AgentBinding, BotName, BotStatus, Caller, Command, CommandOutput, Context, Core, CoreError,
    ErrorCode, Key, ProfileName, ProfileSpec, StartMode,
};
use zuis_herdr::{ENGINE, HerdrConfig, HerdrEngine};
use zuis_server::home::HomeDirs;
use zuis_server::state::StateStore;

/// Runs `cat`, which no engine takes for an agent.
const CAT: KindSpec = KindSpec {
    kind: "cat",
    expect_process: "cat",
    instruction_file: "AGENTS.md",
    engine_agent: None,
    session: None,
    model_flag: None,
    permission_flag: None,
    default_permission_mode: None,
    exit_text: None,
};

/// A program that calls itself `claude`, notes what it is given and leaves on
/// `/exit`.
const STAND_IN: &str = r#"#!/usr/bin/env python3
import ctypes, os, sys, tty
ctypes.CDLL(None).prctl(15, b"claude", 0, 0, 0)
here = os.path.dirname(os.path.abspath(__file__))
with open(here + "/argv", "a") as f:
    f.write(" ".join(sys.argv[1:]) + "\n")
tty.setraw(0)
os.write(1, b"stand-in ready\r\n> ")
seen = b""
with open(here + "/input", "ab", buffering=0) as log:
    while b"/exit\r" not in seen:
        data = os.read(0, 65536)
        if not data:
            break
        log.write(data)
        seen = (seen + data)[-64:]
        os.write(1, data.replace(b"\r", b"\r\n> "))
"#;

struct Sandbox {
    dir: tempfile::TempDir,
    herdr: PathBuf,
    session: String,
    env: Vec<(OsString, OsString)>,
    engine: Arc<HerdrEngine>,
    core: Core,
}

fn find_herdr() -> PathBuf {
    if let Some(path) = std::env::var_os("HERDR_BIN") {
        let path = PathBuf::from(path);
        assert!(path.is_file(), "HERDR_BIN is not a file");
        return path;
    }
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("herdr"))
        .find(|p| p.is_file())
        .expect("herdr is needed for this test: put it on PATH or set HERDR_BIN")
}

impl Sandbox {
    fn new() -> Self {
        let herdr = find_herdr();
        // Under /tmp: a socket path may only be about 100 bytes long.
        let dir = tempfile::Builder::new()
            .prefix("zt.")
            .tempdir_in("/tmp")
            .expect("dir");
        let base = dir.path().to_owned();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .subsec_nanos();
        let session = format!("zuis-try-{nanos:08x}");

        let mut env: Vec<(OsString, OsString)> = [
            ("PATH", "/usr/local/bin:/usr/bin:/bin"),
            ("TERM", "xterm-256color"),
            ("LANG", "C.UTF-8"),
            ("SHELL", "/bin/bash"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .to_vec();
        for (key, name) in [
            ("HOME", "h"),
            ("XDG_CONFIG_HOME", "c"),
            ("XDG_RUNTIME_DIR", "r"),
            ("XDG_STATE_HOME", "s"),
            ("XDG_DATA_HOME", "d"),
        ] {
            let path = base.join(name);
            fs::create_dir(&path).expect("dir");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("mode");
            env.push((key.into(), path.into()));
        }
        fs::create_dir(base.join("c/herdr")).expect("dir");
        fs::write(
            base.join("c/herdr/config.toml"),
            "[update]\nversion_check = false\nmanifest_check = false\n\
             [terminal]\ndefault_shell = \"/bin/bash\"\n",
        )
        .expect("config");
        let stand_in = base.join("claude");
        fs::write(&stand_in, STAND_IN).expect("stand-in");
        fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).expect("mode");

        let config = HerdrConfig::session(&session, &base.join("c"), base.join("herdr.log"))
            .with_program(herdr.clone())
            .with_env(env.clone());
        let engine = Arc::new(HerdrEngine::new(config));

        let kinds = KindTable::default().with(CAT);
        let mut profiles = builtin_profiles(&kinds).expect("builtins");
        for (name, kind, command) in [
            ("cat", "cat", "cat".to_owned()),
            (
                "stand-in",
                "claude-code",
                stand_in.to_str().expect("utf8").to_owned(),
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
        let core = Core::new(
            Arc::new(StateStore::open(&base.join("state"), &[ENGINE]).expect("state")),
            Arc::new(HomeDirs {
                base: base.join("homes"),
            }),
            profiles,
            vec![Arc::new(TerminalAgent::new(vec![engine.clone()], kinds))],
        );
        Self {
            dir,
            herdr,
            session,
            env,
            engine,
            core,
        }
    }

    /// A `herdr` command against this sandbox's session.
    fn command(&self, args: &[&str]) -> Process {
        let mut command = Process::new(&self.herdr);
        command
            .args(["--session", &self.session])
            .args(args)
            .env_clear()
            .envs(self.env.clone());
        command
    }

    fn herdr(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("herdr")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    async fn run(&self, command: Command) -> Result<CommandOutput, CoreError> {
        let context = Context {
            caller: Caller::Local,
        };
        self.core.execute(&context, command).await
    }

    async fn status(&self, bot: &str) -> BotStatus {
        match self.run(Command::GetBot { bot: name(bot) }).await {
            Ok(CommandOutput::Bot(view)) => view.status,
            other => panic!("{other:?}"),
        }
    }

    async fn wait_for(&self, bot: &str, status: BotStatus) {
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

    async fn start(&self, bot: &str, mode: StartMode) -> (BotStatus, u32) {
        let command = Command::StartBot {
            bot: name(bot),
            mode,
        };
        match self.run(command).await {
            Ok(CommandOutput::Bot(view)) => (view.status, view.binding.epoch),
            other => panic!("start: {other:?}"),
        }
    }

    async fn send(&self, bot: &str, text: &str) -> Result<CommandOutput, CoreError> {
        self.run(Command::SendMessage {
            bot: name(bot),
            text: text.into(),
        })
        .await
    }

    async fn keys(&self, bot: &str, keys: &[Key]) -> Result<CommandOutput, CoreError> {
        self.run(Command::SendKeys {
            bot: name(bot),
            keys: keys.to_vec(),
            epoch: None,
        })
        .await
    }

    async fn screen(&self, bot: &str) -> String {
        let command = Command::PeekBot {
            bot: name(bot),
            lines: 100,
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
        assert_eq!(self.status(bot).await, BotStatus::Stopped);
        assert!(self.panes(label).await.is_empty());
        let remove = Command::RemoveBot {
            bot: name(bot),
            force: false,
        };
        self.run(remove).await.expect("remove");
        assert!(self.path("homes").join(bot).is_dir(), "the home stays");
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // Ends the server this test started, and with it its panes.
        // No panic here: a test that already failed would abort.
        let _ = self.command(&["server", "stop"]).output();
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
    let s = Sandbox::new();
    assert!(s.engine.check().await.is_err(), "no server yet");
    let label = s.create("a", "cat").await;
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (BotStatus::Unknown, 1)
    );

    // A second server for the session leaves the first one running.
    let second = s.herdr(&["server"]);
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
    s.keys("a", &[Key::CtrlD]).await.expect("end cat");
    s.wait_for("a", BotStatus::NotRunning).await;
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
        (BotStatus::Unknown, 2)
    );
    assert_eq!(s.panes(&label).await[0].session, pane);

    // A server that went away: the panes come back as plain shells.
    assert!(s.herdr(&["server", "stop"]).status.success());
    assert_eq!(s.status("a").await, BotStatus::Unavailable);
    s.engine.ensure_running().await.expect("restart");
    s.wait_for("a", BotStatus::NotRunning).await;
    assert!(!s.screen("a").await.contains("never"));
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (BotStatus::Unknown, 3)
    );

    // And a start alone brings the server back.
    assert!(s.herdr(&["server", "stop"]).status.success());
    assert_eq!(
        s.start("a", StartMode::Fresh).await,
        (BotStatus::Unknown, 4)
    );
    assert_eq!(s.panes(&label).await.len(), 1);

    s.stop_and_remove("a", &label).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_a_recognised_agent_goes_from_start_to_resume() {
    let s = Sandbox::new();
    let label = s.create("b", "stand-in").await;
    assert_eq!(s.start("b", StartMode::Fresh).await, (BotStatus::Ready, 1));

    s.send("b", "line one\nบรรทัด two\x1b[201~")
        .await
        .expect("send");
    s.keys("b", &[Key::Down, Key::CtrlC, Key::Char(' ')])
        .await
        .expect("keys");
    settle().await;
    let input = read(&s.path("input"));
    assert!(has(&input, "line one\nบรรทัด two[201~\r"), "{input:?}");
    assert!(has(&input, "\x1b[B\x03 "), "{input:?}");

    let stopped = s.run(Command::StopBot { bot: name("b") }).await;
    assert!(matches!(
        stopped,
        Ok(CommandOutput::Stopped { detail: None, .. })
    ));
    assert!(has(&read(&s.path("input")), "/exit\r"), "asked to leave");
    assert!(s.panes(&label).await.is_empty());

    assert_eq!(
        s.start("b", StartMode::Continue).await,
        (BotStatus::Ready, 2)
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
