use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use zuis_core::terminal::SessionFiles;
use zuis_core::terminal::{BotLabel, ConfigDir, EngineKind, KindTable, TerminalBinding};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, ErrorCode, HomeMaker, Lifecycle, ProfileName,
    Timestamp,
};
use zuis_server::config::load_profiles;
use zuis_server::home::HomeDirs;
use zuis_server::session::{ClaudeSessions, slug};
use zuis_server::state::{StateError, StateStore};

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

#[test]
fn t9_state_holds_no_pane_id() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = StateStore::open(tmp.path(), ENGINES).expect("open");
    store.save(&binding("a")).expect("save");
    let text = fs::read_to_string(tmp.path().join("bots.json")).expect("read");
    let value: serde_json::Value = serde_json::from_str(&text).expect("json");
    let keys = |v: &serde_json::Value| {
        let mut k: Vec<_> = v.as_object().expect("object").keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(
        keys(&value["bots"][0]),
        [
            "agent",
            "created_at",
            "epoch",
            "home",
            "lifecycle",
            "name",
            "profile"
        ]
    );
    assert_eq!(
        keys(&value["bots"][0]["agent"]),
        [
            "agent_session",
            "config_dir",
            "engine",
            "expect_process",
            "kind",
            "label"
        ]
    );
}

#[test]
fn t12_round_trip_mode_and_lock() {
    let tmp = tempfile::tempdir().expect("tmp");
    let file = tmp.path().join("bots.json");
    {
        let store = StateStore::open(tmp.path(), ENGINES).expect("open");
        assert!(store.list().is_empty());
        store.save(&binding("b")).expect("save");
        store.save(&binding("a")).expect("save");
        store.save(&binding("c")).expect("save");
        store.remove(&name("c")).expect("remove");
        let second = StateStore::open(tmp.path(), ENGINES);
        assert!(matches!(second, Err(StateError::Locked(_))));
    }
    let mode = fs::metadata(&file).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!tmp.path().join("bots.json.tmp").exists());
    let store = StateStore::open(tmp.path(), ENGINES).expect("reopen");
    assert_eq!(store.list(), [binding("a"), binding("b")]);
}

#[test]
fn t12_a_bad_file_stops_the_start() {
    let good_row = r#"{"name":"a","profile":"claude","home":"/srv/a","lifecycle":"created",
        "epoch":0,"created_at":"2026-01-01T00:00:00Z",
        "agent":{"kind":"terminal","engine":"herdr","label":"l","expect_process":"claude"}}"#;
    let file_with = |row: &str| format!(r#"{{"version":2,"bots":[{row}]}}"#);
    for bad in [
        "{".to_owned(),
        r#"{"version":1,"bots":[]}"#.to_owned(),
        r#"{"bots":[]}"#.to_owned(),
        file_with(&good_row.replace("\"terminal\"", "\"sdk\"")),
        file_with(&good_row.replace("\"herdr\"", "\"other\"")),
        file_with(&format!("{good_row},{good_row}")),
    ] {
        let tmp = tempfile::tempdir().expect("tmp");
        let path = tmp.path().join("bots.json");
        fs::write(&path, &bad).expect("write");
        let error = StateStore::open(tmp.path(), ENGINES).map(|_| ());
        let error = error.expect_err(&bad).to_string();
        assert!(error.contains("bots.json"), "{error}");
        assert_eq!(fs::read_to_string(&path).expect("read"), bad);
    }
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("bots.json"), file_with(good_row)).expect("write");
    StateStore::open(tmp.path(), ENGINES).expect("the good row loads");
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
