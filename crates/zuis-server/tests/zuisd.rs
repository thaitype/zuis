//! The `zuisd` program itself. Herdr is pointed at a socket nobody serves, so
//! no server is started or touched.

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use zuis_api::{Client, CreateBot};
use zuis_server::daemon::{Dirs, Options, StartError, prepare};

/// A `zuisd` that is killed when the test ends, also by failing.
struct Zuisd(Child);

impl Drop for Zuisd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn zuisd(dir: &tempfile::TempDir, args: &[&str]) -> Zuisd {
    let child = Command::new(env!("CARGO_BIN_EXE_zuisd"))
        .args(["--herdr-socket", "/nonexistent/herdr.sock"])
        .args(args)
        .env_clear()
        .env("HOME", dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("zuisd");
    Zuisd(child)
}

/// The URL it serves, or what it said before giving up.
fn started(child: &mut Zuisd) -> Result<String, String> {
    let child = &mut child.0;
    let stdout = child.stdout.take().expect("stdout");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = sender.send(line);
    });
    let line = receiver.recv_timeout(Duration::from_secs(10));
    if let Some(url) = line.ok().and_then(|l| {
        l.trim()
            .strip_prefix("zuisd listening on ")
            .map(str::to_owned)
    }) {
        return Ok(url);
    }
    let _ = child.kill();
    let status = child.wait().expect("wait");
    assert!(!status.success(), "exited well without listening");
    let mut error = String::new();
    let stderr = child.stderr.as_mut().expect("stderr");
    stderr.read_to_string(&mut error).expect("read");
    Err(error)
}

fn stop(mut zuisd: Zuisd) {
    let child = &mut zuisd.0;
    let pid = child.id().to_string();
    let kill = Command::new("kill").args(["-TERM", &pid]).status();
    assert!(kill.expect("kill").success());
    assert!(child.wait().expect("wait").success(), "clean exit");
}

fn refused(dir: &tempfile::TempDir, args: &[&str]) -> String {
    let mut child = zuisd(dir, args);
    match started(&mut child) {
        Err(error) => error,
        Ok(url) => {
            panic!("started at {url} with {args:?}");
        }
    }
}

#[tokio::test]
async fn t10_leaving_loopback_needs_the_flag() {
    let dir = tempfile::tempdir().expect("dir");
    let error = refused(&dir, &["--listen", "0.0.0.0:0"]);
    assert!(error.contains("--allow-remote-without-auth"), "{error}");

    let mut child = zuisd(
        &dir,
        &["--listen", "0.0.0.0:0", "--allow-remote-without-auth"],
    );
    let url = started(&mut child).expect("with the flag");
    stop(child);
    assert!(url.starts_with("http://0.0.0.0:"));
}

#[tokio::test]
async fn t12_it_serves_keeps_state_and_leaves_cleanly() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut child).expect("start");
    let client = Client::new(&url).expect("client");
    let health = client.health().await.expect("health");
    assert!(!health.engines[0].available);
    let bot = CreateBot {
        name: "a".into(),
        profile: "claude".into(),
        home: None,
    };
    let created = client.create(&bot).await.expect("create");
    let home = dir.path().join(".local/share/zuis/bots/a");
    assert_eq!(PathBuf::from(&created.home), home);
    assert!(home.join("CLAUDE.md").is_file());

    // One zuisd per state directory.
    let error = refused(&dir, &["--listen", "127.0.0.1:0"]);
    assert!(error.contains("zuisd.lock"), "{error}");
    stop(child);

    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut again).expect("start again");
    let client = Client::new(&url).expect("client");
    assert_eq!(client.bot("a").await.expect("kept").name, "a");
    stop(again);
}

#[test]
fn t21_a_bad_config_stops_the_start() {
    let dir = tempfile::tempdir().expect("dir");
    let config = dir.path().join(".config/zuis");
    fs::create_dir_all(&config).expect("dir");
    fs::write(
        config.join("config.toml"),
        "[profiles.mine]\nkind = \"nope\"\ncommand = \"x\"\n",
    )
    .expect("write");
    let error = refused(&dir, &["--listen", "127.0.0.1:0"]);
    assert!(
        error.contains("config.toml") && error.contains("mine"),
        "{error}"
    );
    assert!(!dir.path().join(".local/state/zuis/zuis.db").exists());
}

#[test]
fn t21_the_directories_follow_xdg() {
    let env = |pairs: &[(&str, &str)]| {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        Dirs::from_env(move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        })
    };
    let plain = env(&[("HOME", "/srv/u"), ("XDG_STATE_HOME", "relative")]).expect("dirs");
    assert_eq!(plain.config_home, PathBuf::from("/srv/u/.config"));
    assert_eq!(plain.state, PathBuf::from("/srv/u/.local/state/zuis"));
    assert_eq!(plain.bots, PathBuf::from("/srv/u/.local/share/zuis/bots"));
    let set = env(&[
        ("HOME", "/srv/u"),
        ("XDG_CONFIG_HOME", "/c"),
        ("XDG_STATE_HOME", "/s"),
        ("XDG_DATA_HOME", "/d"),
    ])
    .expect("dirs");
    assert_eq!(set.config_home, PathBuf::from("/c"));
    assert_eq!(set.state, PathBuf::from("/s/zuis"));
    assert_eq!(set.bots, PathBuf::from("/d/zuis/bots"));
    assert!(env(&[]).is_err());
}

#[tokio::test]
async fn t12_an_unfinished_request_does_not_hold_it_open() {
    let dir = tempfile::tempdir().expect("dir");
    let dirs = Dirs::from_env(|name| (name == "HOME").then(|| dir.path().into())).expect("dirs");
    let options = Options {
        listen: "127.0.0.1:0".parse().expect("address"),
        herdr_socket: Some("/nonexistent/herdr.sock".into()),
        ..Options::default()
    };
    let mut daemon = prepare(&options, &dirs).await.expect("prepare");
    daemon.drain = Duration::from_millis(200);
    let address = daemon.address;
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(daemon.serve(async {
        let _ = stopped.await;
    }));

    let mut half = tokio::net::TcpStream::connect(address)
        .await
        .expect("connect");
    let head = format!(
        "POST /v1/bots HTTP/1.1\r\nhost: {address}\r\n\
         content-type: application/json\r\ncontent-length: 100\r\n\r\n{{"
    );
    half.write_all(head.as_bytes()).await.expect("half");
    tokio::time::sleep(Duration::from_millis(200)).await;
    stop.send(()).expect("stop");
    let served = tokio::time::timeout(Duration::from_secs(5), serving).await;
    served.expect("still open").expect("task").expect("serve");
}

#[tokio::test]
async fn t21_a_web_dir_without_a_page_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let dirs = Dirs::from_env(|name| (name == "HOME").then(|| dir.path().into())).expect("dirs");
    let options = Options {
        listen: "127.0.0.1:0".parse().expect("address"),
        web_dir: Some(dir.path().join("none")),
        ..Options::default()
    };
    let refused = prepare(&options, &dirs).await;
    assert!(matches!(refused, Err(StartError::WebDir(_))));
}
