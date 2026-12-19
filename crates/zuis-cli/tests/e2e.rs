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

use common::zuis;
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
    let config = herdr.base().join("c/zuis");
    fs::create_dir(&config).expect("dir");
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
    let mut line = String::new();
    BufReader::new(daemon.0.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("line");
    let url = line
        .trim()
        .strip_prefix("zuisd listening on ")
        .expect("url");

    ok(url, &["create", "a", "--profile", "stand-in"]).await;
    assert_eq!(ok(url, &["start", "a"]).await, "a: idle (ready, epoch 1)\n");
    peek_for(url, "stand-in ready").await;
    ok(url, &["keys", "a", "o", "k", "Enter"]).await;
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
    assert!(input.starts_with("ok\r"), "{input:?}");
    let argv = fs::read_to_string(herdr.base().join("argv")).expect("argv");
    let runs: Vec<&str> = argv.lines().collect();
    assert!(runs[0].contains("--session-id"), "{argv}");
    assert!(runs[1].contains("--resume"), "{argv}");
}
