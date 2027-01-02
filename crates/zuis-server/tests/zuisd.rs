//! The `zuisd` program itself. Herdr is pointed at a socket nobody serves, so
//! no server is started or touched.

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use zuis_api::{Client, CreateBot};
use zuis_server::daemon::{Dirs, Options, StartError, prepare};
use zuis_store::Db;

/// A `zuisd` that is killed when the test ends, also by failing.
struct Zuisd(Child);

impl Drop for Zuisd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn zuisd(dir: &tempfile::TempDir, args: &[&str]) -> Zuisd {
    zuisd_with(dir, args, &[])
}

fn zuisd_with(dir: &tempfile::TempDir, args: &[&str], env: &[(&str, &str)]) -> Zuisd {
    let child = Command::new(env!("CARGO_BIN_EXE_zuisd"))
        .args(["--herdr-socket", "/nonexistent/herdr.sock"])
        .args(args)
        .env_clear()
        .envs(env.iter().copied())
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

fn stop(zuisd: Zuisd) {
    stopped(zuisd);
}

/// Stops it and returns what it said on standard error.
fn stopped(mut zuisd: Zuisd) -> String {
    let child = &mut zuisd.0;
    let pid = child.id().to_string();
    let kill = Command::new("kill").args(["-TERM", &pid]).status();
    assert!(kill.expect("kill").success());
    assert!(child.wait().expect("wait").success(), "clean exit");
    let mut said = String::new();
    if let Some(stderr) = child.stderr.as_mut() {
        stderr.read_to_string(&mut said).expect("stderr");
    }
    said
}

/// A token of the client `local`, from the client file zuisd wrote.
async fn bearer(url: &str, dir: &tempfile::TempDir) -> String {
    let file = fs::read_to_string(dir.path().join(".zuis/node/state/client")).expect("client file");
    let value = |key: &str| {
        let prefix = format!("{key}=");
        file.lines()
            .find_map(|l| l.strip_prefix(&prefix))
            .expect(key)
            .to_owned()
    };
    let form = format!(
        "grant_type=client_credentials&client_id={}&client_secret={}",
        value("client_id"),
        value("client_secret")
    );
    let answer = zuis_api::tls::client()
        .post(format!("{url}/v1/auth/token"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .expect("token");
    assert_eq!(answer.status(), 200);
    let body: serde_json::Value = answer.json().await.expect("json");
    body["access_token"].as_str().expect("token").to_owned()
}

fn refused(dir: &tempfile::TempDir, args: &[&str]) -> String {
    refused_with(dir, args, &[])
}

fn refused_with(dir: &tempfile::TempDir, args: &[&str], env: &[(&str, &str)]) -> String {
    let mut child = zuisd_with(dir, args, env);
    match started(&mut child) {
        Err(error) => error,
        Ok(url) => {
            panic!("started at {url} with {args:?}");
        }
    }
}

/// Read from `--help`, so that no port is bound.
// @proves container-host.loopback-default
#[test]
fn zuisd_listens_on_loopback_by_default() {
    let out = Command::new(env!("CARGO_BIN_EXE_zuisd"))
        .arg("--help")
        .env_clear()
        .output()
        .expect("zuisd");
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).expect("utf8");
    let (_, listen) = help.split_once("--listen ").expect("--listen");
    // Up to the next option, so that another option's default is not taken.
    let listen = listen.split("\n      --").next().expect("text");
    let (_, default) = listen.split_once("[default: ").expect("a default");
    let (default, _) = default.split_once(']').expect("]");
    let address: std::net::SocketAddr = default.parse().expect("an address");
    assert!(address.ip().is_loopback(), "{address}");
}

#[test]
fn t10_there_is_no_flag_to_listen_without_auth() {
    let dir = tempfile::tempdir().expect("dir");
    let error = refused(
        &dir,
        &["--listen", "127.0.0.1:0", "--allow-remote-without-auth"],
    );
    assert!(error.contains("--allow-remote-without-auth"), "{error}");
}

// @proves api.auth-off-loopback
#[test]
fn t10_auth_off_is_for_a_loopback_address_and_is_warned_of_at_every_start() {
    let dir = tempfile::tempdir().expect("dir");
    let off = [("ZUIS_AUTH", "false")];
    let error = refused_with(&dir, &["--listen", "0.0.0.0:0"], &off);
    assert!(
        error.contains("ZUIS_AUTH") && error.contains("loopback"),
        "{error}"
    );
    for _ in 0..2 {
        let env = [("ZUIS_AUTH", "false"), ("ZUIS_AUTH_LOCAL", "false")];
        let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &env);
        started(&mut child).expect("auth off on loopback");
        let said = stopped(child);
        assert!(said.contains("auth is off"), "{said}");
        assert!(said.contains("ignoring ZUIS_AUTH_LOCAL"), "{said}");
    }
}

#[test]
fn t10_a_bad_auth_variable_stops_the_start_before_anything_is_made() {
    let dir = tempfile::tempdir().expect("dir");
    for (name, value) in [
        ("ZUIS_AUTH", "no"),
        ("ZUIS_AUTH_NOPE", "1"),
        ("ZUIS_PUBLIC_URL", "http://z.example.com"),
    ] {
        let error = refused_with(&dir, &["--listen", "127.0.0.1:0"], &[(name, value)]);
        assert!(error.contains(name), "{error}");
    }
    assert!(!dir.path().join(".zuis/node/state").exists());
    assert!(!dir.path().join(".zuis/node/state/client").exists());
}

#[tokio::test]
async fn t10_leaving_loopback_is_allowed_with_auth_and_a_warning() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd(&dir, &["--listen", "0.0.0.0:0"]);
    let url = started(&mut child).expect("started");
    assert!(url.starts_with("http://0.0.0.0:"));
    let said = stopped(child);
    assert!(said.contains("ZUIS_PUBLIC_URL"), "{said}");
}

#[tokio::test]
async fn t12_it_serves_keeps_state_and_leaves_cleanly() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut child).expect("start");
    let anonymous = Client::new(&url).expect("client");
    let anon = anonymous.bots(None, None, None).await;
    assert!(anon.is_err(), "no token, no bots");
    let client = anonymous.with_bearer(bearer(&url, &dir).await);
    let health = client.health().await.expect("health");
    assert!(!health.engines[0].available);
    let bot = CreateBot {
        name: "a".into(),
        profile: "claude".into(),
        home: None,
        runtime: None,
    };
    let created = client.create(&bot).await.expect("create");
    let home = dir.path().join(".zuis/node/bots/a");
    assert_eq!(PathBuf::from(&created.home), home);
    assert!(home.join("CLAUDE.md").is_file());

    // One zuisd per state directory.
    let error = refused(&dir, &["--listen", "127.0.0.1:0"]);
    assert!(error.contains("zuisd.lock"), "{error}");
    stop(child);

    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut again).expect("start again");
    let client = Client::new(&url).expect("client");
    let client = client.with_bearer(bearer(&url, &dir).await);
    assert_eq!(client.bot("a").await.expect("kept").name, "a");
    stop(again);
}

#[test]
fn t21_a_bad_config_stops_the_start() {
    let dir = tempfile::tempdir().expect("dir");
    let config = dir.path().join(".zuis/node/config");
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
    assert!(!dir.path().join(".zuis/node/state/zuis.db").exists());
}

#[test]
fn t21_the_directories_are_under_zuis_home() {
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
    // XDG_STATE_HOME and XDG_DATA_HOME no longer place anything of 0.6.
    let plain = env(&[
        ("HOME", "/srv/u"),
        ("XDG_STATE_HOME", "/s"),
        ("XDG_DATA_HOME", "/d"),
    ])
    .expect("dirs");
    assert_eq!(plain.config, PathBuf::from("/srv/u/.zuis/node/config"));
    assert_eq!(plain.state, PathBuf::from("/srv/u/.zuis/node/state"));
    assert_eq!(plain.bots, PathBuf::from("/srv/u/.zuis/node/bots"));
    // The socket of Herdr stays under XDG_CONFIG_HOME (@ref HERDR-3).
    assert_eq!(plain.config_home, PathBuf::from("/srv/u/.config"));
    let set = env(&[
        ("HOME", "/srv/u"),
        ("ZUIS_HOME", "/z"),
        ("XDG_CONFIG_HOME", "/c"),
    ])
    .expect("dirs");
    assert_eq!(set.state, PathBuf::from("/z/node/state"));
    assert_eq!(set.bots, PathBuf::from("/z/node/bots"));
    assert_eq!(set.config_home, PathBuf::from("/c"));
    // Where 0.5 kept them, by its rules: a relative path is ignored.
    let old = env(&[("HOME", "/srv/u"), ("XDG_STATE_HOME", "relative")]).expect("dirs");
    assert_eq!(old.old.old_config, PathBuf::from("/srv/u/.config/zuis"));
    assert_eq!(old.old.old_state, PathBuf::from("/srv/u/.local/state/zuis"));
    let old = env(&[
        ("HOME", "/srv/u"),
        ("XDG_CONFIG_HOME", "/c"),
        ("XDG_STATE_HOME", "/s"),
    ])
    .expect("dirs");
    assert_eq!(old.old.old_config, PathBuf::from("/c/zuis"));
    assert_eq!(old.old.old_state, PathBuf::from("/s/zuis"));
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
    let token = bearer(&format!("http://{address}"), &dir).await;
    let head = format!(
        "POST /v1/bots HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {token}\r\n\
         content-type: application/json\r\ncontent-length: 100\r\n\r\n{{"
    );
    half.write_all(head.as_bytes()).await.expect("half");
    tokio::time::sleep(Duration::from_millis(200)).await;
    stop.send(()).expect("stop");
    let served = tokio::time::timeout(Duration::from_secs(5), serving).await;
    served.expect("still open").expect("task").expect("serve");
}

#[tokio::test]
async fn the_address_is_written_as_the_machine_reaches_it() {
    // A port of zuisd's choice, and the addresses that take any local one.
    for (listen, host) in [
        ("127.0.0.1:0", "127.0.0.1"),
        ("0.0.0.0:0", "127.0.0.1"),
        ("[::]:0", "[::1]"),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let dirs =
            Dirs::from_env(|name| (name == "HOME").then(|| dir.path().into())).expect("dirs");
        // What an earlier start left is written over.
        let file = dirs.state.join("url");
        fs::create_dir_all(&dirs.state).expect("dir");
        fs::set_permissions(&dirs.state, fs::Permissions::from_mode(0o700)).expect("mode");
        fs::write(&file, "http://127.0.0.1:1\n").expect("stale");
        let options = Options {
            listen: listen.parse().expect("address"),
            herdr_socket: Some("/nonexistent/herdr.sock".into()),
            ..Options::default()
        };
        let daemon = prepare(&options, &dirs).await.expect(listen);
        let port = daemon.address.port();
        let written = fs::read_to_string(&file).expect("url file");
        assert_eq!(written, format!("http://{host}:{port}\n"), "{listen}");
        let mode = fs::metadata(&file).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test]
async fn the_address_is_written_with_auth_off_too() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd_with(
        &dir,
        &["--listen", "127.0.0.1:0"],
        &[("ZUIS_AUTH", "false")],
    );
    let url = started(&mut child).expect("started");
    let state = dir.path().join(".zuis/node/state");
    assert_eq!(
        fs::read_to_string(state.join("url")).expect("url file"),
        format!("{url}\n")
    );
    stop(child);
}

/// The command of a profile can hold an account's path or a secret: nothing
/// zuisd answers, records or prints has it (@ref SERVER-11).
#[tokio::test]
async fn a_profile_command_never_leaves_zuisd() {
    const SECRET: &str = "zz-secret";
    let dir = tempfile::tempdir().expect("dir");
    let config = dir.path().join(".zuis/node/config");
    fs::create_dir_all(&config).expect("dir");
    fs::write(
        config.join("config.toml"),
        "[profiles.cfg]\nkind = \"claude-code\"\ncommand = \"TOKEN=zz-secret claude\"\n",
    )
    .expect("config");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut child).expect("started");
    let token = bearer(&url, &dir).await;
    let http = zuis_api::tls::builder().no_proxy().build().expect("http");
    let mut answers = String::new();
    // The one that is sent, the status wanted, and the body.
    for (method, path, wanted, body) in [
        ("GET", "/v1/profiles", 200, ""),
        ("GET", "/v1/settings", 200, ""),
        (
            "POST",
            "/v1/profiles",
            201,
            r#"{"name":"copy","kind":"claude-code","copy_command_from":"cfg"}"#,
        ),
        ("PUT", "/v1/profiles/copy", 200, "{}"),
        (
            "PUT",
            "/v1/profiles/copy",
            200,
            r#"{"command":"TOKEN=zz-secret claude"}"#,
        ),
        (
            "PUT",
            "/v1/profiles/copy",
            400,
            r#"{"kind":"grok","command":"TOKEN=zz-secret claude"}"#,
        ),
        (
            "PUT",
            "/v1/profiles/copy",
            400,
            r#"{"command":"TOKEN=zz-secret claude --settings x"}"#,
        ),
        (
            "PUT",
            "/v1/profiles/copy",
            400,
            r#"{"command":"TOKEN=zz-secret 'claude"}"#,
        ),
        (
            "PUT",
            "/v1/profiles/copy",
            400,
            r#""TOKEN=zz-secret claude""#,
        ),
        (
            "PUT",
            "/v1/profiles/cfg",
            409,
            r#"{"command":"TOKEN=zz-secret claude"}"#,
        ),
        (
            "POST",
            "/v1/profiles",
            409,
            r#"{"name":"copy","kind":"claude-code","command":"TOKEN=zz-secret claude"}"#,
        ),
        ("POST", "/v1/profiles", 400, r#""TOKEN=zz-secret claude""#),
        ("GET", "/v1/auth/log", 200, ""),
    ] {
        let method = method.parse::<reqwest::Method>().expect("method");
        let answer = http
            .request(method.clone(), format!("{url}{path}"))
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .expect("answer");
        let status = answer.status().as_u16();
        let text = answer.text().await.expect("body");
        assert_eq!(status, wanted, "{method} {path} {body}: {text}");
        answers.push_str(&text);
    }
    assert!(answers.contains("PUT /v1/profiles/{name}"), "the audit log");
    assert!(!answers.contains(SECRET), "{answers}");
    let said = stopped(child);
    assert!(!said.contains(SECRET), "{said}");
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

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

fn client_file(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join(".zuis/node/state/client")
}

#[tokio::test]
async fn t31_the_first_start_makes_the_key_and_the_client_file_and_later_starts_keep_them() {
    let dir = tempfile::tempdir().expect("dir");
    let key = dir.path().join(".zuis/node/state/token-key");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut child).expect("start");
    assert_eq!(fs::read(&key).expect("key").len(), 32);
    assert_eq!(mode(&key), 0o600);
    assert_eq!(mode(&client_file(&dir)), 0o600);
    assert_eq!(mode(client_file(&dir).parent().expect("dir")), 0o700);
    let file = fs::read_to_string(client_file(&dir)).expect("file");
    let lines: Vec<_> = file.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "client_id=local");
    assert!(
        lines[1].starts_with("client_secret=") && lines[1].len() > 30,
        "{file}"
    );
    let token = bearer(&url, &dir).await;
    let first_key = fs::read(&key).expect("key");
    stop(child);

    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut again).expect("start again");
    assert_eq!(fs::read(&key).expect("key"), first_key, "the key is kept");
    assert_eq!(
        fs::read_to_string(client_file(&dir)).expect("file"),
        file,
        "so is the file"
    );
    let client = Client::new(&url).expect("client").with_bearer(token);
    client.health().await.expect("the old token still holds");
    stop(again);
}

#[tokio::test]
async fn t31_a_lost_client_file_rotates_local_at_start() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut child).expect("start");
    let old_file = fs::read_to_string(client_file(&dir)).expect("file");
    let old_token = bearer(&url, &dir).await;
    stop(child);
    fs::remove_file(client_file(&dir)).expect("lose it");

    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut again).expect("start again");
    let new_file = fs::read_to_string(client_file(&dir)).expect("a new file");
    assert_ne!(new_file, old_file);
    assert_eq!(mode(&client_file(&dir)), 0o600);
    let old = Client::new(&url).expect("client").with_bearer(old_token);
    assert!(
        old.health().await.is_err(),
        "the old token ended with the old secret"
    );
    let fresh = Client::new(&url)
        .expect("client")
        .with_bearer(bearer(&url, &dir).await);
    fresh.health().await.expect("the new one works");
    // The old secret does not.
    let old_secret = old_file
        .lines()
        .nth(1)
        .and_then(|l| l.strip_prefix("client_secret="))
        .expect("old");
    let answer = zuis_api::tls::client()
        .post(format!("{url}/v1/auth/token"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=client_credentials&client_id=local&client_secret={old_secret}"
        ))
        .send()
        .await
        .expect("answer");
    assert_eq!(answer.status(), 401);
    let said = stopped(again);
    assert!(said.contains("client file was gone"), "{said}");
}

#[test]
fn t31_a_client_file_that_is_a_link_is_refused_and_not_written_through() {
    let dir = tempfile::tempdir().expect("dir");
    let config = dir.path().join(".zuis/node/state");
    fs::create_dir_all(&config).expect("dir");
    let target = dir.path().join("target");
    fs::write(&target, "keep").expect("target");
    std::os::unix::fs::symlink(&target, config.join("client")).expect("link");
    let error = refused(&dir, &["--listen", "127.0.0.1:0"]);
    assert!(
        error.contains("client") && error.contains("is a link"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&target).expect("target"), "keep");
}

#[test]
fn t31_an_open_state_directory_of_ours_is_tightened_and_said_once() {
    let dir = tempfile::tempdir().expect("dir");
    let config = dir.path().join(".zuis/node/state");
    fs::create_dir_all(&config).expect("dir");
    fs::set_permissions(&config, fs::Permissions::from_mode(0o755)).expect("chmod");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    started(&mut child).expect("start");
    let said = stopped(child);
    assert_eq!(said.matches("it is now 700").count(), 1, "{said}");
    assert_eq!(mode(&config), 0o700);
}

/// A request with this `Host` header and no other credential.
async fn status_for(url: &str, path: &str, host: &str) -> (u16, serde_json::Value) {
    let answer = zuis_api::tls::client()
        .get(format!("{url}{path}"))
        .header("host", host)
        .send()
        .await
        .expect("answer");
    let status = answer.status().as_u16();
    (status, answer.json().await.unwrap_or_default())
}

#[tokio::test]
async fn t31_with_auth_on_the_public_url_plays_no_part_in_the_host_and_names_the_token_url() {
    let dir = tempfile::tempdir().expect("dir");
    let env = [("ZUIS_PUBLIC_URL", "https://zuis.example.com")];
    let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &env);
    let url = started(&mut child).expect("start");
    let (status, body) = status_for(&url, "/v1/auth/status", "zuis.example.com").await;
    assert_eq!(status, 200);
    assert_eq!(body["token_url"], "https://zuis.example.com/v1/auth/token");
    // Every Host is served; the credential decides.
    for host in ["other.example.com", "zuis.example.com:7420", "127.0.0.1:1"] {
        assert_eq!(
            status_for(&url, "/v1/auth/status", host).await.0,
            200,
            "{host}"
        );
        assert_eq!(status_for(&url, "/v1/health", host).await.0, 200, "{host}");
        let (status, body) = status_for(&url, "/v1/bots", host).await;
        assert_eq!(status, 401, "{host}");
        assert_ne!(body["error"]["code"], "forbidden_host", "{host}");
    }
    stop(child);
}

#[tokio::test]
async fn t31_with_auth_off_only_loopback_names_on_the_served_port_are_served() {
    let dir = tempfile::tempdir().expect("dir");
    // The public URL does not open the Host rule either.
    let env = [
        ("ZUIS_AUTH", "false"),
        ("ZUIS_PUBLIC_URL", "https://zuis.example.com"),
    ];
    let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &env);
    let url = started(&mut child).expect("start");
    let port = url.rsplit(':').next().expect("port").to_owned();
    for path in ["/v1/health", "/v1/bots", "/v1/health/engines"] {
        for (host, served) in [
            (format!("127.0.0.1:{port}"), true),
            (format!("localhost:{port}"), true),
            (format!("[::1]:{port}"), true),
            ("zuis.example.com".to_owned(), false),
            (format!("zuis.example.com:{port}"), false),
            (format!("evil.example:{port}"), false),
            (format!("192.168.1.5:{port}"), false),
            (
                format!("localhost:{}", port.parse::<u16>().expect("port") ^ 1),
                false,
            ),
            ("127.0.0.1".to_owned(), false),
        ] {
            let (status, body) = status_for(&url, path, &host).await;
            assert_eq!(status == 200, served, "{path} {host}: {status}");
            if !served {
                assert_eq!(status, 403, "{path} {host}");
                assert_eq!(body["error"]["code"], "forbidden_host", "{path} {host}");
            }
        }
    }
    stop(child);
}

#[tokio::test]
async fn t31_with_auth_off_every_route_is_open_and_writes_are_audited_with_via_none() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd_with(
        &dir,
        &["--listen", "127.0.0.1:0"],
        &[("ZUIS_AUTH", "false")],
    );
    let url = started(&mut child).expect("start");
    let client = Client::new(&url).expect("client");
    let bot = CreateBot {
        name: "a".into(),
        profile: "claude".into(),
        home: None,
        runtime: None,
    };
    client.create(&bot).await.expect("no credential needed");
    let status: serde_json::Value = reqwest::get(format!("{url}/v1/auth/status"))
        .await
        .expect("status")
        .json()
        .await
        .expect("json");
    assert_eq!(status["auth"], false);
    assert_eq!(status["token_url"], serde_json::Value::Null);
    // A token is not needed and so is not given.
    let answer = zuis_api::tls::client()
        .post(format!("{url}/v1/auth/token"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("grant_type=client_credentials&client_id=local&client_secret=x")
        .send()
        .await
        .expect("answer");
    assert_eq!(answer.status(), 401);
    stop(child);
    let db = zuis_store::SqliteDb::open(&dir.path().join(".zuis/node/state/zuis.db")).expect("db");
    let rows = zuis_store::auth::audit_newest(&db, 10).await.expect("log");
    let line = |r: &zuis_store::auth::Audit| {
        format!(
            "{} {:?} {} {:?} {}",
            r.via, r.actor, r.action, r.target, r.outcome
        )
    };
    let got: Vec<_> = rows.iter().rev().map(line).collect();
    assert_eq!(
        got,
        [
            "none None POST /v1/bots None ok",
            "none None POST /v1/auth/token None failed:401",
        ]
    );
}

// @proves api.home-over-secrets
#[tokio::test]
async fn t31_a_home_over_the_secrets_is_refused_and_an_older_bot_with_one_is_warned_of() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut child).expect("start");
    let client = Client::new(&url)
        .expect("client")
        .with_bearer(bearer(&url, &dir).await);
    let home = |path: PathBuf| CreateBot {
        name: "x".into(),
        profile: "claude".into(),
        home: Some(path.to_string_lossy().into_owned()),
        runtime: None,
    };
    // The directories are made at the first start of a zuisd that had none.
    fs::create_dir_all(dir.path().join(".zuis/node/config")).expect("dir");
    let refused = [
        dir.path().to_owned(),
        dir.path().join(".zuis"),
        dir.path().join(".zuis/node"),
        dir.path().join(".zuis/node/config"),
        dir.path().join(".zuis/node/config/inside"),
        dir.path().join(".zuis/node/state"),
        dir.path().join(".zuis/node/state/sessions"),
        PathBuf::from("/"),
    ];
    for path in refused {
        let failed = client.create(&home(path.clone())).await;
        let (status, code) = match failed {
            Err(zuis_api::ClientError::Api { status, error, .. }) => (status, error.code),
            other => panic!("{path:?}: {other:?}"),
        };
        assert_eq!(
            (status, code.as_str()),
            (409, "home_not_allowed"),
            "{path:?}"
        );
    }
    assert!(
        !dir.path().join(".zuis/node/config/inside").exists(),
        "nothing was written"
    );
    // A link into the config directory is no way round it.
    std::os::unix::fs::symlink(
        dir.path().join(".zuis/node/config"),
        dir.path().join("sneaky"),
    )
    .expect("link");
    let failed = client.create(&home(dir.path().join("sneaky"))).await;
    assert!(
        matches!(failed, Err(zuis_api::ClientError::Api { status: 409, .. })),
        "{failed:?}"
    );
    let fine = home(dir.path().join("work/x"));
    client.create(&fine).await.expect("an ordinary home");
    stop(child);

    // A bot of an older zuis with such a home is kept, and said so at each start.
    let db = zuis_store::SqliteDb::open(&dir.path().join(".zuis/node/state/zuis.db")).expect("db");
    use zuis_store::Db;
    let move_home = zuis_store::Stmt::new("UPDATE bots SET home = ? WHERE name = 'x'").bind(
        dir.path()
            .join(".zuis/node/config")
            .to_string_lossy()
            .into_owned(),
    );
    db.batch(vec![move_home]).await.expect("update");
    drop(db);
    for _ in 0..2 {
        let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
        let url = started(&mut again).expect("it starts");
        let client = Client::new(&url)
            .expect("client")
            .with_bearer(bearer(&url, &dir).await);
        assert_eq!(client.bot("x").await.expect("kept").name, "x");
        let said = stopped(again);
        assert!(
            said.contains("bot x") && said.contains(".zuis/node/config"),
            "{said}"
        );
    }
}

/// The lines zuisd writes to standard error from now on.
fn stderr_lines(child: &mut Zuisd) -> mpsc::Receiver<String> {
    let stderr = child.0.stderr.take().expect("stderr");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    receiver
}

/// The setup code zuisd printed at start.
fn printed_code(lines: &mpsc::Receiver<String>) -> Option<String> {
    while let Ok(line) = lines.recv_timeout(Duration::from_secs(1)) {
        if let Some((_, rest)) = line.split_once("The setup code is ") {
            return rest.split(';').next().map(str::to_owned);
        }
    }
    None
}

#[tokio::test]
async fn t41_the_setup_code_is_printed_until_a_password_is_set() {
    let dir = tempfile::tempdir().expect("dir");
    let mut first = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut first).expect("start");
    let lines = stderr_lines(&mut first);
    let code = printed_code(&lines).expect("a setup code on standard error");
    assert_eq!(code.len(), 8, "{code}");
    let http = zuis_api::tls::client();
    // A browser is told to set up.
    let answer = http
        .get(format!("{url}/v1/bots"))
        .send()
        .await
        .expect("get");
    assert_eq!(answer.status(), 401);
    let body: serde_json::Value = answer.json().await.expect("json");
    assert_eq!(body["error"]["code"], "setup_needed");
    // The printed code sets the password and signs the browser in.
    let setup = http
        .post(format!("{url}/v1/auth/setup"))
        .header("content-type", "application/json")
        .body(format!(
            r#"{{"code":"{code}","password":"a long enough password"}}"#
        ))
        .send()
        .await
        .expect("setup");
    assert_eq!(setup.status(), 200);
    let cookie = setup.headers()["set-cookie"].to_str().expect("cookie");
    let pair = cookie.split(';').next().expect("pair").to_owned();
    assert!(pair.starts_with("__Host-zuis_session="), "{pair}");
    let bots = http
        .get(format!("{url}/v1/bots"))
        .header("cookie", pair)
        .send()
        .await
        .expect("bots");
    assert_eq!(bots.status(), 200);
    stop(first);

    // The password is kept, and so no code is printed again; and the session,
    // which is in the database, outlives the restart.
    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut again).expect("start again");
    let lines = stderr_lines(&mut again);
    assert_eq!(printed_code(&lines), None);
    let kept = http
        .get(format!("{url}/v1/bots"))
        .header("cookie", cookie.split(';').next().expect("pair"))
        .send()
        .await
        .expect("bots");
    assert_eq!(kept.status(), 200, "a session outlives a restart");
    stop(again);
}

#[tokio::test]
async fn t41_with_the_insecure_opt_in_the_cookie_is_plain() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd_with(
        &dir,
        &["--listen", "127.0.0.1:0"],
        &[("ZUIS_AUTH_ALLOW_INSECURE_HTTP", "true")],
    );
    let url = started(&mut child).expect("start");
    let lines = stderr_lines(&mut child);
    let code = printed_code(&lines).expect("code");
    let setup = zuis_api::tls::client()
        .post(format!("{url}/v1/auth/setup"))
        .header("content-type", "application/json")
        .body(format!(
            r#"{{"code":"{code}","password":"a long enough password"}}"#
        ))
        .send()
        .await
        .expect("setup");
    assert_eq!(setup.status(), 200);
    let cookie = setup.headers()["set-cookie"].to_str().expect("cookie");
    assert!(cookie.starts_with("zuis_session="), "{cookie}");
    assert!(!cookie.contains("Secure"), "{cookie}");
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"),
        "{cookie}"
    );
    stop(child);
}

#[tokio::test]
async fn t41_with_auth_off_there_is_no_session_to_make() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = zuisd_with(
        &dir,
        &["--listen", "127.0.0.1:0"],
        &[("ZUIS_AUTH", "false")],
    );
    let url = started(&mut child).expect("start");
    let lines = stderr_lines(&mut child);
    assert_eq!(printed_code(&lines), None, "no password is asked for");
    let http = zuis_api::tls::client();
    for path in ["login", "setup"] {
        let answer = http
            .post(format!("{url}/v1/auth/{path}"))
            .header("content-type", "application/json")
            .body(r#"{"password":"a long enough password","code":"ABCDEFGH"}"#)
            .send()
            .await
            .expect("answer");
        assert_eq!(answer.status(), 400, "{path}");
    }
    let session: serde_json::Value = http
        .get(format!("{url}/v1/auth/session"))
        .send()
        .await
        .expect("session")
        .json()
        .await
        .expect("json");
    assert_eq!(session["via"], "none");
    assert_eq!(session["csrf"], serde_json::Value::Null);
    stop(child);
}

fn oidc_env<'a>(issuer: &'a str, secret_file: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("ZUIS_AUTH_OIDC_ISSUER", issuer),
        ("ZUIS_AUTH_OIDC_CLIENT_ID", "zuis-web"),
        ("ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE", secret_file),
        ("ZUIS_AUTH_OIDC_AUDIENCE", "zuis"),
        ("ZUIS_PUBLIC_URL", "http://localhost:7420"),
        ("ZUIS_AUTH_ALLOW_INSECURE_HTTP", "true"),
    ]
}

#[tokio::test]
async fn t55_zuisd_starts_with_oidc_when_the_provider_does_not_answer() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("dir");
    let secret = dir.path().join("secret");
    std::fs::write(&secret, "web-secret\n").expect("secret");
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).expect("mode");
    // An address that nothing listens on.
    let gone = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        format!("http://{}", l.local_addr().expect("address"))
    };
    let secret = secret.to_str().expect("utf8");
    let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &oidc_env(&gone, secret));
    let url = started(&mut child).expect("it starts without the provider");
    let lines = stderr_lines(&mut child);
    let mut said = String::new();
    while let Ok(line) = lines.recv_timeout(Duration::from_secs(1)) {
        said.push_str(&line);
        said.push('\n');
    }
    assert!(
        said.contains("the identity provider does not answer"),
        "{said}"
    );
    assert!(!said.contains("web-secret"), "{said}");
    let http = zuis_api::tls::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client");
    let status: serde_json::Value = http
        .get(format!("{url}/v1/auth/status"))
        .send()
        .await
        .expect("status")
        .json()
        .await
        .expect("json");
    assert_eq!(
        status["ways"],
        serde_json::json!(["token", "password", "oidc"])
    );
    assert!(status["oidc"].is_null());
    let start = http
        .get(format!("{url}/v1/auth/oidc/start"))
        .send()
        .await
        .expect("start");
    assert_eq!(start.status(), 503);
    let body: serde_json::Value = start.json().await.expect("json");
    assert_eq!(body["error"]["code"], "idp_unavailable");
    // The password still works: a browser is told to set it up.
    assert_eq!(
        http.get(format!("{url}/v1/bots"))
            .send()
            .await
            .expect("get")
            .status(),
        401
    );
    stop(child);
}

#[test]
fn t55_oidc_refuses_a_bad_start_naming_the_variable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("dir");
    let secret = dir.path().join("secret");
    std::fs::write(&secret, "web-secret\n").expect("secret");
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644)).expect("mode");
    let secret = secret.to_str().expect("utf8");
    let issuer = "http://127.0.0.1:9";
    let args = ["--listen", "127.0.0.1:0"];
    // Others can read the secret file.
    let said = refused_with(&dir, &args, &oidc_env(issuer, secret));
    assert!(said.contains("ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE"), "{said}");
    assert!(said.contains("others can read"), "{said}");
    assert!(!said.contains("web-secret"), "{said}");
    // No public address to return to.
    let mut env = oidc_env(issuer, secret);
    env.retain(|(k, _)| *k != "ZUIS_PUBLIC_URL");
    assert!(refused_with(&dir, &args, &env).contains("ZUIS_PUBLIC_URL"));
    // The audience is the client.
    let mut env = oidc_env(issuer, secret);
    env.retain(|(k, _)| *k != "ZUIS_AUTH_OIDC_AUDIENCE");
    env.push(("ZUIS_AUTH_OIDC_AUDIENCE", "zuis-web"));
    assert!(refused_with(&dir, &args, &env).contains("ZUIS_AUTH_OIDC_AUDIENCE"));
    // The local ways off without OIDC.
    assert!(refused_with(&dir, &args, &[("ZUIS_AUTH_LOCAL", "false")]).contains("ZUIS_AUTH_LOCAL"));
}

// ---- ZUIS_HOME and the files of 0.5 (@ref SERVER-3, @ref SERVER-10) ----

/// Puts what a started zuisd of 0.6 keeps where 0.5 kept it, so that the next
/// start finds a 0.5 install.
fn as_0_5(dir: &tempfile::TempDir) {
    let root = dir.path();
    let (state, config) = (root.join(".local/state/zuis"), root.join(".config/zuis"));
    fs::create_dir_all(&state).expect("dir");
    fs::create_dir_all(&config).expect("dir");
    let new = root.join(".zuis/node/state");
    for entry in fs::read_dir(&new).expect("state") {
        let name = entry.expect("entry").file_name();
        let name = name.to_string_lossy().into_owned();
        match name.as_str() {
            "client" => fs::rename(new.join(&name), config.join(&name)).expect("move"),
            // Made by zuisd, not by 0.5: the sessions, the socket of runners and
            // its address.
            "sessions" | "runner" | "url" => {}
            _ => fs::rename(new.join(&name), state.join(&name)).expect("move"),
        }
    }
    fs::remove_dir_all(root.join(".zuis")).expect("remove");
}

#[tokio::test]
async fn t22_a_start_moves_the_files_of_0_5_and_keeps_the_bots_and_the_key() {
    let dir = tempfile::tempdir().expect("dir");
    let mut first = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut first).expect("start");
    let client = Client::new(&url)
        .expect("client")
        .with_bearer(bearer(&url, &dir).await);
    let bot = CreateBot {
        name: "a".into(),
        profile: "claude".into(),
        home: None,
        runtime: None,
    };
    client.create(&bot).await.expect("create");
    stop(first);
    let key = fs::read(dir.path().join(".zuis/node/state/token-key")).expect("key");
    let client_file = fs::read(dir.path().join(".zuis/node/state/client")).expect("client");
    as_0_5(&dir);
    // A bot home of 0.5, in the data directory, is not a thing to move.
    let kept = dir.path().join(".local/share/zuis/bots/old/CLAUDE.md");
    fs::create_dir_all(kept.parent().expect("dir")).expect("dir");
    fs::write(&kept, "old home").expect("home");
    fs::create_dir_all(dir.path().join(".config/zuis")).expect("dir");
    fs::write(dir.path().join(".config/zuis/config.toml"), "").expect("config");

    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    let url = started(&mut again).expect("start again");
    let client = Client::new(&url)
        .expect("client")
        .with_bearer(bearer(&url, &dir).await);
    assert_eq!(client.bot("a").await.expect("kept").name, "a");
    let said = stopped(again);
    let new = dir.path().join(".zuis/node");
    assert_eq!(fs::read(new.join("state/token-key")).expect("key"), key);
    assert_eq!(
        fs::read(new.join("state/client")).expect("client"),
        client_file
    );
    assert!(new.join("config/config.toml").is_file());
    assert!(
        !dir.path().join(".local/state/zuis").exists(),
        "old state folder removed"
    );
    assert!(
        !dir.path().join(".config/zuis").exists(),
        "old config folder removed"
    );
    assert_eq!(
        fs::read_to_string(&kept).expect("home"),
        "old home",
        "bot homes stay"
    );
    assert!(
        said.contains("moved") && said.contains("token-key"),
        "{said}"
    );
}

#[test]
fn t22_a_running_0_5_zuisd_stops_the_start_and_nothing_is_moved() {
    let dir = tempfile::tempdir().expect("dir");
    let state = dir.path().join(".local/state/zuis");
    fs::create_dir_all(&state).expect("dir");
    fs::write(state.join("token-key"), [7u8; 32]).expect("key");
    let lock = fs::File::create(state.join("zuisd.lock")).expect("lock");
    lock.try_lock().expect("held, as a zuisd of 0.5 holds it");
    let error = refused(&dir, &["--listen", "127.0.0.1:0"]);
    assert!(
        error.contains("0.5") && error.contains("zuisd.lock"),
        "{error}"
    );
    assert!(state.join("token-key").exists());
    assert!(!dir.path().join(".zuis").exists(), "nothing was made");
}

#[test]
fn t22_both_places_stop_the_start_naming_both_paths() {
    let dir = tempfile::tempdir().expect("dir");
    let old = dir.path().join(".config/zuis/config.toml");
    let new = dir.path().join(".zuis/node/config/config.toml");
    for path in [&old, &new] {
        fs::create_dir_all(path.parent().expect("dir")).expect("dir");
        fs::write(path, "").expect("file");
    }
    let error = refused(&dir, &["--listen", "127.0.0.1:0"]);
    assert!(
        error.contains(&old.display().to_string()) && error.contains(&new.display().to_string()),
        "{error}"
    );
}

#[test]
fn t21_a_relative_zuis_home_stops_the_start_naming_the_variable() {
    let dir = tempfile::tempdir().expect("dir");
    let error = refused_with(
        &dir,
        &["--listen", "127.0.0.1:0"],
        &[("ZUIS_HOME", "relative/dir")],
    );
    assert!(
        error.contains("ZUIS_HOME") && error.contains("absolute"),
        "{error}"
    );
    assert!(!dir.path().join("relative").exists() && !dir.path().join(".zuis").exists());
}

#[tokio::test]
async fn t21_zuis_home_places_everything_and_moves_nothing_of_the_default() {
    let dir = tempfile::tempdir().expect("dir");
    let elsewhere = dir.path().join("elsewhere");
    let env = [("ZUIS_HOME", elsewhere.to_str().expect("utf8"))];
    let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &env);
    started(&mut child).expect("start");
    stop(child);
    for file in [
        "node/state/zuis.db",
        "node/state/token-key",
        "node/state/client",
        "node/state/zuisd.lock",
    ] {
        assert!(elsewhere.join(file).exists(), "{file}");
    }
    assert!(!dir.path().join(".zuis").exists());
}

#[test]
fn t21_a_bad_logs_warn_size_stops_the_start_naming_the_variable() {
    let dir = tempfile::tempdir().expect("dir");
    for bad in ["lots", "-1", "1.5G", "10T", ""] {
        let error = refused_with(
            &dir,
            &["--listen", "127.0.0.1:0"],
            &[("ZUIS_LOGS_WARN_SIZE", bad)],
        );
        assert!(error.contains("ZUIS_LOGS_WARN_SIZE"), "{bad:?}: {error}");
    }
}

/// What zuisd may read of a bot is the bot's home and its agent's config
/// directory, and nothing else, in the daemon as it is wired (@ref CORE-13). A
/// transcript that is a link to a file elsewhere is not read.
// @proves local.file-roots
#[tokio::test]
async fn a_path_outside_the_roots_of_a_bot_is_denied_in_zuisd_itself() {
    let dir = tempfile::tempdir().expect("dir");
    let auth_off = [("ZUIS_AUTH", "false")];
    let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &auth_off);
    let url = started(&mut child).expect("start");
    let client = Client::new(&url).expect("client");
    for name in ["inside", "outside"] {
        let bot = CreateBot {
            name: name.into(),
            profile: "claude".into(),
            home: None,
            runtime: None,
        };
        client.create(&bot).await.expect("create");
    }
    stop(child);

    // Both bots were stopped once, with a conversation each in one config
    // directory. One conversation is a file there; the other is a link to a
    // file of a folder that is neither home nor config.
    let db = zuis_store::SqliteDb::open(&dir.path().join(".zuis/node/state/zuis.db")).expect("db");
    let config = dir.path().join("agent-config");
    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("dir");
    let line = |text: &str| {
        let record = serde_json::json!({ "type": "user", "message": { "content": text } });
        format!("{record}\n")
    };
    let ids = [
        ("inside", "11111111-1111-4111-8111-111111111111"),
        ("outside", "22222222-2222-4222-8222-222222222222"),
    ];
    for (name, id) in ids {
        let row = zuis_store::Stmt::new("SELECT home FROM bots WHERE name = ?").bind(name);
        let home = db.query(row).await.expect("home");
        let home = PathBuf::from(home[0].text("home").expect("home"));
        // Claude Code names the folder after the real home, as zuisd looks for
        // it; the stored home is as it was given, which may be a link.
        let home = home.canonicalize().expect("real home");
        let slug = zuis_claude::slug(home.to_str().expect("utf8")).expect("slug");
        let projects = config.join("projects").join(slug);
        fs::create_dir_all(&projects).expect("projects");
        let file = projects.join(format!("{id}.jsonl"));
        if name == "inside" {
            fs::write(&file, line("a visible question")).expect("write");
        } else {
            let secret = elsewhere.join("secret.jsonl");
            fs::write(&secret, line("a secret question")).expect("write");
            std::os::unix::fs::symlink(&secret, &file).expect("link");
        }
        let set = zuis_store::Stmt::new(
            "UPDATE bots SET lifecycle = 'stopped', agent_session = ?, config_dir = ?, \
             config_dir_explicit = 1 WHERE name = ?",
        )
        .bind(id)
        .bind(config.to_str().expect("utf8"))
        .bind(name);
        db.batch(vec![set]).await.expect("update");
    }
    drop(db);

    let mut child = zuisd_with(&dir, &["--listen", "127.0.0.1:0"], &auth_off);
    let url = started(&mut child).expect("restart");
    let get = async |name: &str| {
        let answer = zuis_api::tls::client()
            .get(format!("{url}/v1/bots/{name}/transcript"))
            .send()
            .await
            .expect("answer");
        let status = answer.status().as_u16();
        (status, answer.text().await.expect("text"))
    };
    let (status, body) = get("inside").await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("a visible question"), "{body}");
    let (status, body) = get("outside").await;
    assert_ne!(status, 200, "{body}");
    assert!(!body.contains("a secret question"), "{body}");
    stop(child);
}

/// A state folder that an earlier run left open to others (a service manager
/// made it so): zuisd makes it private, says so once, and starts.
#[test]
fn a_state_folder_open_to_others_is_made_private_and_zuisd_starts() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("dir");
    let mut first = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    started(&mut first).expect("start");
    stop(first);
    let state = dir.path().join(".zuis/node/state");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o755)).expect("open");
    let mut again = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
    started(&mut again).expect("starts with the folder open");
    let said = stopped(again);
    let mode = fs::metadata(&state).expect("state").permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    assert_eq!(said.matches("made it 0700").count(), 1, "{said}");
    assert!(!said.contains("with a runner are unavailable"), "{said}");
}

/// Every start says what each runtime is: whether it can be used, whether it
/// is sandboxed, and who the agents run as (@ref CORE-12).
#[test]
fn every_start_says_what_each_runtime_is() {
    let dir = tempfile::tempdir().expect("dir");
    for _ in 0..2 {
        let mut child = zuisd(&dir, &["--listen", "127.0.0.1:0"]);
        started(&mut child).expect("start");
        let said = stopped(child);
        let lines: Vec<&str> = said
            .lines()
            .filter(|l| l.starts_with("zuisd: runtime local:"))
            .collect();
        assert_eq!(lines.len(), 1, "{said}");
        let uid = rustix::process::geteuid().as_raw();
        assert_eq!(
            lines[0],
            format!(
                "zuisd: runtime local: available, not sandboxed, bots run as uid {uid}, user namespace none, same user as zuisd: yes"
            ),
            "{said}"
        );
    }
}
