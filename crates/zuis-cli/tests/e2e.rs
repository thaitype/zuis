//! `zuis` against the real `zuisd` and a real Herdr of the test's own.
//! Ignored by default. Run it with `cargo test -p zuis-cli --test e2e -- --ignored`.

#[path = "../../zuis-server/tests/common/mod.rs"]
mod herdr;

mod common;

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::{Ran, zuis_env};
use herdr::Herdr;

/// Stops `zuisd` when the test ends, also by failing.
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Built here, so that the test never runs an older one.
fn build_zuisd() -> PathBuf {
    let built = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "-p", "zuis-server", "--bin", "zuisd"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .expect("cargo");
    assert!(built.success(), "zuisd did not build");
    let beside = Path::new(env!("CARGO_BIN_EXE_zuis")).with_file_name("zuisd");
    assert!(beside.is_file(), "no zuisd beside zuis");
    beside
}

/// Where the client file of the `zuisd` at each address is.
static CONFIGS: std::sync::Mutex<Vec<(String, PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// The address `zuisd` says it listens on. It is remembered with the config home
/// of its Herdr, so that `zuis` finds the client file zuisd wrote.
fn listening<'a>(herdr: &Herdr, line: &'a str) -> &'a str {
    let url = line
        .trim()
        .strip_prefix("zuisd listening on ")
        .expect("url");
    let config = herdr.base().join("h/.zuis");
    CONFIGS.lock().expect("lock").push((url.to_owned(), config));
    url
}

fn config_of(url: &str) -> PathBuf {
    let configs = CONFIGS.lock().expect("lock");
    let (_, config) = configs.iter().rev().find(|(u, _)| u == url).expect("url");
    config.clone()
}

/// `zuis` with the config home of the `zuisd` it talks to, so that it finds the
/// client file and gets a token (@ref CLI-3).
async fn zuis(url: &str, args: &[&str], input: &str) -> Ran {
    let config = config_of(url);
    let env = [("ZUIS_HOME", config.to_str().expect("utf8"))];
    zuis_env(url, args, input, &env).await
}

/// An API client that has a token, as `zuis` gets it.
async fn api(url: &str) -> zuis_api::Client {
    let text = fs::read_to_string(config_of(url).join("node/state/client")).expect("client file");
    let value = |key: &str| {
        let prefix = format!("{key}=");
        let found = text.lines().find_map(|l| l.strip_prefix(&prefix));
        found.expect("line").to_owned()
    };
    let client = zuis_api::Client::new(url).expect("client");
    let status = client.auth_status().await.expect("status");
    let token_url = status.token_url.expect("token url");
    let token =
        zuis_api::Client::fetch_token(&token_url, &value("client_id"), &value("client_secret"))
            .await
            .expect("token");
    client.with_bearer(token)
}

async fn ok(url: &str, args: &[&str]) -> String {
    let ran = zuis(url, args, "").await;
    assert_eq!(ran.code, 0, "{args:?}: {}", ran.err);
    ran.out
}

async fn peek_for(url: &str, text: &str) {
    let mut screen = String::new();
    for _ in 0..50 {
        screen = ok(url, &["peek", "a"]).await;
        if screen.contains(text) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{text:?} never showed:\n{screen}");
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_a_bot_through_the_cli() {
    let zuisd = build_zuisd();
    let herdr = Herdr::new();
    let stand_in = herdr.stand_in();
    let config = herdr.base().join("h/.zuis/node/config");
    fs::create_dir_all(&config).expect("dir");
    fs::write(
        config.join("config.toml"),
        format!(
            "[profiles.stand-in]\nkind = \"claude-code\"\ncommand = \"{}\"\n",
            stand_in.display()
        ),
    )
    .expect("config");
    // zuisd finds herdr on PATH and starts the server with its own environment.
    let path = format!(
        "{}:/usr/local/bin:/usr/bin:/bin",
        herdr.program.parent().expect("dir").display()
    );
    let mut daemon = Daemon(
        Command::new(zuisd)
            .args(["--listen", "127.0.0.1:0", "--herdr-session", &herdr.session])
            .env_clear()
            .envs(herdr.env.clone())
            .env("PATH", path)
            .stdout(Stdio::piped())
            .spawn()
            .expect("zuisd"),
    );
    herdr.owns(&daemon.0);
    let mut line = String::new();
    BufReader::new(daemon.0.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("line");
    let url = listening(&herdr, &line);

    ok(url, &["create", "a", "--profile", "stand-in"]).await;
    assert_eq!(ok(url, &["start", "a"]).await, "a: idle (ready, epoch 1)\n");
    peek_for(url, "stand-in ready").await;
    ok(url, &["keys", "a", "o", "k", "Enter"]).await;
    ok(url, &["keys", "a", "BackTab"]).await;
    let sent = ok(url, &["send", "a", "first message"]).await;
    assert!(sent.starts_with("delivered "), "{sent}");
    peek_for(url, "first message").await;

    assert_eq!(ok(url, &["stop", "a"]).await, "a: stopped (epoch 1)\n");
    let again = ok(url, &["start", "a", "--continue"]).await;
    assert_eq!(again, "a: idle (ready, epoch 2)\n");
    ok(url, &["send", "a", "second message"]).await;
    peek_for(url, "second message").await;
    ok(url, &["rm", "a", "--force"]).await;
    assert_eq!(ok(url, &["ls"]).await.lines().count(), 1);

    let input = fs::read_to_string(herdr.base().join("input")).expect("input");
    // Shift+Tab arrives as the terminal sequence for it.
    assert!(input.starts_with("ok\r\u{1b}[Z"), "{input:?}");
    let argv = fs::read_to_string(herdr.base().join("argv")).expect("argv");
    let runs: Vec<&str> = argv.lines().collect();
    assert!(runs[0].contains("--session-id"), "{argv}");
    assert!(runs[1].contains("--resume"), "{argv}");
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_a_first_message_and_a_chosen_session() {
    let zuisd = build_zuisd();
    let herdr = Herdr::new();
    let stand_in = herdr.stand_in();
    let config = herdr.base().join("h/.zuis/node/config");
    fs::create_dir_all(&config).expect("dir");
    fs::write(
        config.join("config.toml"),
        format!(
            "[profiles.stand-in]\nkind = \"claude-code\"\ncommand = \"{}\"\n",
            stand_in.display()
        ),
    )
    .expect("config");
    // A Herdr the user started, whose panes would send Claude elsewhere.
    let wrong = herdr.base().join("wrong");
    let _server = Daemon(herdr.serve_with(&[("CLAUDE_CONFIG_DIR", wrong.to_str().expect("utf8"))]));
    let mut daemon = Daemon(
        Command::new(zuisd)
            .args(["--listen", "127.0.0.1:0", "--herdr-session", &herdr.session])
            .args(["--no-start-herdr"])
            .env_clear()
            .envs(herdr.env.clone())
            .stdout(Stdio::piped())
            .spawn()
            .expect("zuisd"),
    );
    herdr.owns(&daemon.0);
    let mut line = String::new();
    BufReader::new(daemon.0.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("line");
    let url = listening(&herdr, &line);
    for _ in 0..50 {
        if herdr.run(&["workspace", "list"]).status.success() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    ok(url, &["create", "a", "--profile", "stand-in"]).await;
    let started = ok(url, &["start", "a", "the first task"]).await;
    assert!(started.contains("delivered (14 bytes)"), "{started}");
    peek_for(url, "the first task").await;
    let argv = fs::read_to_string(herdr.base().join("argv")).expect("argv");
    let mut words = argv.split_whitespace().skip_while(|w| *w != "--session-id");
    let id = words.nth(1).expect("id").to_owned();
    let listed = ok(url, &["--json", "ls"]).await;
    assert!(
        listed.contains(&format!("\"agent_session\":\"{id}\"")),
        "{listed}"
    );
    assert!(!wrong.exists(), "the pane's variable reached the agent");
    assert!(herdr.base().join("h/.claude/projects").is_dir());

    // A newer conversation, then back to the first one by its id.
    ok(url, &["stop", "a"]).await;
    ok(url, &["start", "a"]).await;
    ok(url, &["stop", "a"]).await;
    let back = ok(url, &["start", "a", "--session", &id, "and again"]).await;
    assert!(back.contains("delivered"), "{back}");
    let argv = fs::read_to_string(herdr.base().join("argv")).expect("argv");
    let last = argv.lines().last().expect("a run");
    assert!(last.contains(&format!("--resume {id}")), "{last}");

    ok(url, &["stop", "a"]).await;
    let unknown = "9dc77da0-289e-421d-b311-fc099deca07c";
    let refused = zuis(url, &["start", "a", "--session", unknown], "").await;
    assert_eq!(refused.code, 1);
    assert!(refused.err.contains("session_not_found"), "{}", refused.err);
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn a_stored_profile_starts_its_command() {
    let zuisd = build_zuisd();
    let herdr = Herdr::new();
    let stand_in = herdr.stand_in();
    let _server = Daemon(herdr.serve_with(&[]));
    for _ in 0..50 {
        if herdr.run(&["workspace", "list"]).status.success() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let daemon = |()| {
        let mut daemon = Daemon(
            Command::new(&zuisd)
                .args(["--listen", "127.0.0.1:0", "--herdr-session", &herdr.session])
                .args(["--no-start-herdr"])
                .env_clear()
                .envs(herdr.env.clone())
                .stdout(Stdio::piped())
                .spawn()
                .expect("zuisd"),
        );
        herdr.owns(&daemon.0);
        let mut line = String::new();
        BufReader::new(daemon.0.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("line");
        let url = listening(&herdr, &line);
        (daemon, url.to_owned())
    };

    let (first, url) = daemon(());
    let profile = zuis_api::CreateProfile {
        name: "mine".into(),
        kind: "claude-code".into(),
        command: Some(format!("MARK=1 {}", stand_in.display())),
        ..zuis_api::CreateProfile::default()
    };
    let client = api(&url).await;
    client.create_profile(&profile).await.expect("create");
    drop(first);

    // Kept across a restart, and started by name.
    let (_second, url) = daemon(());
    let listed = ok(&url, &["profiles"]).await;
    assert!(
        listed
            .lines()
            .any(|l| l.starts_with("mine") && l.contains("stored")),
        "{listed}"
    );
    ok(&url, &["create", "a", "--profile", "mine"]).await;
    let started = ok(&url, &["start", "a", "hello there"]).await;
    assert!(started.contains("delivered"), "{started}");
    peek_for(&url, "hello there").await;
    ok(&url, &["stop", "a"]).await;
}

/// Polls the transcript until `text` is its last turn.
async fn last_turn(api: &zuis_api::Client, text: &str) -> zuis_api::Transcript {
    let mut found = None;
    for _ in 0..50 {
        let read = api
            .transcript("a", None, 0, None)
            .await
            .expect("transcript");
        let last = read.turns.last().and_then(|t| t.text.as_deref());
        if last == Some(text) {
            return read;
        }
        found = Some(read);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{text:?} never was the last turn: {found:?}");
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t20_the_transcript_follows_clear() {
    let zuisd = build_zuisd();
    let herdr = Herdr::new();
    let stand_in = herdr.stand_in();
    let config = herdr.base().join("h/.zuis/node/config");
    fs::create_dir_all(&config).expect("dir");
    fs::write(
        config.join("config.toml"),
        format!(
            "[profiles.stand-in]\nkind = \"claude-code\"\ncommand = \"{}\"\n",
            stand_in.display()
        ),
    )
    .expect("config");
    let path = format!(
        "{}:/usr/local/bin:/usr/bin:/bin",
        herdr.program.parent().expect("dir").display()
    );
    let mut daemon = Daemon(
        Command::new(zuisd)
            .args(["--listen", "127.0.0.1:0", "--herdr-session", &herdr.session])
            .env_clear()
            .envs(herdr.env.clone())
            .env("PATH", path)
            .stdout(Stdio::piped())
            .spawn()
            .expect("zuisd"),
    );
    herdr.owns(&daemon.0);
    let mut line = String::new();
    BufReader::new(daemon.0.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("line");
    let url = listening(&herdr, &line);
    let api = api(url).await;
    let session = async || {
        let bot = api.bot("a").await.expect("bot");
        bot.agent_session.expect("a session")
    };

    ok(url, &["create", "a", "--profile", "stand-in"]).await;
    ok(url, &["start", "a"]).await;
    peek_for(url, "stand-in ready").await;
    let first = session().await;
    ok(url, &["send", "a", "one"]).await;
    last_turn(&api, "heard: one").await;

    ok(url, &["send", "a", "/clear"]).await;
    let cleared = last_turn(&api, "/clear").await;
    let second = session().await;
    assert_ne!(second, first);
    assert_eq!(cleared.session_id.as_deref(), Some(second.as_str()));
    assert_eq!(cleared.total, 1);

    ok(url, &["send", "a", "two"]).await;
    let whole = last_turn(&api, "heard: two").await;
    assert_eq!(whole.total, 3);
    let tail = api.transcript("a", Some(1), 1, None).await.expect("window");
    assert_eq!(tail.turns[0].text.as_deref(), Some("two"));
    assert_eq!((tail.turns.len(), tail.total), (1, 3));
    let since = api.transcript("a", None, 0, Some(2)).await.expect("since");
    assert_eq!(since.turns[0].text.as_deref(), Some("heard: two"));

    let list = api.sessions("a").await.expect("sessions").items;
    let seen: Vec<_> = list
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str(), s.is_active))
        .collect();
    assert_eq!(
        seen,
        [
            (second.as_str(), "two", true),
            (first.as_str(), "one", false)
        ]
    );

    // The hook log is the user's alone.
    let logs = herdr.base().join("h/.zuis/node/state/sessions");
    let log = fs::read_dir(&logs)
        .expect("logs")
        .flatten()
        .next()
        .expect("a log");
    let mode = |path: &Path| {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    };
    assert_eq!((mode(&logs), mode(&log.path())), (0o700, 0o600));
    // The hook told both, so `/clear` was not followed through the files alone.
    let told = fs::read_to_string(log.path()).expect("log");
    let told: Vec<_> = told.lines().collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].contains(&first) && told[1].contains(&second),
        "{told:?}"
    );
}

/// `zuisd` with the stand-in as the profile `stand-in`.
fn serve(herdr: &Herdr) -> (Daemon, String) {
    let stand_in = herdr.stand_in();
    let config = herdr.base().join("h/.zuis/node/config");
    fs::create_dir_all(&config).expect("dir");
    fs::write(
        config.join("config.toml"),
        format!(
            "[profiles.stand-in]\nkind = \"claude-code\"\ncommand = \"{}\"\n",
            stand_in.display()
        ),
    )
    .expect("config");
    let path = format!(
        "{}:/usr/local/bin:/usr/bin:/bin",
        herdr.program.parent().expect("dir").display()
    );
    let mut daemon = Daemon(
        Command::new(build_zuisd())
            .args(["--listen", "127.0.0.1:0", "--herdr-session", &herdr.session])
            .env_clear()
            .envs(herdr.env.clone())
            .env("PATH", path)
            .stdout(Stdio::piped())
            .spawn()
            .expect("zuisd"),
    );
    herdr.owns(&daemon.0);
    let mut line = String::new();
    BufReader::new(daemon.0.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("line");
    let url = listening(herdr, &line);
    (daemon, url.to_owned())
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t21_a_bot_comes_back_after_herdr_is_gone() {
    let herdr = Herdr::new();
    let (_daemon, url) = serve(&herdr);
    let url = url.as_str();
    let api = api(url).await;
    ok(url, &["create", "a", "--profile", "stand-in"]).await;
    ok(url, &["start", "a"]).await;
    ok(url, &["send", "a", "one"]).await;
    last_turn(&api, "heard: one").await;

    let stopped = Command::new(&herdr.program)
        .args(["--session", &herdr.session, "server", "stop"])
        .env_clear()
        .envs(herdr.env.clone())
        .status()
        .expect("herdr");
    assert!(stopped.success());
    let mut bot = api.bot("a").await.expect("bot");
    for _ in 0..50 {
        if bot.reason == zuis_api::StatusReason::Missing
            || bot.reason == zuis_api::StatusReason::NotRunning
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        bot = api.bot("a").await.expect("bot");
    }
    assert_eq!(bot.status, zuis_api::BotStatus::Stopped, "{:?}", bot.reason);
    assert_eq!(bot.reason, zuis_api::StatusReason::Missing);

    let again = ok(url, &["start", "a", "--continue"]).await;
    assert_eq!(again, "a: idle (ready, epoch 2)\n");
    ok(url, &["rm", "a", "--force"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t21_the_renderer_question_is_a_blocked_start() {
    let herdr = Herdr::new();
    let (_daemon, url) = serve(&herdr);
    let url = url.as_str();
    fs::write(herdr.base().join("dialog"), "").expect("dialog");
    ok(url, &["create", "a", "--profile", "stand-in"]).await;
    let started = zuis(url, &["start", "a", "a message"], "").await;
    assert!(
        started.out.contains("a: blocked (epoch 1)"),
        "{}",
        started.out
    );
    let kept = "the message was not sent: bot_blocked";
    assert!(started.err.contains(kept), "{}", started.err);
    let input = fs::read_to_string(herdr.base().join("input")).expect("input");
    assert_eq!(input, "", "nothing answered the question");
}
