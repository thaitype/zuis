use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use zuis_botfiles::DiskFiles;
use zuis_claude::{ClaudeCode, slug};
use zuis_core::terminal::{AgentKind, Where};
use zuis_core::terminal::{
    BotLabel, ConfigDir, EngineKind, KindTable, TerminalBinding, builtin_profiles, resolve_profile,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, ErrorCode, HomeMaker, KindName, Lifecycle,
    ProfileName, ProfileSource, ProfileSpec, ProfileStore, Settings, SettingsStore, Team, Teams,
    Timestamp, WhileWorking,
};
use zuis_server::config::load_profiles;
use zuis_server::home::HomeDirs;
use zuis_server::registry::{ProfileBase, RegistryError, SqliteRegistry};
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
        kind: KindName("claude-code".into()),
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
        runtime: zuis_core::RuntimeName::new("box-a"),
        boxed: Some("c0ffee".into()),
        lifecycle: Lifecycle::Started,
        while_working: Default::default(),
        can_steer: None,
        agent_seen: false,
        started_at: None,
        epoch: 3,
        created_at: Timestamp::from_unix_timestamp(1_800_000_000).expect("time"),
        last_active_at: Timestamp::from_unix_timestamp(1_800_000_100).ok(),
    }
}

#[test]
fn t9_home_is_a_fresh_repository() {
    let tmp = tempfile::tempdir().expect("tmp");
    let homes = HomeDirs::in_dir(tmp.path().join("bots"));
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

fn kinds() -> KindTable {
    KindTable::new(vec![Arc::new(ClaudeCode::new())])
}

fn base() -> ProfileBase {
    let kinds = kinds();
    ProfileBase {
        fixed: builtin_profiles(&kinds).expect("profiles"),
        kinds,
        user_home: "/srv/user".into(),
    }
}

/// Opens a directory whose last registry was dropped. Another test that runs a
/// program holds a copy of the lock until that program has started.
async fn reopen(dir: &Path) -> Result<SqliteRegistry, RegistryError> {
    for _ in 0..100 {
        match SqliteRegistry::open(dir, ENGINES, base()).await {
            Err(RegistryError::Locked(_)) => std::thread::sleep(Duration::from_millis(10)),
            other => return other,
        }
    }
    SqliteRegistry::open(dir, ENGINES, base()).await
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
        "name,profile,home,provider,kind,engine,label,expect_process,agent_session,\
         config_dir,config_dir_explicit,lifecycle,epoch,created_at,last_active_at,runtime,box,\
         while_working,can_steer,agent_seen,started_at"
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
    // One bot in each place: a box, and the local default.
    bare.runtime = zuis_core::RuntimeName::local();
    bare.boxed = None;
    bare.can_steer = Some(false);
    let mut full = binding("a");
    full.can_steer = Some(true);
    full.started_at = Timestamp::from_unix_timestamp(1_800_000_050).ok();
    {
        let store = open(tmp.path()).await;
        assert!(BotRegistry::list(&store).is_empty());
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
        assert_eq!(BotRegistry::get(&store, &name("a")), Some(full.clone()));
        let second = SqliteRegistry::open(tmp.path(), ENGINES, base()).await;
        assert!(matches!(second, Err(RegistryError::Locked(_))));
    }
    let store = open(tmp.path()).await;
    assert_eq!(BotRegistry::list(&store), [full, bare, binding("c")]);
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
        BotRegistry::remove(&store, &name("c")).expect("remove");
        assert_eq!(BotRegistry::list(&store), [binding("a")]);
    }
    let store = open(tmp.path()).await;
    assert_eq!(BotRegistry::list(&store), [binding("a")]);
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
        BotRegistry::remove(&store, &name("a")),
    ] {
        assert_eq!(failed.expect_err("refused").code, ErrorCode::Internal);
    }
    assert_eq!(BotRegistry::list(&store), [binding("a")]);
    assert_eq!(rows(tmp.path()).await, before);
}

#[tokio::test]
async fn a_database_that_cannot_be_used_stops_the_start() {
    for (sql, expected) in [
        ("UPDATE bots SET engine = 'other'", "unknown engine"),
        ("UPDATE bots SET name = 'Not A Name'", ""),
        (
            "UPDATE schema_migrations SET sha256 = 'x'",
            "leaves the file as it is",
        ),
    ] {
        let tmp = tempfile::tempdir().expect("tmp");
        open(tmp.path()).await.save(&binding("a")).expect("save");
        run(tmp.path(), sql).await;
        let failed = reopen(tmp.path()).await.map(|_| ());
        let error = failed.expect_err(sql).to_string();
        assert!(
            error.contains("zuis.db") && error.contains(expected) && !error.contains("delete"),
            "{error}"
        );
    }
}

#[test]
fn t21_config_file_profiles() {
    let tmp = tempfile::tempdir().expect("tmp");
    let path = tmp.path().join("config.toml");
    let load = || load_profiles(&path, &kinds(), Path::new("/srv/user"));
    assert_eq!(load().expect("no file").list().len(), 1);

    fs::write(
        &path,
        "[profiles.claude]\nkind = \"claude-code\"\ncommand = \"X=~/w claude\"\n\
         [profiles.work]\nkind = \"claude-code\"\ncommand = \"claude\"\nmodel = \"sonnet\"\n\
         while_working = \"steer\"\n",
    )
    .expect("write");
    let set = load().expect("load");
    let claude = ProfileName::new("claude").expect("name");
    let replaced = set.get(&claude).expect("claude");
    assert_eq!(replaced.source, ProfileSource::Config);
    assert_eq!(replaced.env, [("X".to_owned(), "/srv/user/w".to_owned())]);
    assert_eq!(set.list().len(), 2);
    assert_eq!(replaced.while_working, WhileWorking::Queue);
    let work = ProfileName::new("work").expect("name");
    let work = set.get(&work).expect("work");
    assert_eq!(work.while_working, WhileWorking::Steer);

    for bad in [
        "[profiles.a]\nkind = \"claude-code\"\n",
        "[profiles.a]\ncommand = \"claude\"\n",
        "[profiles.a]\nkind = \"nope\"\ncommand = \"x\"\n",
        "[profiles.a]\nkind = \"claude-code\"\ncommand = \"x\"\ntypo = 1\n",
        "[profiles.a]\nkind = \"claude-code\"\ncommand = \"x\"\nwhile_working = \"now\"\n",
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

#[tokio::test]
async fn a_session_is_found_only_in_the_homes_directory_it_is_given() {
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
    let kind = ClaudeCode::new();
    let sessions = kind.sessions().expect("sessions");
    let disk = DiskFiles::new([base.clone()], base.join("logs"));
    let exists = async |config: &Path, home: &Path| {
        let at = Where {
            config_dir: Some(config),
            home,
            files: &disk,
        };
        sessions.exists(at, id).await
    };
    assert!(!exists(&config, &home).await);
    std::fs::write(there.join(format!("{id}.jsonl")), "").expect("file");
    assert!(exists(&config, &home).await);
    // Resolving the home is the agent's, once for a bot (@ref CORE-13 `BotFiles`).
    assert!(!exists(&config, &base.join("link")).await);
    assert!(!exists(&config, &base.join("config")).await);
    assert!(!exists(&base, &home).await);
}

fn spec(command: &str) -> ProfileSpec {
    ProfileSpec {
        kind: "claude-code".into(),
        command: command.into(),
        ..ProfileSpec::default()
    }
}

fn profile_name(s: &str) -> ProfileName {
    ProfileName::new(s).expect("name")
}

fn names(store: &SqliteRegistry) -> Vec<(String, ProfileSource)> {
    let list = ProfileStore::list(store).into_iter();
    list.map(|p| (p.name.to_string(), p.source)).collect()
}

/// A `config.toml` that has a profile `work`.
async fn with_config(dir: &Path) -> SqliteRegistry {
    let mut base = base();
    let mut work = resolve_profile(
        &profile_name("work"),
        spec("from-config"),
        &base.kinds,
        &base.user_home,
    )
    .expect("profile");
    work.source = ProfileSource::Config;
    base.fixed.insert(work);
    for _ in 0..100 {
        drop(reopen(dir).await);
        if let Ok(store) = SqliteRegistry::open(dir, ENGINES, base_clone(&base)).await {
            return store;
        }
    }
    panic!("locked");
}

fn base_clone(base: &ProfileBase) -> ProfileBase {
    ProfileBase {
        fixed: base.fixed.clone(),
        kinds: base.kinds.clone(),
        user_home: base.user_home.clone(),
    }
}

#[tokio::test]
async fn settings_are_kept_across_a_restart() {
    let tmp = tempfile::tempdir().expect("tmp");
    {
        let store = open(tmp.path()).await;
        assert!(!store.settings().auto_trust, "off by default");
        let on = Settings { auto_trust: true };
        store.set_settings(on).await.expect("set");
    }
    assert!(open(tmp.path()).await.settings().auto_trust);
}

#[tokio::test]
async fn a_stored_profile_comes_back_as_it_was_written() {
    let tmp = tempfile::tempdir().expect("tmp");
    let full = ProfileSpec {
        description: Some("Work".into()),
        model: Some("sonnet".into()),
        permission_mode: Some("plan".into()),
        while_working: Some("steer".into()),
        ..spec("CLAUDE_CONFIG_DIR=~/w claude")
    };
    let made = {
        let store = open(tmp.path()).await;
        store.create(&profile_name("mine"), full).expect("create");
        ProfileStore::get(&store, &profile_name("mine")).expect("kept")
    };
    assert_eq!(made.source, ProfileSource::Stored);
    assert_eq!(made.while_working, WhileWorking::Steer);
    assert_eq!(
        made.env,
        [("CLAUDE_CONFIG_DIR".into(), "/srv/user/w".into())]
    );
    let store = open(tmp.path()).await;
    assert_eq!(ProfileStore::get(&store, &profile_name("mine")), Some(made));
    let text = Stmt::new("SELECT command FROM profiles");
    let rows = database(tmp.path()).query(text).await.expect("rows");
    let stored = rows[0].text("command").expect("command");
    assert_eq!(stored, "CLAUDE_CONFIG_DIR=~/w claude", "as written");

    ProfileStore::remove(&store, &profile_name("mine")).expect("remove");
    drop(store);
    assert_eq!(names(&open(tmp.path()).await).len(), 1, "the built-in");
}

#[tokio::test]
async fn built_in_and_config_profiles_cannot_be_removed_or_taken() {
    let tmp = tempfile::tempdir().expect("tmp");
    open(tmp.path())
        .await
        .create(&profile_name("work"), spec("stored"))
        .expect("create");
    // The config file has gained the name since.
    let store = with_config(tmp.path()).await;
    let work = profile_name("work");
    assert_eq!(
        names(&store),
        [
            ("claude".into(), ProfileSource::Builtin),
            ("work".into(), ProfileSource::Config),
        ]
    );
    let got = ProfileStore::get(&store, &work).expect("work");
    assert_eq!(got.argv[0], "from-config");
    for name in ["claude", "work"] {
        let name = profile_name(name);
        let removed = ProfileStore::remove(&store, &name).expect_err("fixed");
        assert_eq!(removed.code, ErrorCode::ProfileReadOnly);
        let made = store.create(&name, spec("x")).expect_err("taken");
        assert_eq!(made.code, ErrorCode::ProfileExists);
    }
    drop(store);
    // Without it, the stored one is there again, and only now removable.
    let store = open(tmp.path()).await;
    let got = ProfileStore::get(&store, &work).expect("work");
    assert_eq!(
        (got.source, got.argv[0].as_str()),
        (ProfileSource::Stored, "stored")
    );
    let taken = store.create(&work, spec("x")).expect_err("taken");
    assert_eq!(taken.code, ErrorCode::ProfileExists);
    ProfileStore::remove(&store, &work).expect("remove");
    let gone = ProfileStore::remove(&store, &work).expect_err("gone");
    assert_eq!(gone.code, ErrorCode::ProfileNotFound);
}

#[tokio::test]
async fn a_profile_a_bot_names_stays() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = open(tmp.path()).await;
    let mine = profile_name("mine");
    store.create(&mine, spec("claude")).expect("create");
    let mut bot = binding("a");
    bot.profile = mine.clone();
    store.save(&bot).expect("save");
    let failed = ProfileStore::remove(&store, &mine).expect_err("in use");
    assert_eq!(failed.code, ErrorCode::ProfileInUse);
    assert!(ProfileStore::get(&store, &mine).is_some());
    drop(store);
    let store = open(tmp.path()).await;
    assert!(ProfileStore::get(&store, &mine).is_some(), "still stored");
    BotRegistry::remove(&store, &name("a")).expect("remove bot");
    ProfileStore::remove(&store, &mine).expect("free now");
}

#[tokio::test]
async fn a_profile_that_config_toml_would_refuse_is_not_stored() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = open(tmp.path()).await;
    let mine = profile_name("mine");
    let secret = "zz-secret";
    let model_twice = ProfileSpec {
        model: Some("m".into()),
        ..spec(&format!("{secret} --model other"))
    };
    let unknown = ProfileSpec {
        kind: "nope".into(),
        ..spec(secret)
    };
    let invalid = ErrorCode::InvalidRequest;
    for (bad, code) in [
        (spec(&format!("{secret}\nrm -rf x")), invalid),
        (spec(&format!("{secret} '")), invalid),
        (spec("KEY=only"), invalid),
        (
            spec(&format!("env CLAUDE_CONFIG_DIR=/{secret} claude")),
            invalid,
        ),
        (model_twice, invalid),
        (unknown, ErrorCode::ProfileUnknownKind),
    ] {
        let failed = store.create(&mine, bad).expect_err("refused");
        assert_eq!(failed.code, code, "{}", failed.message);
        assert!(!failed.message.contains(secret), "{}", failed.message);
    }
    assert_eq!(names(&store).len(), 1);
    let count = Stmt::new("SELECT count(*) AS n FROM profiles");
    let rows = database(tmp.path()).query(count).await.expect("rows");
    assert_eq!(rows[0].int("n").expect("n"), 0);
}

#[tokio::test]
async fn a_profile_write_that_fails_changes_neither_memory_nor_the_database() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = open(tmp.path()).await;
    let kept = profile_name("kept");
    store.create(&kept, spec("claude")).expect("create");
    for event in ["INSERT", "DELETE"] {
        let trigger = format!(
            "CREATE TRIGGER no_{event} BEFORE {event} ON profiles \
             BEGIN SELECT RAISE(ABORT, 'refused'); END"
        );
        run(tmp.path(), &trigger).await;
    }
    let before = names(&store);
    for failed in [
        store.create(&profile_name("new"), spec("claude")).map(drop),
        ProfileStore::remove(&store, &kept),
    ] {
        assert_eq!(failed.expect_err("refused").code, ErrorCode::Internal);
    }
    assert_eq!(names(&store), before);
    let count = Stmt::new("SELECT count(*) AS n FROM profiles");
    let rows = database(tmp.path()).query(count).await.expect("rows");
    assert_eq!(rows[0].int("n").expect("n"), 1);
}

fn team(id: &str, members: &[&str]) -> Team {
    Team {
        id: id.into(),
        name: id.to_uppercase(),
        members: members.iter().map(|m| name(m)).collect(),
    }
}

#[tokio::test]
async fn teams_keep_their_order_and_a_removed_bot_leaves_its_own() {
    let tmp = tempfile::tempdir().expect("tmp");
    let after = Teams {
        rev: 2,
        teams: vec![
            team("z", &["c", "b"]),
            team("empty", &[]),
            team("a", &["d"]),
        ],
    };
    {
        let store = open(tmp.path()).await;
        for bot in ["a", "b", "c", "d", "e"] {
            store.save(&binding(bot)).expect("save");
        }
        let teams = vec![
            team("z", &["c", "a", "b"]),
            team("empty", &[]),
            team("a", &["d"]),
        ];
        let written = store.replace_teams(Teams { rev: 0, teams }).expect("write");
        assert_eq!(written.rev, 1);
        // A bot in a team that is saved again stays in it.
        store.save(&binding("c")).expect("save");
        BotRegistry::remove(&store, &name("a")).expect("remove");
        assert_eq!(store.teams(), after);
        // A bot in no team changes nothing about them.
        BotRegistry::remove(&store, &name("e")).expect("remove");
        assert_eq!(store.teams(), after);
    }
    let store = open(tmp.path()).await;
    assert_eq!(store.teams(), after);
}

#[tokio::test]
async fn a_removal_that_cannot_be_written_keeps_the_bot_in_its_team() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = open(tmp.path()).await;
    store.save(&binding("a")).expect("save");
    let teams = vec![team("t", &["a"])];
    let held = store.replace_teams(Teams { rev: 0, teams }).expect("write");
    run(
        tmp.path(),
        "CREATE TRIGGER no_rev BEFORE UPDATE ON teams_revision \
         BEGIN SELECT RAISE(ABORT, 'no'); END",
    )
    .await;
    BotRegistry::remove(&store, &name("a")).expect_err("not written");
    let teams = vec![team("u", &[])];
    store
        .replace_teams(Teams { rev: 1, teams })
        .expect_err("not written");
    assert_eq!(store.teams(), held);
    assert!(BotRegistry::get(&store, &name("a")).is_some());
    drop(store);
    let store = open(tmp.path()).await;
    assert_eq!(store.teams(), held);
    assert!(BotRegistry::get(&store, &name("a")).is_some());
}

#[test]
fn the_instruction_file_names_the_bot_and_says_how_to_answer_a_sender() {
    let tmp = tempfile::tempdir().expect("tmp");
    let homes = HomeDirs::in_dir(tmp.path().join("bots"));
    for (bot, file) in [("ann-a", "CLAUDE.md"), ("ann-b", "AGENTS.md")] {
        let home = homes.create(&name(bot), None, file).expect("create");
        let text = fs::read_to_string(home.join(file)).expect("instructions");
        assert!(text.contains("You are the bot \"ann-"), "{text}");
        assert!(text.contains("through zuis"), "{text}");
        assert!(
            text.contains("`<sender>NAME</sender>` comes from the bot NAME"),
            "{text}"
        );
        assert!(text.contains("`zuis send NAME \"...\"`"), "{text}");
    }
}

// The file of a 0.6 daemon, made by the real 0.6 code (the commit of the 0.6
// release, built as it was): four bots (`alpha` and `gamma` started, `beta`
// stopped, `delta` only made), one profile, one team, three failed sends, and a
// machine client. To make it again: build 0.6, start it on an empty state
// folder with its own Herdr session and stand-in agents, make `alpha`, `beta`,
// `gamma` (a Grok one) and `delta`, start `alpha`, `gamma` and `beta`, stop
// `beta`, send three messages to `alpha`, post a profile, put a team `t1` of
// `alpha` and `beta`, stop the daemon, and checkpoint the WAL so that one file
// is left.
const FIXTURE_06: &[u8] = include_bytes!("fixtures/zuis-0.6.db");

/// The columns each table of the file has now, but the record of its own
/// migrations.
async fn columns_of(dir: &Path) -> Vec<(&'static str, String)> {
    let tables = [
        "audit_log",
        "instance_password",
        "logs",
        "logs_epoch",
        "machine_clients",
        "profiles",
        "team_members",
        "teams",
        "teams_revision",
        "web_sessions",
    ];
    let mut all = Vec::new();
    for table in tables {
        let sql = format!("SELECT group_concat(name) AS n FROM pragma_table_info('{table}')");
        let found = database(dir).query(Stmt::new(sql)).await.expect("columns");
        all.push((table, found[0].text("n").expect("names").to_owned()));
    }
    all
}

/// Those columns of those tables, as they are.
async fn snapshot(dir: &Path, columns: &[(&str, String)]) -> Vec<Vec<Row>> {
    let mut all = Vec::new();
    for (table, columns) in columns {
        let sql = format!("SELECT {columns} FROM {table} ORDER BY rowid");
        all.push(database(dir).query(Stmt::new(sql)).await.expect("rows"));
    }
    all
}

async fn migrations(dir: &Path) -> Vec<(i64, String, String)> {
    let rows = database(dir)
        .query(Stmt::new(
            "SELECT version, name, sha256 FROM schema_migrations ORDER BY version",
        ))
        .await
        .expect("rows");
    rows.iter()
        .map(|r| {
            (
                r.int("version").expect("version"),
                r.text("name").expect("name").to_owned(),
                r.text("sha256").expect("hash").to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_0_6_database_opens_with_every_bot_local_and_nothing_else_changed() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("zuis.db"), FIXTURE_06).expect("copy");
    let before_rows = rows(tmp.path()).await;
    let columns = columns_of(tmp.path()).await;
    let before = snapshot(tmp.path(), &columns).await;
    let first = migrations(tmp.path()).await;
    assert_eq!(first.len(), 3, "the file is a 0.6 one");
    assert_eq!(before_rows.len(), 4);

    let store = open(tmp.path()).await;
    let bots = BotRegistry::list(&store);
    assert_eq!(bots.len(), 4);
    for bot in &bots {
        assert_eq!(bot.runtime.as_str(), "local", "{}", bot.bot);
        assert_eq!(bot.boxed, None, "{}", bot.bot);
    }
    let lifecycles: Vec<_> = bots
        .iter()
        .map(|b| (b.bot.to_string(), b.lifecycle))
        .collect();
    assert!(lifecycles.contains(&("alpha".into(), Lifecycle::Started)));
    assert!(lifecycles.contains(&("beta".into(), Lifecycle::Stopped)));
    assert!(lifecycles.contains(&("delta".into(), Lifecycle::Created)));
    assert_eq!(store.teams().teams.len(), 1, "the team");
    assert!(ProfileStore::get(&store, &profile_name("review")).is_some());
    drop(store);

    // Every old column of every bot is as it was.
    let after_rows = rows(tmp.path()).await;
    assert_eq!(after_rows.len(), before_rows.len());
    for (old, new) in before_rows.iter().zip(&after_rows) {
        for column in [
            "name",
            "profile",
            "home",
            "provider",
            "kind",
            "engine",
            "label",
            "expect_process",
            "agent_session",
            "config_dir",
            "config_dir_explicit",
            "lifecycle",
            "epoch",
            "created_at",
            "last_active_at",
        ] {
            assert_eq!(
                old.get(column).expect("old"),
                new.get(column).expect("new"),
                "{column}"
            );
        }
        assert_eq!(new.text("runtime").expect("runtime"), "local");
        assert_eq!(new.opt_text("box").expect("box"), None);
    }
    // The logs, the team, the profile, the client and the audit trail did not move.
    assert_eq!(snapshot(tmp.path(), &columns).await, before);
    // The record of the migrations: the three old hashes are untouched.
    let second = migrations(tmp.path()).await;
    assert_eq!(second.len(), 6);
    assert_eq!(second[..3], first[..]);
    assert_eq!((second[3].0, second[3].1.as_str()), (4, "runtime"));
    assert_eq!((second[4].0, second[4].1.as_str()), (5, "runner_tokens"));
    assert_eq!((second[5].0, second[5].1.as_str()), (6, "queue"));

    // A second open applies nothing.
    drop(open(tmp.path()).await);
    assert_eq!(migrations(tmp.path()).await, second);
}
