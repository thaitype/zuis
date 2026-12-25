//! The schema files: a new database, an upgrade of a 0.4 one, and the
//! refusals (SERVER-2).

use std::path::Path;

use sha2::{Digest, Sha256};
use zuis_store::schema::{Migration, apply};
use zuis_store::{Db, DbError, SqliteDb, Stmt, open};

const INIT: &str = include_str!("../schema/0001_init.sql");

fn hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn rows(db: &SqliteDb, sql: &str) -> Vec<zuis_store::Row> {
    db.query(Stmt::new(sql)).await.expect(sql)
}

async fn count(db: &SqliteDb, table: &str) -> i64 {
    let sql = format!("SELECT count(*) AS n FROM {table}");
    rows(db, &sql).await[0].int("n").expect("n")
}

/// What 0.4 made: the runner of this crate with only the first file.
async fn make_04(path: &Path) {
    let db = SqliteDb::open(path).expect("open");
    let only_init = [Migration {
        version: 1,
        name: "init",
        sql: INIT,
    }];
    assert_eq!(apply(&db, &only_init).await.expect("0.4"), vec![1]);
    let bot = "INSERT INTO bots (name, profile, home, provider, kind, engine, label, \
               expect_process, agent_session, config_dir, config_dir_explicit, lifecycle, \
               epoch, created_at, last_active_at) \
               VALUES ('ann', 'claude', '/h/ann', 'terminal', 'claude-code', 'herdr', 'ann', \
               'claude', 'sess-1', '/c/ann', 1, 'started', 7, '2026-01-01T00:00:00Z', NULL)";
    let profile = "INSERT INTO profiles (name, kind, command, description, model, permission_mode) \
                   VALUES ('mine', 'claude-code', 'claude --x', 'd', NULL, NULL)";
    let team = "INSERT INTO teams (id, name, position) VALUES ('t1', 'Core', 0)";
    let member = "INSERT INTO team_members (bot, team, position) VALUES ('ann', 't1', 0)";
    let rev = "INSERT INTO teams_revision (only, rev) VALUES (1, 5)";
    let all = [bot, profile, team, member, rev].map(Stmt::new);
    db.batch(all.to_vec()).await.expect("rows");
}

#[test]
fn the_first_file_is_the_one_zuis_0_4_shipped() {
    // Changing 0001 breaks every 0.4 database, so its bytes are pinned.
    assert_eq!(
        hex(INIT),
        "edd939d386a3669f816fc34c7294ecd63932a7d11f98316d1038f62972c02d2d",
        "0001_init.sql was edited: add a new file instead"
    );
}

#[tokio::test]
async fn a_new_database_gets_every_file_once_and_opens_again() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    drop(open(&path).await.expect("new"));
    let db = open(&path).await.expect("again");
    let records = rows(
        &db,
        "SELECT version, name, sha256 FROM schema_migrations ORDER BY version",
    )
    .await;
    let got: Vec<_> = records
        .iter()
        .map(|r| {
            (
                r.int("version").unwrap(),
                r.text("name").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(got, [(1, "init".to_owned()), (2, "auth".to_owned())]);
    assert_eq!(
        records[0].text("sha256").unwrap(),
        hex(INIT),
        "the record holds the hash of the file"
    );
    assert_eq!(
        records[1].text("sha256").unwrap(),
        hex(include_str!("../schema/0002_auth.sql"))
    );
    for table in [
        "instance_password",
        "machine_clients",
        "web_sessions",
        "audit_log",
        "bots",
    ] {
        assert_eq!(count(&db, table).await, 0, "{table}");
    }
}

#[tokio::test]
async fn a_0_4_database_upgrades_and_keeps_its_rows() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    make_04(&path).await;
    let db = open(&path).await.expect("upgrade");
    let bot = &rows(&db, "SELECT * FROM bots").await[0];
    assert_eq!(bot.text("name").unwrap(), "ann");
    assert_eq!(bot.text("agent_session").unwrap(), "sess-1");
    assert_eq!(bot.int("epoch").unwrap(), 7);
    let profile = &rows(&db, "SELECT * FROM profiles").await[0];
    assert_eq!(profile.text("command").unwrap(), "claude --x");
    let member = &rows(&db, "SELECT * FROM team_members").await[0];
    assert_eq!(
        (member.text("bot").unwrap(), member.text("team").unwrap()),
        ("ann", "t1")
    );
    assert_eq!(
        rows(&db, "SELECT rev FROM teams_revision").await[0]
            .int("rev")
            .unwrap(),
        5
    );
    assert_eq!(count(&db, "schema_migrations").await, 2);
    assert_eq!(count(&db, "machine_clients").await, 0);
}

/// What `open` says about the database at `path` after `sql` ran on it.
async fn refusal(path: &Path, sql: &str) -> String {
    let db = SqliteDb::open(path).expect("open");
    db.batch(vec![Stmt::new(sql)]).await.expect("change");
    drop(db);
    match open(path).await {
        Err(DbError::Schema(why)) => why,
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("opened after {sql}"),
    }
}

#[tokio::test]
async fn a_changed_file_is_refused_in_the_old_database_and_in_the_new() {
    let dir = tempfile::tempdir().expect("dir");
    for (version, file) in [(1, "0001_init.sql"), (2, "0002_auth.sql")] {
        let path = dir.path().join(format!("v{version}.db"));
        drop(open(&path).await.expect("make"));
        let sql = format!("UPDATE schema_migrations SET sha256 = 'x' WHERE version = {version}");
        let why = refusal(&path, &sql).await;
        assert!(why.contains(file) && why.contains("differs"), "{why}");
    }
    // A 0.4 database whose 0001 differs is refused before 0002 is applied.
    let path = dir.path().join("old.db");
    make_04(&path).await;
    let why = refusal(&path, "UPDATE schema_migrations SET sha256 = 'x'").await;
    assert!(why.contains("0001_init.sql"), "{why}");
    let db = SqliteDb::open(&path).expect("open");
    assert_eq!(count(&db, "schema_migrations").await, 1);
    let auth = "SELECT name FROM sqlite_master WHERE name = 'audit_log'";
    assert!(rows(&db, auth).await.is_empty(), "nothing was applied");
}

#[tokio::test]
async fn a_file_this_zuisd_does_not_have_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    drop(open(&path).await.expect("make"));
    let sql = "INSERT INTO schema_migrations (version, name, sha256) VALUES (3, 'later', 'x')";
    let why = refusal(&path, sql).await;
    assert!(
        why.contains("0003_later.sql") && why.contains("another version"),
        "{why}"
    );
}

#[tokio::test]
async fn a_database_with_a_gap_in_its_records_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    drop(open(&path).await.expect("make"));
    let why = refusal(&path, "DELETE FROM schema_migrations WHERE version = 1").await;
    assert!(why.contains("no record of version 1"), "{why}");
}

#[tokio::test]
async fn an_unreadable_row_stops_the_open_and_is_not_an_empty_list() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    drop(open(&path).await.expect("make"));
    let db = SqliteDb::open(&path).expect("open");
    let bad = "INSERT INTO machine_clients (id, name, secret_sha256, generation, disabled, created_at) \
               VALUES (CAST(x'ff' AS TEXT), 'n', 's', 1, 0, 0)";
    db.batch(vec![Stmt::new(bad)]).await.expect("row");
    drop(db);
    let failed = open(&path).await.map(|_| ());
    assert!(matches!(failed, Err(DbError::Column(_))), "{failed:?}");
}
