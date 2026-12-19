use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use zuis_core::terminal::SessionFiles;
use zuis_core::terminal::{BotLabel, ConfigDir, EngineKind, KindTable, TerminalBinding};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, ErrorCode, HomeMaker, Lifecycle, ProfileName,
    Timestamp,
};
use zuis_server::config::load_profiles;
use zuis_server::home::HomeDirs;
use zuis_server::registry::{RegistryError, SqliteRegistry};
use zuis_server::session::{ClaudeSessions, slug};
use zuis_store::{Db, Row, SqliteDb, Stmt};

const ENGINES: &[EngineKind] = &[EngineKind("herdr")];

fn name(s: &str) -> BotName {
    BotName::new(s).expect("name")
}

fn binding(bot: &str) -> Binding {
    Binding {
        bot: name(bot),
        profile: ProfileName::new("claude").expect("profile"),
        home: "/srv/bots/x".into(),
        agent: AgentBinding::Terminal(TerminalBinding {
            engine: ENGINES[0],
            label: BotLabel(format!("zuis-{bot}-0a1b2c3d")),
            expect_process: "claude".into(),
            config_dir: Some(ConfigDir {
                path: "/srv/claude".into(),
                explicit: true,
            }),
            agent_session: Some("s-1".into()),
        }),
        lifecycle: Lifecycle::Started,
        epoch: 3,
        created_at: Timestamp::from_unix_timestamp(1_800_000_000).expect("time"),
    }
}

#[test]
fn t9_home_is_a_fresh_repository() {
    let tmp = tempfile::tempdir().expect("tmp");
    let homes = HomeDirs {
        base: tmp.path().join("bots"),
    };
    for (bot, file) in [("a", "CLAUDE.md"), ("b", "AGENTS.md")] {
        let home = homes.create(&name(bot), None, file).expect("create");
        assert_eq!(home, tmp.path().join("bots").join(bot));
        assert!(home.join(file).is_file() && home.join(".gitignore").is_file());
        let log = Command::new("git")
            .args(["rev-list", "--all", "--count"])
            .current_dir(&home)
            .output()
            .expect("git");
        assert!(home.join(".git").is_dir());
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "0");
    }

    let taken = tmp.path().join("taken");
    fs::create_dir(&taken).expect("dir");
    fs::write(taken.join("keep"), "x").expect("file");
    let error = homes
        .create(&name("c"), Some(taken.clone()), "CLAUDE.md")
        .expect_err("not empty");
    assert_eq!(error.code, ErrorCode::HomeNotEmpty);
    let entries: Vec<_> = fs::read_dir(&taken).expect("read").collect();
    assert_eq!(entries.len(), 1, "nothing was written");
    let relative = homes.create(&name("d"), Some("rel".into()), "CLAUDE.md");
    assert_eq!(
        relative.expect_err("relative").code,
        ErrorCode::InvalidRequest
    );
}

/// Opens a directory whose last registry was dropped. Another test that runs a
/// program holds a copy of the lock until that program has started.
async fn reopen(dir: &Path) -> Result<SqliteRegistry, RegistryError> {
    for _ in 0..100 {
        match SqliteRegistry::open(dir, ENGINES).await {
            Err(RegistryError::Locked(_)) => std::thread::sleep(Duration::from_millis(10)),
            other => return other,
        }
    }
    SqliteRegistry::open(dir, ENGINES).await
}

async fn open(dir: &Path) -> SqliteRegistry {
    reopen(dir).await.expect("open")
}

fn database(dir: &Path) -> SqliteDb {
    SqliteDb::open(&dir.join("zuis.db")).expect("database")
}

async fn run(dir: &Path, sql: &str) {
    database(dir)
        .batch(vec![Stmt::new(sql)])
        .await
        .expect("statement");
}

/// Every stored row, as SQLite would print it.
async fn rows(dir: &Path) -> Vec<Row> {
    let all = Stmt::new("SELECT * FROM bots ORDER BY name");
    database(dir).query(all).await.expect("rows")
}

#[tokio::test]
async fn t9_state_holds_no_pane_id() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = open(tmp.path()).await;
    store.save(&binding("a")).expect("save");
    let columns = Stmt::new("SELECT group_concat(name) AS n FROM pragma_table_info('bots')");
    let found = database(tmp.path()).query(columns).await.expect("columns");
    assert_eq!(
        found[0].text("n").expect("names"),
        "name,profile,home,agent_kind,engine,label,expect_process,agent_session,\
         config_dir,config_dir_explicit,lifecycle,epoch,created_at"
    );
}

#[tokio::test]
async fn t12_every_field_comes_back_after_a_reopen() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut bare = binding("b");
    let AgentBinding::Terminal(terminal) = &mut bare.agent else {
        panic!("not a terminal");
    };
    terminal.agent_session = None;
    terminal.config_dir = None;
    bare.lifecycle = Lifecycle::Created;
    let mut full = binding("a");
    {
        let store = open(tmp.path()).await;
        assert!(store.list().is_empty());
        store.save(&bare).expect("save");
        store.save(&full).expect("save");
        // A second save replaces the record.
        full.lifecycle = Lifecycle::Stopped;
        full.epoch = 4;
        let AgentBinding::Terminal(terminal) = &mut full.agent else {
            panic!("not a terminal");
        };
        terminal.agent_session = Some("s-2".into());
        terminal.config_dir = Some(ConfigDir {
            path: "/srv/other".into(),
            explicit: false,
        });
        store.save(&full).expect("save");
        store.save(&binding("c")).expect("save");
        assert_eq!(store.get(&name("a")), Some(full.clone()));
        let second = SqliteRegistry::open(tmp.path(), ENGINES).await;
        assert!(matches!(second, Err(RegistryError::Locked(_))));
    }
    let store = open(tmp.path()).await;
    assert_eq!(store.list(), [full, bare, binding("c")]);
    let mode = fs::metadata(tmp.path().join("zuis.db")).expect("meta");
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
}

#[tokio::test]
async fn a_removed_bot_stays_removed() {
    let tmp = tempfile::tempdir().expect("tmp");
    {
        let store = open(tmp.path()).await;
        store.save(&binding("a")).expect("save");
        store.save(&binding("c")).expect("save");
        store.remove(&name("c")).expect("remove");
        assert_eq!(store.list(), [binding("a")]);
    }
    let store = open(tmp.path()).await;
    assert_eq!(store.list(), [binding("a")]);
}

#[tokio::test]
async fn a_write_that_fails_changes_neither_memory_nor_the_database() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = open(tmp.path()).await;
    store.save(&binding("a")).expect("save");
    let before = rows(tmp.path()).await;
    for event in ["INSERT", "UPDATE", "DELETE"] {
        let trigger = format!(
            "CREATE TRIGGER no_{event} BEFORE {event} ON bots \
             BEGIN SELECT RAISE(ABORT, 'refused'); END"
        );
        run(tmp.path(), &trigger).await;
    }
    let mut changed = binding("a");
    changed.epoch = 9;
    for failed in [
        store.save(&binding("b")),
        store.save(&changed),
        store.remove(&name("a")),
    ] {
        assert_eq!(failed.expect_err("refused").code, ErrorCode::Internal);
    }
    assert_eq!(store.list(), [binding("a")]);
    assert_eq!(rows(tmp.path()).await, before);
}

#[tokio::test]
async fn a_database_that_cannot_be_used_stops_the_start() {
    for (sql, expected) in [
        ("UPDATE bots SET engine = 'other'", "unknown engine"),
        ("UPDATE bots SET name = 'Not A Name'", ""),
        (
            "UPDATE schema_migrations SET sha256 = 'x'",
            "delete this file",
        ),
    ] {
        let tmp = tempfile::tempdir().expect("tmp");
        open(tmp.path()).await.save(&binding("a")).expect("save");
        run(tmp.path(), sql).await;
        let failed = reopen(tmp.path()).await.map(|_| ());
        let error = failed.expect_err(sql).to_string();
        assert!(
            error.contains("zuis.db") && error.contains(expected),
            "{error}"
        );
    }
}

#[test]
fn t21_config_file_profiles() {
    let tmp = tempfile::tempdir().expect("tmp");
    let path = tmp.path().join("config.toml");
    let load = || load_profiles(&path, &KindTable::default(), Path::new("/srv/user"));
    assert_eq!(load().expect("no file").list().len(), 2);

    fs::write(
        &path,
        "[profiles.claude]\nkind = \"claude-code\"\ncommand = \"X=~/w claude\"\n\
         [profiles.work]\nkind = \"claude-code\"\ncommand = \"claude\"\nmodel = \"sonnet\"\n",
    )
    .expect("write");
    let set = load().expect("load");
    let claude = ProfileName::new("claude").expect("name");
    let replaced = set.get(&claude).expect("claude");
    assert!(!replaced.builtin);
    assert_eq!(replaced.env, [("X".to_owned(), "/srv/user/w".to_owned())]);
    assert_eq!(set.list().len(), 3);

    for bad in [
        "[profiles.a]\nkind = \"claude-code\"\n",
        "[profiles.a]\ncommand = \"claude\"\n",
        "[profiles.a]\nkind = \"nope\"\ncommand = \"x\"\n",
        "[profiles.a]\nkind = \"codex\"\ncommand = \"x\"\ntypo = 1\n",
    ] {
        fs::write(&path, bad).expect("write");
        let error = load().expect_err(bad).to_string();
        assert!(error.contains("config.toml"), "{error}");
    }
}

/// The values were read off Claude Code 2.1.353.
#[test]
fn a_session_directory_is_named_as_claude_code_names_it() {
    for (path, expected) in [
        (
            "/tmp/zt-s7.ByJocj/odd/a.b_c d+e@f",
            "-tmp-zt-s7-ByJocj-odd-a-b-c-d-e-f",
        ),
        (
            "/tmp/zt-s7.ByJocj/uni/ü-ก-😀x",
            "-tmp-zt-s7-ByJocj-uni-------x",
        ),
    ] {
        assert_eq!(slug(path).as_deref(), Some(expected));
    }
    assert_eq!(slug(&"a".repeat(200)).map(|s| s.len()), Some(200));
    assert_eq!(slug(&"a".repeat(201)), None);
}

#[test]
fn a_session_is_found_only_in_the_resolved_homes_directory() {
    let dir = tempfile::tempdir().expect("dir");
    let base = dir.path().canonicalize().expect("base");
    let home = base.join("real");
    std::fs::create_dir(&home).expect("home");
    std::os::unix::fs::symlink(&home, base.join("link")).expect("link");
    let config = base.join("config");
    let there = config
        .join("projects")
        .join(slug(home.to_str().expect("utf8")).expect("slug"));
    std::fs::create_dir_all(&there).expect("dir");
    let id = "0aa35928-0c6e-4b3b-b033-d066bf6c28ce";
    assert!(!ClaudeSessions.exists(&config, &home, id));
    std::fs::write(there.join(format!("{id}.jsonl")), "").expect("file");
    assert!(ClaudeSessions.exists(&config, &home, id));
    assert!(ClaudeSessions.exists(&config, &base.join("link"), id));
    assert!(!ClaudeSessions.exists(&config, &base.join("config"), id));
    assert!(!ClaudeSessions.exists(&base, &home, id));
}
