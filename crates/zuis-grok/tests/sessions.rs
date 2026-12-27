//! A session store built here, in the shapes Grok 2.0.25 writes.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use zuis_botfiles::DiskFiles;
use zuis_core::terminal::{AgentKind, SessionStore, Where};
use zuis_core::{ErrorCode, TurnRole, Window};
use zuis_grok::Grok;

const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const C: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

fn number(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

enum Field<'a> {
    Int(u32, u64),
    Bytes(u32, &'a [u8]),
}

fn message(fields: &[Field]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in fields {
        match field {
            Field::Int(n, value) => {
                number(&mut out, u64::from(*n) << 3);
                number(&mut out, *value);
            }
            Field::Bytes(n, value) => {
                number(&mut out, u64::from(*n) << 3 | 2);
                number(&mut out, value.len() as u64);
                out.extend_from_slice(value);
            }
        }
    }
    out
}

use Field::{Bytes, Int};

struct Db(Connection);

impl Db {
    fn blob(&self, bytes: &[u8]) -> Vec<u8> {
        let hash = Sha256::digest(bytes);
        let key = format!("agentKv:blob:{hash:x}");
        self.0
            .execute(
                "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
                params![key, bytes],
            )
            .expect("blob");
        hash.to_vec()
    }

    fn manifest(&self, id: &str, root: &[u8]) {
        let hex: String = root.iter().map(|b| format!("{b:02x}")).collect();
        let manifest = serde_json::json!({
            "manifestVersion": 1, "sessionId": id, "latestRootBlobIdHex": hex,
        });
        self.0
            .execute(
                "INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?1)",
                [manifest.to_string()],
            )
            .expect("manifest");
    }
}

/// A conversation with a tool call and one compaction, then a turn whose second
/// tool has no record.
fn fill(db: &Db, id: &str) {
    let call = serde_json::json!({ "role": "assistant", "content": [
        { "type": "tool-call", "toolCallId": "call\n1", "toolName": "Shell",
          "args": { "command": "false" } },
    ]});
    let result = serde_json::json!({ "role": "tool", "content": [
        { "type": "tool-result", "toolCallId": "call\n1", "toolName": "Shell",
          "result": "exit: 1\n" },
    ]});
    let call = db.blob(call.to_string().as_bytes());
    let result = db.blob(result.to_string().as_bytes());
    let text = |kind, value: &str| {
        let inner = message(&[Bytes(1, value.as_bytes()), Int(2, 1_000)]);
        db.blob(&message(&[Bytes(kind, &inner)]))
    };
    let tool = |id: &str| {
        let inner = message(&[Bytes(57, id.as_bytes()), Int(59, 2_000), Int(60, 3_000)]);
        db.blob(&message(&[Bytes(2, &inner)]))
    };
    let turn = |prompt: &str, actions: &[Vec<u8>], compacted: bool| {
        let prompt = db.blob(&message(&[Bytes(1, prompt.as_bytes()), Int(25, 500)]));
        let mut fields = vec![Bytes(1, &prompt)];
        fields.extend(actions.iter().map(|a| Bytes(2, a.as_slice())));
        fields.push(Bytes(17, b""));
        if compacted {
            fields.push(Bytes(1001, &[2]));
        }
        db.blob(&message(&[Bytes(1, &message(&fields))]))
    };
    let first = turn(
        "run it",
        &[text(3, "thinking"), tool("call\n1"), text(1, "It failed.")],
        true,
    );
    let second = turn("again", &[tool("call-2")], false);
    // The compaction left the calls out of the root, and its checkpoint has them.
    let checkpoint = db.blob(&message(&[
        Bytes(1, &call),
        Bytes(1, &result),
        Bytes(2, b"What was said before."),
    ]));
    let root = db.blob(&message(&[
        Bytes(8, &first),
        Bytes(8, &second),
        Bytes(13, &checkpoint),
        Int(999, 1),
    ]));
    db.manifest(id, &root);
}

/// Every path, as a bot on this machine may read them.
fn disk() -> DiskFiles {
    DiskFiles::new(
        [PathBuf::from("/")],
        PathBuf::from("/nonexistent-zuis-test-logs"),
    )
}

struct Bot {
    dir: tempfile::TempDir,
    home: PathBuf,
}

impl Bot {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("home");
        Self { dir, home }
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("grok")
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.config().join("agent-host/sessions").join(id)
    }

    fn session(&self, id: &str, workspace: &Path, more: serde_json::Value) -> Db {
        let folder = self.folder(id);
        std::fs::create_dir_all(&folder).expect("folder");
        let mut meta = serde_json::json!({
            "schemaVersion": 1, "sessionId": id, "workspacePaths": [workspace],
        });
        let more = more.as_object().cloned().unwrap_or_default();
        meta.as_object_mut().expect("object").extend(more);
        std::fs::write(folder.join("meta.json"), meta.to_string()).expect("meta");
        let db = Connection::open(folder.join("session.sqlite")).expect("db");
        db.execute_batch(
            "CREATE TABLE ItemTable (key TEXT UNIQUE, value BLOB);
             CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
        )
        .expect("tables");
        Db(db)
    }

    /// When `meta.json` was last written, in seconds after 1970.
    fn written(&self, id: &str, seconds: u64) {
        let file = std::fs::File::options()
            .write(true)
            .open(self.folder(id).join("meta.json"))
            .expect("meta");
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
            .expect("time");
    }

    /// The reads are async; a test of one thread waits for them here.
    fn with<T>(&self, read: impl AsyncFnOnce(&dyn SessionStore, Where<'_>) -> T) -> T {
        let grok = Grok::new();
        let config = self.config();
        let at = Where {
            config_dir: Some(&config),
            home: &self.home,
            files: &disk(),
        };
        let store = grok.sessions().expect("sessions");
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(read(&*store, at))
    }

    fn ids(&self) -> Vec<String> {
        self.with(async |s, at| s.list(at).await.into_iter().map(|s| s.id).collect())
    }
}

#[test]
fn only_the_sessions_of_the_home_are_the_bots() {
    let bot = Bot::new();
    bot.session(A, &bot.home, serde_json::json!({ "title": "Mine" }));
    bot.session(B, bot.dir.path(), serde_json::json!({}));
    bot.session(C, &bot.home, serde_json::json!({ "isArchived": true }));
    assert_eq!(bot.ids(), [A]);
    bot.with(async |s, at| {
        assert_eq!(s.list(at).await[0].name, "Mine");
        assert!(s.exists(at, A).await);
        assert!(!s.exists(at, B).await);
        assert!(!s.exists(at, "../other").await);
    });
}

/// A bot home that is reached through a link (on macOS the temporary folder is
/// one: `/var` is `/private/var`) has the sessions of its real folder, whether
/// the session names the real folder or the link, and whichever of them the
/// store is given.
#[test]
fn a_home_reached_through_a_link_has_its_sessions() {
    let bot = Bot::new();
    let link = bot.dir.path().join("link");
    std::os::unix::fs::symlink(&bot.home, &link).expect("link");
    let real = bot.home.canonicalize().expect("real");
    bot.session(A, &real, serde_json::json!({}));
    bot.session(B, &link, serde_json::json!({}));
    let config = bot.config();
    for (given, kind) in [(&link, "the link"), (&real, "the real folder")] {
        let at_home = |read: &mut Vec<String>, exists: &mut bool| {
            let grok = Grok::new();
            let at = Where {
                config_dir: Some(&config),
                home: given,
                files: &disk(),
            };
            let store = grok.sessions().expect("sessions");
            tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("runtime")
                .block_on(async {
                    *read = store.list(at).await.into_iter().map(|s| s.id).collect();
                    *exists = store.exists(at, A).await && store.exists(at, B).await;
                });
        };
        let (mut ids, mut exists) = (Vec::new(), false);
        at_home(&mut ids, &mut exists);
        ids.sort();
        assert_eq!(ids, [A, B], "listed, home given as {kind}");
        assert!(exists, "found by id, home given as {kind}");
    }
}

#[test]
fn a_bad_meta_or_a_link_is_passed_over() {
    let bot = Bot::new();
    bot.session(A, &bot.home, serde_json::json!({ "schemaVersion": 2 }));
    bot.session(B, &bot.home, serde_json::json!({ "sessionId": C }));
    let other = Bot::new();
    other.session(C, &bot.home, serde_json::json!({}));
    std::os::unix::fs::symlink(other.folder(C), bot.folder(C)).expect("link");
    assert!(bot.ids().is_empty());
}

#[test]
fn a_resumed_session_is_the_newest_though_grok_did_not_update_its_time() {
    let bot = Bot::new();
    bot.session(
        A,
        &bot.home,
        serde_json::json!({ "updatedAtMs": 1_000_000 }),
    );
    // New, nothing said: no time of its own.
    bot.session(B, &bot.home, serde_json::json!({}));
    bot.written(A, 1_000);
    bot.written(B, 2_000);
    assert_eq!(bot.ids(), [B, A]);
    bot.written(A, 3_000);
    assert_eq!(bot.ids(), [A, B]);
    bot.with(async |s, at| {
        assert_eq!(s.current(at, None, Some(B)).await.as_deref(), Some(A));
        // Continue goes where zuis knows the bot was, if that is saved.
        assert_eq!(s.resumable(at, None, Some(B)).await.as_deref(), Some(B));
        assert_eq!(s.resumable(at, None, Some(C)).await.as_deref(), Some(A));
        // Not yet written by Grok: nothing else takes its place.
        assert_eq!(s.current(at, None, Some(C)).await, None);
    });
}

fn turns(bot: &Bot) -> Result<zuis_core::Transcript, zuis_core::CoreError> {
    bot.with(async |s, at| s.transcript(at, A, Window::default()).await)
}

#[test]
fn the_transcript_is_the_graph_of_the_store() {
    let bot = Bot::new();
    fill(&bot.session(A, &bot.home, serde_json::json!({})), A);
    let read = turns(&bot).expect("read");
    let shown: Vec<_> = read
        .turns
        .iter()
        .map(|t| (t.role, t.text.as_deref().unwrap_or("-")))
        .collect();
    assert_eq!(
        shown,
        [
            (TurnRole::Human, "run it"),
            (TurnRole::Agent, "-"),
            (TurnRole::Agent, "It failed."),
            (TurnRole::CompactSummary, "What was said before."),
            (TurnRole::Human, "again"),
            // In its place, so the gap shows.
            (TurnRole::Agent, "⚠ zuis could not read one item here"),
        ]
    );
    let tool = &read.turns[1].tools[0];
    assert_eq!((tool.name.as_str(), tool.is_error), ("Shell", true));
    assert_eq!(tool.result.as_deref(), Some("exit: 1\n"));
    assert_eq!(tool.input["command"], "false");
    assert_eq!(read.turns[1].thinking.as_deref(), Some("thinking"));
    assert_eq!(read.total, 6);
}

#[test]
fn a_damaged_blob_is_a_gap() {
    let bot = Bot::new();
    let db = bot.session(A, &bot.home, serde_json::json!({}));
    fill(&db, A);
    db.0.execute(
        "UPDATE cursorDiskKV SET value = x'00' WHERE CAST(value AS TEXT) LIKE '%run it%'",
        [],
    )
    .expect("damage");
    let read = turns(&bot).expect("read");
    assert_eq!(read.turns[0].role, TurnRole::Agent);
    assert_eq!(read.total, 6);
}

#[test]
fn a_store_of_another_session_is_refused() {
    let bot = Bot::new();
    fill(&bot.session(A, &bot.home, serde_json::json!({})), B);
    assert_eq!(
        turns(&bot).expect_err("refused").code,
        ErrorCode::TranscriptUnreadable
    );
}

#[test]
fn a_store_that_cannot_be_read_says_so_and_a_missing_one_has_no_turns() {
    let bot = Bot::new();
    bot.session(B, &bot.home, serde_json::json!({}));
    // Not saved yet.
    assert_eq!(turns(&bot).expect("nothing").total, 0);
    bot.session(A, &bot.home, serde_json::json!({ "schemaVersion": 2 }));
    let code = |bot| turns(bot).expect_err("unreadable").code;
    assert_eq!(code(&bot), ErrorCode::TranscriptUnreadable);
    std::fs::write(bot.folder(A).join("meta.json"), "{").expect("meta");
    assert_eq!(code(&bot), ErrorCode::TranscriptUnreadable);

    // A database that is not one.
    let other = Bot::new();
    other.session(A, &other.home, serde_json::json!({}));
    std::fs::write(other.folder(A).join("session.sqlite"), "not a database").expect("db");
    assert_eq!(code(&other), ErrorCode::TranscriptUnreadable);
}

/// Set for the run of the test below whose standard error is read.
const CHILD: &str = "ZUIS_TEST_WARNINGS";

// In a process of its own, because the test harness keeps what a test prints.
#[test]
fn what_cannot_be_read_is_said_once_on_standard_error() {
    if std::env::var_os(CHILD).is_some() {
        let bot = Bot::new();
        fill(&bot.session(A, &bot.home, serde_json::json!({})), A);
        bot.session(B, &bot.home, serde_json::json!({ "schemaVersion": 2 }));
        let grok = Grok::new();
        let config = bot.config();
        let at = Where {
            config_dir: Some(&config),
            home: &bot.home,
            files: &disk(),
        };
        let store = grok.sessions().expect("sessions");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        for _ in 0..2 {
            runtime.block_on(store.list(at));
            runtime
                .block_on(store.transcript(at, A, Window::default()))
                .expect("read");
        }
        return;
    }
    let name = "what_cannot_be_read_is_said_once_on_standard_error";
    let run = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([name, "--exact", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .expect("run");
    assert!(run.status.success(), "{run:?}");
    let said = String::from_utf8(run.stderr).expect("utf8");
    for line in [
        format!("zuisd: Grok session {B}: meta.json is not of a known shape"),
        "zuisd: Grok session: unknown field 999 in the root".to_owned(),
    ] {
        assert_eq!(said.matches(&line).count(), 1, "{said}");
    }
}

#[test]
fn the_sessions_are_read_through_the_files_the_core_gives_and_no_other() {
    let bot = Bot::new();
    fill(&bot.session(A, &bot.home, serde_json::json!({})), A);
    assert_eq!(bot.ids(), [A]);
    // Files that reach the home but not the config directory see nothing.
    let narrow = DiskFiles::new([bot.home.clone()], bot.dir.path().join("logs"));
    let config = bot.config();
    let at = Where {
        config_dir: Some(&config),
        home: &bot.home,
        files: &narrow,
    };
    let grok = Grok::new();
    let store = grok.sessions().expect("sessions");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    assert!(runtime.block_on(store.list(at)).is_empty());
    assert!(!runtime.block_on(store.exists(at, A)));
}

#[test]
fn files_that_cannot_hand_out_a_path_cannot_open_the_database() {
    use zuis_core::BotFiles;
    // As a remote bot's files do on the node: the runner reads the database.
    struct Remote(DiskFiles);
    #[async_trait::async_trait]
    impl BotFiles for Remote {
        async fn realpath(&self, p: &Path) -> Result<PathBuf, zuis_core::FilesError> {
            self.0.realpath(p).await
        }
        async fn stat(&self, p: &Path) -> Result<zuis_core::Stat, zuis_core::FilesError> {
            self.0.stat(p).await
        }
        async fn list(&self, p: &Path) -> Result<Vec<zuis_core::Entry>, zuis_core::FilesError> {
            self.0.list(p).await
        }
        async fn read(&self, p: &Path, o: u64, m: u64) -> Result<Vec<u8>, zuis_core::FilesError> {
            self.0.read(p, o, m).await
        }
        async fn clear_hook_log(&self, p: &Path) -> Result<(), zuis_core::FilesError> {
            self.0.clear_hook_log(p).await
        }
    }
    let bot = Bot::new();
    fill(&bot.session(A, &bot.home, serde_json::json!({})), A);
    let files = Remote(disk());
    let config = bot.config();
    let at = Where {
        config_dir: Some(&config),
        home: &bot.home,
        files: &files,
    };
    let grok = Grok::new();
    let store = grok.sessions().expect("sessions");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let refused = runtime
        .block_on(store.transcript(at, A, Window::default()))
        .expect_err("no path");
    assert_eq!(refused.code, ErrorCode::TranscriptUnreadable);
    // It lists, since that needs no path.
    assert_eq!(runtime.block_on(store.list(at)).len(), 1);
}

/// Files whose paths are made up: `/zuis-virtual/x` is `x` under the real
/// folder of the bot, so a read that skips these files finds nothing. It counts
/// the calls it is given, by name.
struct Virtual {
    real: PathBuf,
    inner: DiskFiles,
    calls: std::sync::Mutex<Vec<&'static str>>,
}

const VIRTUAL: &str = "/zuis-virtual";

impl Virtual {
    fn new(real: &Path) -> Self {
        let real = real.canonicalize().expect("real");
        Self {
            inner: DiskFiles::new([real.clone()], real.join("logs")),
            real,
            calls: std::sync::Mutex::default(),
        }
    }

    fn on_disk(&self, path: &Path) -> Result<PathBuf, zuis_core::FilesError> {
        let rest = path
            .strip_prefix(VIRTUAL)
            .map_err(|_| zuis_core::FilesError::Denied(path.display().to_string()))?;
        Ok(self.real.join(rest))
    }

    fn made_up(&self, path: &Path) -> PathBuf {
        Path::new(VIRTUAL).join(path.strip_prefix(&self.real).unwrap_or(path))
    }

    fn called(&self, name: &'static str) {
        self.calls.lock().expect("calls").push(name);
    }

    fn count(&self, name: &str) -> usize {
        self.calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|c| **c == name)
            .count()
    }
}

#[async_trait::async_trait]
impl zuis_core::BotFiles for Virtual {
    async fn realpath(&self, p: &Path) -> Result<PathBuf, zuis_core::FilesError> {
        self.called("realpath");
        Ok(self.made_up(&self.inner.realpath(&self.on_disk(p)?).await?))
    }
    async fn stat(&self, p: &Path) -> Result<zuis_core::Stat, zuis_core::FilesError> {
        self.called("stat");
        self.inner.stat(&self.on_disk(p)?).await
    }
    async fn list(&self, p: &Path) -> Result<Vec<zuis_core::Entry>, zuis_core::FilesError> {
        self.called("list");
        self.inner.list(&self.on_disk(p)?).await
    }
    async fn read(&self, p: &Path, o: u64, m: u64) -> Result<Vec<u8>, zuis_core::FilesError> {
        self.called("read");
        self.inner.read(&self.on_disk(p)?, o, m).await
    }
    async fn clear_hook_log(&self, p: &Path) -> Result<(), zuis_core::FilesError> {
        self.called("clear_hook_log");
        self.inner.clear_hook_log(&self.on_disk(p)?).await
    }
    fn local_path(&self, p: &Path) -> Option<PathBuf> {
        self.called("local_path");
        self.on_disk(p).ok()
    }
}

/// Every look the store takes at the bot goes through the files it is given:
/// the paths it is given do not exist on this disk, so one look that goes to
/// the disk finds nothing and the answer is wrong.
#[tokio::test]
async fn every_call_of_the_grok_store_goes_through_the_files() {
    let bot = Bot::new();
    let files = Virtual::new(bot.dir.path());
    let home = Path::new(VIRTUAL).join("home");
    let config = Path::new(VIRTUAL).join("grok");
    assert!(!home.exists(), "the paths are made up");
    fill(&bot.session(A, &home, serde_json::json!({})), A);
    let at = Where {
        config_dir: Some(&config),
        home: &home,
        files: &files,
    };
    let store = Grok::new().sessions().expect("sessions");
    let listed: Vec<_> = store.list(at).await.into_iter().map(|s| s.id).collect();
    assert_eq!(listed, [A]);
    assert!(store.exists(at, A).await);
    let read = store
        .transcript(at, A, Window::default())
        .await
        .expect("read");
    assert_eq!(read.total, 6);
    assert!(store.stamp(at, A).await.is_some());
    for call in ["realpath", "stat", "list", "read", "local_path"] {
        assert!(files.count(call) > 0, "no {call} went through the files");
    }
}
