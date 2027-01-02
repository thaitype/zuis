//! The queue of a real zuisd over a Herdr of the test's own and a stand-in agent
//! (@ref CORE-14). The crash cases run the `crash` example until it kills itself
//! at one step of a delivery, then the real zuisd: a message was typed at most
//! once, and it has a row or still waits. Ignored by default: it needs `herdr`
//! and `python3`, and takes some twenty minutes. Run it with
//! `cargo test -p zuis-server --test queue_herdr -- --ignored --test-threads=1`.

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zuis_store::SqliteDb;

mod common;

const MARK: &str = "marker-7f3";

struct Case {
    herdr: common::Herdr,
    server: Child,
    stand_in: PathBuf,
    daemon: Option<Child>,
    url: String,
    http: reqwest::Client,
}

impl Drop for Case {
    fn drop(&mut self) {
        if let Some(daemon) = &mut self.daemon {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
        self.herdr.run(&["server", "stop"]);
        let _ = self.server.wait();
    }
}

/// `target/<profile>/examples/crash`, beside the folder of this test.
fn crash_binary() -> PathBuf {
    let mut path = std::env::current_exe().expect("this test");
    path.pop();
    path.pop();
    path.join("examples/crash")
}

impl Case {
    /// A zuisd that dies at `step`, with a created bot `a` of the stand-in.
    async fn new(step: &str) -> Self {
        let herdr = common::Herdr::new();
        let stand_in = herdr.stand_in();
        let server = herdr.serve_with(&[]);
        let mut case = Self {
            herdr,
            server,
            stand_in,
            daemon: None,
            url: String::new(),
            http: zuis_api::tls::client(),
        };
        let socket = case.socket();
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut command = Command::new(crash_binary());
        command.arg(socket).args([step, MARK]);
        case.serve(command);
        let command = case.stand_in.to_str().expect("utf8").to_owned();
        let profile = json!({ "name": "stand-in", "kind": "claude-code", "command": command });
        case.post("/v1/profiles", &profile).await.expect("profile");
        let bot = json!({ "name": "a", "profile": "stand-in" });
        case.post("/v1/bots", &bot).await.expect("bot");
        case
    }

    fn socket(&self) -> PathBuf {
        let session = &self.herdr.session;
        self.herdr
            .base()
            .join(format!("c/herdr/sessions/{session}/herdr.sock"))
    }

    fn serve(&mut self, mut command: Command) {
        let mut daemon = command
            .env_clear()
            .envs(self.herdr.env.clone())
            .env("ZUIS_AUTH", "false")
            .env("DOCKER_HOST", "unix:///nonexistent")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("zuisd");
        self.herdr.owns(&daemon);
        let mut line = String::new();
        let out = daemon.stdout.take().expect("stdout");
        BufReader::new(out).read_line(&mut line).expect("a line");
        self.url = line
            .trim()
            .strip_prefix("zuisd listening on ")
            .expect("the address")
            .to_owned();
        self.daemon = Some(daemon);
    }

    async fn post(&self, path: &str, body: &Value) -> Option<Value> {
        let url = format!("{}{path}", self.url);
        let answer = self.http.post(url).json(body).send().await.ok()?;
        let status = answer.status();
        let text = answer.text().await.ok()?;
        assert!(status.is_success(), "{path}: {status} {text}");
        Some(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Starts the bot and waits until its agent reads.
    async fn start(&self) {
        self.post("/v1/bots/a/start", &json!({}))
            .await
            .expect("start");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    async fn send(&self, text: &str) -> Option<Value> {
        self.post("/v1/bots/a/messages", &json!({ "text": text }))
            .await
    }

    /// A message that has to wait: it follows another too closely.
    async fn queue_the_mark(&self) -> Option<Value> {
        let first = self.send("first").await.expect("first");
        assert_eq!(first["outcome"], "delivered");
        self.send(MARK).await
    }

    /// Waits until zuisd has killed itself, and starts the real one.
    async fn restart(&mut self) {
        let mut daemon = self.daemon.take().expect("zuisd");
        let began = Instant::now();
        let status = loop {
            if let Some(status) = daemon.try_wait().expect("wait") {
                break status;
            }
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "the step was never reached"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert_eq!(status.signal(), Some(9), "{status:?}");
        self.serve(Command::new(env!("CARGO_BIN_EXE_zuisd")).tap_args(self.socket()));
        // Longer than two looks at a gone agent and than the gap.
        tokio::time::sleep(Duration::from_secs(8)).await;
    }

    /// Everything the stand-in agents were given.
    fn input(&self) -> String {
        let path = self.herdr.base().join("input");
        String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned()
    }

    /// The status and body, whatever the status is.
    async fn try_post(&self, path: &str, body: &Value) -> (u16, Value) {
        let url = format!("{}{path}", self.url);
        let answer = self.http.post(url).json(body).send().await.expect("answer");
        let status = answer.status().as_u16();
        let text = answer.text().await.expect("text");
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> Value {
        let url = format!("{}{path}", self.url);
        let answer = self.http.get(url).send().await.expect("answer");
        serde_json::from_str(&answer.text().await.expect("text")).expect("json")
    }

    async fn waiting(&self, bot: &str) -> usize {
        let file = self.herdr.base().join("h/.zuis/node/state/zuis.db");
        let db = SqliteDb::open(&file).expect("database");
        zuis_store::queue::list(&db, bot)
            .await
            .expect("queue")
            .len()
    }

    async fn until_empty(&self, bot: &str, within: Duration) {
        let began = Instant::now();
        while self.waiting(bot).await > 0 {
            assert!(
                began.elapsed() < within,
                "{} still wait",
                self.waiting(bot).await
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// How often the agent was given the mark.
    fn typed(&self) -> usize {
        let path = self.herdr.base().join("input");
        let input = fs::read(path).unwrap_or_default();
        String::from_utf8_lossy(&input).matches(MARK).count()
    }

    /// The state of the mark's rows in the send log, and what still waits.
    async fn told(&self) -> (Vec<String>, usize) {
        let url = format!("{}/v1/logs?bot=a", self.url);
        let page = self.http.get(url).send().await.expect("logs");
        let page: Value = serde_json::from_str(&page.text().await.expect("text")).expect("json");
        let rows = page["entries"]
            .as_array()
            .expect("rows")
            .iter()
            .filter(|row| row["text"] == MARK)
            .map(|row| {
                let error = row["error"]
                    .as_str()
                    .map_or_else(String::new, |e| format!(" {e}"));
                format!("{}{error}", row["state"].as_str().expect("state"))
            })
            .collect();
        let file = self.herdr.base().join("h/.zuis/node/state/zuis.db");
        let db = SqliteDb::open(&file).expect("database");
        let waiting = zuis_store::queue::list(&db, "a").await.expect("queue");
        (rows, waiting.len())
    }

    async fn check(&self, typed: usize, rows: &[&str]) {
        let (told, waiting) = self.told().await;
        assert_eq!(
            (self.typed(), waiting),
            (typed, 0),
            "typed, waiting; rows {told:?}"
        );
        assert_eq!(told, rows);
    }
}

trait TapArgs {
    fn tap_args(&mut self, socket: PathBuf) -> Command;
}

impl TapArgs for Command {
    fn tap_args(&mut self, socket: PathBuf) -> Command {
        let mut command = Command::new(self.get_program());
        command
            .args(["--listen", "127.0.0.1:0", "--herdr-socket"])
            .arg(socket);
        command
    }
}

/// A message the worker types, killed at `step`.
async fn worker(step: &str, typed: usize, rows: &[&str]) {
    let mut case = Case::new(step).await;
    case.start().await;
    // At `added` the sender gets no answer.
    let answer = case.queue_the_mark().await;
    if let Some(answer) = answer {
        assert_eq!(answer["outcome"], "queued", "{answer}");
    }
    case.restart().await;
    case.check(typed, rows).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn worker_killed_after_the_message_is_added() {
    worker("added", 1, &["delivered"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn worker_killed_before_the_first_byte() {
    worker("taken", 0, &["uncertain"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn worker_killed_before_the_engines_answer_is_read() {
    worker("typed", 1, &["uncertain"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn worker_killed_before_the_outcome_is_stored() {
    worker("finishing", 1, &["uncertain"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn worker_killed_after_the_outcome_is_stored() {
    worker("finished", 1, &["delivered"]).await;
}

/// A stop or a remove with the mark waiting, killed at `step`.
async fn ending(step: &str, command: &str) {
    let mut case = Case::new(step).await;
    case.start().await;
    let answer = case.queue_the_mark().await.expect("queued");
    assert_eq!(answer["outcome"], "queued", "{answer}");
    let url = format!("{}/v1/bots/a", case.url);
    let request = match command {
        "stop" => case.http.post(format!("{url}/stop")).json(&json!({})),
        _ => case.http.delete(format!("{url}?force=true")),
    };
    if let Ok(answer) = request.send().await {
        panic!(
            "zuisd answered: {} {:?}",
            answer.status(),
            answer.text().await
        );
    }
    case.restart().await;
    let reason = if step == "cancelled" && command == "remove" {
        "cancelled bot_removed"
    } else {
        "cancelled bot_stopped"
    };
    case.check(0, &[reason]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn stop_killed_before_what_waits_is_cancelled() {
    ending("cancelling", "stop").await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn stop_killed_before_the_bot_is_saved_as_stopped() {
    ending("cancelled", "stop").await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn remove_killed_before_what_waits_is_cancelled() {
    ending("cancelling", "remove").await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn remove_killed_before_the_bot_is_deleted() {
    ending("cancelled", "remove").await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn first_start_killed_with_a_message_waiting() {
    let mut case = Case::new("starting").await;
    let empty = json!({});
    let (started, sent) = tokio::join!(case.post("/v1/bots/a/start", &empty), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        case.send(MARK).await
    });
    assert!(started.is_none(), "zuisd answered");
    assert_eq!(sent.expect("queued")["outcome"], "queued");
    case.restart().await;
    case.check(0, &["cancelled bot_stopped"]).await;
}

/// Not the worker: a message typed at once has no place in the queue. Killed on
/// the way, its sender has no answer and there is no row, as before 0.8.
#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn a_send_typed_at_once_killed_before_its_answer() {
    let mut case = Case::new("typed").await;
    case.start().await;
    assert!(case.send(MARK).await.is_none(), "zuisd answered");
    case.restart().await;
    case.check(1, &[]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn an_agent_that_exits_with_three_waiting() {
    let case = Case::new("none").await;
    case.start().await;
    // The agent ends on `/exit`, which waits like the three behind it.
    case.send("first").await.expect("first");
    let exit = case.send("/exit").await.expect("exit");
    assert_eq!(exit["outcome"], "queued", "{exit}");
    for n in 1..=3 {
        let text = format!("waiting-{n};");
        let answer = case.send(&text).await.expect("queued");
        assert_eq!(answer["outcome"], "queued", "{answer}");
    }
    case.until_empty("a", Duration::from_secs(20)).await;
    let page = case.get("/v1/logs?bot=a&state=cancelled").await;
    let rows: Vec<_> = page["entries"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| (row["text"].clone(), row["error"].clone()))
        .collect();
    let expected: Vec<_> = (1..=3)
        .map(|n| (json!(format!("waiting-{n};")), json!("bot_stopped")))
        .collect();
    assert_eq!(rows, expected);
    case.start().await;
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert!(
        !case.input().contains("waiting-"),
        "typed after the next start"
    );
}

/// The Escapes and Ctrl+Cs the stand-in was given. A paste begins with an
/// Escape too, followed by `[`.
fn keys_given(input: &str) -> (usize, usize) {
    let bytes = input.as_bytes();
    let escapes = bytes
        .iter()
        .enumerate()
        .filter(|(at, byte)| **byte == 0x1b && bytes.get(at + 1) != Some(&b'['))
        .count();
    (escapes, input.matches('\u{3}').count())
}

/// A Send now into a turn, killed at `step`.
async fn now(step: &str) -> Case {
    let mut case = Case::new(step).await;
    case.start().await;
    case.send("/work").await.expect("work");
    // Long enough for the engine to see the turn.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let body = json!({ "text": MARK, "mode": "now" });
    let url = format!("{}/v1/bots/a/messages", case.url);
    let answer = case.http.post(url).json(&body).send().await;
    assert!(answer.is_err(), "zuisd answered");
    case.restart().await;
    case
}

/// A person presses a key, and what may then be typed is.
async fn press(case: &Case, key: &str) {
    case.post("/v1/bots/a/keys", &json!({ "keys": [key] }))
        .await
        .expect("keys");
    tokio::time::sleep(Duration::from_secs(5)).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn send_now_killed_after_the_message_is_added() {
    let case = now("added").await;
    // The turn goes on: nothing was pressed, and the message waits.
    assert_eq!(
        (
            keys_given(&case.input()),
            case.typed(),
            case.waiting("a").await
        ),
        ((0, 0), 0, 1)
    );
    press(&case, "Escape").await;
    press(&case, "C-c").await;
    case.check(1, &["delivered"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn send_now_killed_after_the_interrupt_key() {
    let case = now("interrupted").await;
    // The clean-up is gone with the process: the prompt stays, and nothing more
    // is pressed or typed over it.
    assert_eq!(
        (
            keys_given(&case.input()),
            case.typed(),
            case.waiting("a").await
        ),
        ((1, 0), 0, 1)
    );
    press(&case, "C-c").await;
    case.check(1, &["delivered"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn send_now_killed_after_the_clean_up() {
    let case = now("cleared").await;
    assert_eq!(keys_given(&case.input()), (1, 1));
    case.check(1, &["delivered"]).await;
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn send_now_killed_with_the_message_sending() {
    let case = now("taken").await;
    assert_eq!(keys_given(&case.input()), (1, 1));
    case.check(0, &["uncertain"]).await;
}

const SENDERS: usize = 5;
const EACH: usize = 40;

/// `from`'s messages, one after the other, until one is refused. Returns how
/// many were accepted.
async fn sender(case: &Case, from: usize) -> usize {
    for n in 0..EACH {
        let text = json!({ "text": format!("m-{from}-{n};") });
        let (status, body) = case.try_post("/v1/bots/a/messages", &text).await;
        if status != 200 {
            assert_eq!(body["error"]["code"], "bot_not_started", "{status} {body}");
            return n;
        }
    }
    EACH
}

async fn send_all(case: &Case) -> Vec<usize> {
    let (a, b, c, d, e) = tokio::join!(
        sender(case, 0),
        sender(case, 1),
        sender(case, 2),
        sender(case, 3),
        sender(case, 4)
    );
    vec![a, b, c, d, e]
}

/// Which of a sender's messages the agent got, in the order it got them.
fn got(input: &str, from: usize) -> Vec<usize> {
    input
        .split(&format!("m-{from}-"))
        .skip(1)
        .map(|rest| {
            let number = rest.split(';').next().expect("a number");
            number.parse().expect("a number")
        })
        .collect()
}

/// The states of all rows, and the seconds between one delivery and the next.
async fn rows(case: &Case) -> (Vec<String>, Vec<f64>) {
    let page = case.get("/v1/logs?bot=a&limit=1000").await;
    let mut states = Vec::new();
    let mut delivered = Vec::new();
    for row in page["entries"].as_array().expect("rows") {
        let state = row["state"].as_str().expect("state").to_owned();
        if state == "delivered" {
            let ts = row["ts"].as_str().expect("ts");
            let format = &time::format_description::well_known::Rfc3339;
            delivered.push(time::OffsetDateTime::parse(ts, format).expect("time"));
        }
        states.push(state);
    }
    delivered.sort();
    let mut between: Vec<f64> = delivered
        .windows(2)
        .map(|two| (two[1] - two[0]).as_seconds_f64())
        .collect();
    between.sort_by(f64::total_cmp);
    (states, between)
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn two_hundred_messages_from_five_senders() {
    let case = Case::new("none").await;
    case.start().await;
    assert_eq!(send_all(&case).await, [EACH; SENDERS]);
    case.until_empty("a", Duration::from_secs(900)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let input = case.input();
    for from in 0..SENDERS {
        assert_eq!(
            got(&input, from),
            (0..EACH).collect::<Vec<_>>(),
            "sender {from}"
        );
    }
    let (states, between) = rows(&case).await;
    assert_eq!(states.len(), SENDERS * EACH);
    assert!(states.iter().all(|s| s == "delivered"), "{states:?}");
    // One message leaves the gap, a look and the typing after the one before.
    let (median, longest) = (between[between.len() / 2], between[between.len() - 1]);
    println!("head wait: {median:.2} s in the middle, {longest:.2} s the longest");
    assert!(longest < 6.0, "{longest}");
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn a_stop_in_the_middle_of_them() {
    let case = Case::new("none").await;
    case.start().await;
    let empty = json!({});
    let (accepted, ()) = tokio::join!(send_all(&case), async {
        // Some are typed by then, and the senders are still at it or done.
        tokio::time::sleep(Duration::from_secs(30)).await;
        case.post("/v1/bots/a/stop", &empty).await.expect("stop");
    });
    let sent: usize = accepted.iter().sum();
    assert_eq!(case.waiting("a").await, 0);
    let input = case.input();
    let mut typed = 0;
    for from in 0..SENDERS {
        let got = got(&input, from);
        // A start of the order, each one once.
        assert_eq!(got, (0..got.len()).collect::<Vec<_>>(), "sender {from}");
        typed += got.len();
    }
    let (states, _) = rows(&case).await;
    let count = |state: &str| states.iter().filter(|s| *s == state).count();
    // A send refused during the stop has a row of its own, as `failed`.
    let cancelled = count("cancelled");
    println!("sent {sent}, typed {typed}, cancelled {cancelled}");
    assert!(typed > 0 && cancelled > 0);
    assert_eq!(count("delivered"), typed);
    assert_eq!(typed + cancelled, sent);
}

#[tokio::test]
#[ignore = "needs a real Herdr"]
async fn lists_all_the_time_queue_nothing() {
    let case = Case::new("none").await;
    let mut bots = vec!["a".to_owned()];
    for n in 1..10 {
        let name = format!("b{n}");
        let bot = json!({ "name": name, "profile": "stand-in" });
        case.post("/v1/bots", &bot).await.expect("bot");
        bots.push(name);
    }
    for bot in &bots {
        let path = format!("/v1/bots/{bot}/start");
        case.post(&path, &json!({})).await.expect("start");
    }
    // Past the gap of the start.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut lists = 0;
    let sends = async {
        for n in 0..10 {
            for bot in &bots {
                let path = format!("/v1/bots/{bot}/messages");
                let text = json!({ "text": format!("s-{bot}-{n};") });
                let answer = case.post(&path, &text).await.expect("sent");
                assert_eq!(answer["outcome"], "delivered", "{bot} {n}: {answer}");
            }
            tokio::time::sleep(Duration::from_millis(2500)).await;
        }
    };
    tokio::pin!(sends);
    loop {
        tokio::select! {
            () = &mut sends => break,
            _ = case.get("/v1/bots") => lists += 1,
        }
    }
    println!("{lists} lists while 100 messages were sent");
    assert!(lists > 20, "{lists}");

    // Two right after each other: the second waits and arrives by itself.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let first = case.send("pair-one;").await.expect("first");
    let second = case.send("pair-two;").await.expect("second");
    assert_eq!(first["outcome"], "delivered");
    assert_eq!(second["outcome"], "queued", "{second}");
    case.until_empty("a", Duration::from_secs(10)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let input = case.input();
    let one = input.find("pair-one;").expect("one");
    let two = input.find("pair-two;").expect("two");
    assert!(input[one..two].contains('\r'), "both in one input");
}
