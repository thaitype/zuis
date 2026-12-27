mod common;

use std::process::{Command, Stdio};
use std::time::Duration;

use common::Node;
use zuis_runner_proto::Frame;
use zuis_runner_proto::calls::*;

fn runner(dir: &std::path::Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zuis-runner"));
    command
        .env_clear()
        .env("HOME", dir.join("user"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("ZUIS_BOT", "bot-a")
        .env("ZUIS_HOME", dir.join("zuis-home"))
        .env("ZUIS_RUNTIME_DIR", dir.join("run"))
        .env("ZUIS_TOKEN_FILE", dir.join("token"))
        .env(
            "ZUIS_NODE_URL",
            format!("unix:{}", dir.join("node.sock").display()),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

#[test]
fn a_missing_setting_stops_it_with_the_name_of_the_setting() {
    let dir = tempfile::tempdir().unwrap();
    for missing in ["ZUIS_BOT", "ZUIS_NODE_URL", "ZUIS_TOKEN_FILE", "ZUIS_HOME"] {
        let out = runner(dir.path()).env_remove(missing).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{missing}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(missing),
            "{missing}"
        );
    }
}

#[test]
fn a_wss_address_is_refused_clearly() {
    let dir = tempfile::tempdir().unwrap();
    let out = runner(dir.path())
        .env("ZUIS_NODE_URL", "wss://node.example")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("unsupported ZUIS_NODE_URL scheme wss: 0.7 serves only unix:<path>")
    );
    let out = runner(dir.path())
        .env("ZUIS_NODE_URL", "http://x")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// The program itself: it connects with the token of its file, says hello,
/// answers a status, and its token is in neither its command line nor its
/// environment.
#[tokio::test]
async fn the_program_connects_says_hello_and_keeps_its_token_out_of_sight() {
    let dir = tempfile::tempdir().unwrap();
    let node = Node::at(dir.path().join("node.sock"));
    std::fs::write(dir.path().join("token"), "tok-9f3a7c1e-unique\n").unwrap();
    let mut child = tokio::process::Command::from(runner(dir.path()))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut conn = node.accept().await;
    assert_eq!(conn.auth.as_deref(), Some("Bearer tok-9f3a7c1e-unique"));
    let hello = conn.welcome().await;
    assert_eq!(hello.request_body::<HelloReq>().unwrap().bot, "bot-a");
    conn.send(&Frame::request::<BotStatus>("bot-a", 1, &Empty {}))
        .await;
    let status = conn.next().await.answer::<BotStatus>().unwrap().unwrap();
    assert_eq!(status.runner_version, env!("CARGO_PKG_VERSION"));
    // No Herdr runs here.
    assert!(!status.engine_answers);
    // Only Linux has /proc to look in.
    #[cfg(target_os = "linux")]
    {
        let pid = child.id().unwrap();
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
        let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
        for (name, bytes) in [("cmdline", cmdline), ("environ", environ)] {
            assert!(
                !String::from_utf8_lossy(&bytes).contains("tok-9f3a7c1e"),
                "{name}"
            );
        }
    }
    // The send socket is up, and only its user may use it.
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(dir.path().join("run").join("runner.sock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    child.kill().await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}

/// What `docker stop` sends: the program closes its link to the node, removes
/// its socket, and exits 0 at once.
#[tokio::test]
async fn a_term_or_an_interrupt_closes_the_link_and_exits_zero() {
    for signal in [rustix::process::Signal::TERM, rustix::process::Signal::INT] {
        let dir = tempfile::tempdir().unwrap();
        let node = Node::at(dir.path().join("node.sock"));
        std::fs::write(dir.path().join("token"), "tok-1\n").unwrap();
        let mut child = tokio::process::Command::from(runner(dir.path()))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut conn = node.accept().await;
        conn.welcome().await;
        let socket = dir.path().join("run").join("runner.sock");
        assert!(socket.exists());
        let pid = rustix::process::Pid::from_raw(child.id().unwrap() as i32).unwrap();
        rustix::process::kill_process(pid, signal).unwrap();
        let status = tokio::time::timeout(Duration::from_secs(3), child.wait())
            .await
            .expect("the program did not stop")
            .unwrap();
        assert_eq!(status.code(), Some(0), "{signal:?}");
        assert!(!socket.exists(), "{signal:?}: the socket stays");
    }
}
