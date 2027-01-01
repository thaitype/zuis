//! The real `zuisd` and its client against a real Herdr of the test's own.
//! Ignored by default: see `common`. Run it with
//! `cargo test -p zuis-server --test e2e_zuisd -- --ignored`.

use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use zuis_api::{Client, CreateBot, SendKeys, SendOutcome, StartBot, StatusReason};

mod common;

/// Stops `zuisd` when the test ends, also by failing.
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn t16_a_bot_over_http() {
    let herdr = common::Herdr::new();
    let stand_in = herdr.stand_in();
    // Another home than the default one, and a port that zuisd picks itself.
    let home = herdr.base().join("zuis-home");
    let config = home.join("node/config");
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
        Command::new(env!("CARGO_BIN_EXE_zuisd"))
            .args(["--listen", "127.0.0.1:0", "--herdr-session", &herdr.session])
            .env_clear()
            .envs(herdr.env.clone())
            .env("PATH", path)
            .env("ZUIS_HOME", &home)
            .stdout(Stdio::piped())
            .spawn()
            .expect("zuisd"),
    );
    herdr.owns(&daemon.0);
    let mut line = String::new();
    BufReader::new(daemon.0.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("line");
    let url = line
        .trim()
        .strip_prefix("zuisd listening on ")
        .expect("url");
    let token = {
        let file = fs::read_to_string(home.join("node/state/client")).expect("client");
        let part = |key: &str| {
            let prefix = format!("{key}=");
            file.lines()
                .find_map(|l| l.strip_prefix(&prefix))
                .expect(key)
                .to_owned()
        };
        let form = format!(
            "grant_type=client_credentials&client_id={}&client_secret={}",
            part("client_id"),
            part("client_secret")
        );
        let answer = zuis_api::tls::client()
            .post(format!("{url}/v1/auth/token"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .expect("token");
        let body: serde_json::Value = answer.json().await.expect("json");
        body["access_token"].as_str().expect("token").to_owned()
    };
    let client = Client::new(url).expect("client").with_bearer(token);
    assert!(!client.health().await.expect("health").engines[0].available);

    let bot = CreateBot {
        name: "a".into(),
        profile: "stand-in".into(),
        home: None,
        runtime: None,
    };
    client.create(&bot).await.expect("create");
    let started = client
        .start(
            "a",
            &StartBot {
                resume: false,
                ..Default::default()
            },
        )
        .await
        .expect("start");
    assert_eq!((started.reason, started.epoch), (StatusReason::Ready, 1));
    // The variable reached the program in the pane, over what Herdr's own has.
    let env = fs::read_to_string(herdr.base().join("env")).expect("env");
    // Herdr's own environment has neither ZUIS_URL nor ZUIS_HOME (@ref CORE-8): zuisd
    // says where it is and where its home is, and the address answers.
    assert_eq!(
        env.lines().collect::<Vec<_>>(),
        [
            "CLAUDE_CODE_DISABLE_AGENT_VIEW=1".to_owned(),
            format!("ZUIS_URL={url}"),
            format!("ZUIS_HOME={}", home.display()),
        ]
    );
    client
        .health()
        .await
        .expect("health at the address the bot got");
    assert!(client.health().await.expect("health").engines[0].available);

    let sent = client.send("a", "hello from http").await.expect("send");
    assert_eq!(sent.outcome, SendOutcome::Delivered);
    let keys = SendKeys {
        keys: vec!["Down".into()],
        epoch: Some(1),
    };
    client.keys("a", &keys).await.expect("keys");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let screen = client.screen("a", 50).await.expect("screen");
    assert!(screen.text.contains("hello from http"), "{}", screen.text);

    assert_eq!(
        client.stop("a").await.expect("stop").reason,
        StatusReason::Stopped
    );
    let again = client
        .start(
            "a",
            &StartBot {
                resume: true,
                ..Default::default()
            },
        )
        .await
        .expect("continue");
    assert_eq!((again.reason, again.epoch), (StatusReason::Ready, 2));
    client.remove("a", true).await.expect("remove");

    // zuisd leaves Herdr running when it goes.
    let pid = daemon.0.id().to_string();
    let kill = Command::new("kill").args(["-TERM", &pid]).status();
    assert!(kill.expect("kill").success());
    assert!(daemon.0.wait().expect("wait").success());
    assert!(herdr.run(&["workspace", "list"]).status.success());
}
