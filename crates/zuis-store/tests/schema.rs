//! The schema files: a new database, an upgrade of a 0.4 one, and the
//! refusals (@ref SERVER-2).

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
    assert_eq!(
        got,
        [
            (1, "init".to_owned()),
            (2, "auth".to_owned()),
            (3, "logs".to_owned()),
            (4, "runtime".to_owned()),
            (5, "runner_tokens".to_owned()),
            (6, "queue".to_owned())
        ]
    );
    assert_eq!(
        records[0].text("sha256").unwrap(),
        hex(INIT),
        "the record holds the hash of the file"
    );
    assert_eq!(
        records[1].text("sha256").unwrap(),
        hex(include_str!("../schema/0002_auth.sql"))
    );
    assert_eq!(
        records[2].text("sha256").unwrap(),
        hex(include_str!("../schema/0003_logs.sql"))
    );
    assert_eq!(
        records[3].text("sha256").unwrap(),
        hex(include_str!("../schema/0004_runtime.sql"))
    );
    assert_eq!(
        records[4].text("sha256").unwrap(),
        hex(include_str!("../schema/0005_runner_tokens.sql"))
    );
    for table in [
        "instance_password",
        "machine_clients",
        "web_sessions",
        "audit_log",
        "logs",
        "bots",
        "runner_tokens",
        "send_queue",
        "settings",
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
    assert_eq!(count(&db, "schema_migrations").await, 6);
    // A bot of 0.4 runs where every bot ran: here.
    assert_eq!(bot.text("runtime").unwrap(), "local");
    assert!(bot.opt_text("box").unwrap().is_none());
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
    for (version, file) in [
        (1, "0001_init.sql"),
        (2, "0002_auth.sql"),
        (3, "0003_logs.sql"),
    ] {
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
    // The next version after the last one this zuisd has.
    let sql = "INSERT INTO schema_migrations (version, name, sha256) \
               SELECT max(version) + 1, 'later', 'x' FROM schema_migrations";
    let why = refusal(&path, sql).await;
    assert!(
        why.contains("_later.sql") && why.contains("another version"),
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
    let bad = "INSERT INTO instance_password (only, hash, changed_at) \
               VALUES (1, CAST(x'ff' AS TEXT), 0)";
    db.batch(vec![Stmt::new(bad)]).await.expect("row");
    drop(db);
    let failed = open(&path).await.map(|_| ());
    assert!(matches!(failed, Err(DbError::Column(_))), "{failed:?}");
}

/// What 0.5 made: the first two files.
async fn make_05(path: &Path) {
    let db = SqliteDb::open(path).expect("open");
    let files = [
        Migration {
            version: 1,
            name: "init",
            sql: INIT,
        },
        Migration {
            version: 2,
            name: "auth",
            sql: include_str!("../schema/0002_auth.sql"),
        },
    ];
    assert_eq!(apply(&db, &files).await.expect("0.5"), vec![1, 2]);
}

fn is_uuid_v4(text: &str) -> bool {
    let parts: Vec<_> = text.split('-').collect();
    let lengths: Vec<_> = parts.iter().map(|p| p.len()).collect();
    lengths == [8, 4, 4, 4, 12]
        && text.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
        && !text.chars().any(|c| c.is_ascii_uppercase())
        && parts[2].starts_with('4')
        && "89ab".contains(&parts[3][..1])
}

#[tokio::test]
async fn a_new_database_and_a_0_5_one_each_get_their_own_epoch() {
    let dir = tempfile::tempdir().expect("dir");
    let new = dir.path().join("new.db");
    let old = dir.path().join("old.db");
    drop(open(&new).await.expect("new"));
    make_05(&old).await;
    let before = SqliteDb::open(&old).expect("open");
    let none = "SELECT name FROM sqlite_master WHERE name = 'logs_epoch'";
    assert!(rows(&before, none).await.is_empty(), "0.5 has no send log");
    drop(before);
    let upgraded = open(&old).await.expect("upgrade");
    let fresh = open(&new).await.expect("again");
    let epoch_of = |db: SqliteDb| async move {
        let rows = rows(&db, "SELECT epoch FROM logs_epoch").await;
        assert_eq!(rows.len(), 1);
        rows[0].text("epoch").unwrap().to_owned()
    };
    let (a, b) = (epoch_of(upgraded).await, epoch_of(fresh).await);
    assert!(is_uuid_v4(&a), "{a}");
    assert!(is_uuid_v4(&b), "{b}");
    assert_ne!(a, b);
    // Kept at the next open, and the table cannot hold a second row.
    let again = open(&old).await.expect("again");
    assert_eq!(zuis_store::logs::epoch(&again).await.unwrap(), a);
    let second = "INSERT INTO logs_epoch (only, epoch) VALUES (2, 'x')";
    assert!(again.batch(vec![Stmt::new(second)]).await.is_err());
}

#[tokio::test]
async fn the_state_of_a_row_is_not_checked_by_the_table() {
    let dir = tempfile::tempdir().expect("dir");
    let db = open(&dir.path().join("zuis.db")).await.expect("open");
    let row = zuis_store::logs::NewLog {
        ts: "2026-12-25T10:00:00.000000000Z".into(),
        via: "none".into(),
        actor: None,
        from_bot: None,
        bot: "ann".into(),
        text: "hi".into(),
        state: "from-the-future".into(),
        error: None,
        mode: None,
    };
    zuis_store::logs::insert(&db, &row).await.expect("no CHECK");
}

/// What 0.7 made: the first five files, with rows in the tables it had.
async fn make_07(path: &Path) {
    let db = SqliteDb::open(path).expect("open");
    let files = [
        ("init", INIT),
        ("auth", include_str!("../schema/0002_auth.sql")),
        ("logs", include_str!("../schema/0003_logs.sql")),
        ("runtime", include_str!("../schema/0004_runtime.sql")),
        (
            "runner_tokens",
            include_str!("../schema/0005_runner_tokens.sql"),
        ),
    ];
    let files: Vec<_> = (1..)
        .zip(files)
        .map(|(version, (name, sql))| Migration { version, name, sql })
        .collect();
    assert_eq!(apply(&db, &files).await.expect("0.7"), vec![1, 2, 3, 4, 5]);
    let bot = |name: &str, lifecycle: &str| {
        Stmt::new(
            "INSERT INTO bots (name, profile, home, provider, kind, engine, label, \
             expect_process, lifecycle, epoch, created_at) \
             VALUES (?, 'mine', '/h', 'terminal', 'claude-code', 'herdr', ?, 'claude', ?, 1, \
             '2026-01-01T00:00:00Z')",
        )
        .bind(name)
        .bind(name)
        .bind(lifecycle)
    };
    db.batch(vec![
        bot("ann", "started"),
        bot("bea", "stopped"),
        bot("cat", "created"),
        Stmt::new(
            "INSERT INTO profiles (name, kind, command) VALUES ('mine', 'claude-code', 'claude')",
        ),
        Stmt::new("INSERT INTO teams (id, name, position) VALUES ('t1', 'Core', 0)"),
        Stmt::new("INSERT INTO team_members (bot, team, position) VALUES ('ann', 't1', 0)"),
        Stmt::new(
            "INSERT INTO logs (ts, via, actor, from_bot, bot, text, state, error) VALUES \
             ('2026-01-01T00:00:00.000000000Z', 'none', NULL, NULL, 'ann', 'one', 'delivered', NULL), \
             ('2026-01-01T00:00:01.000000000Z', 'client-local', 'ci', 'bea', 'ann', 'two', \
              'failed', 'bot_working')",
        ),
    ])
    .await
    .expect("rows");
}

#[tokio::test]
async fn a_0_7_database_upgrades_with_its_log_as_it_was() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    make_07(&path).await;
    let old_columns =
        "SELECT id, ts, via, actor, from_bot, bot, text, state, error FROM logs ORDER BY id";
    let before = SqliteDb::open(&path).expect("open");
    let logs = rows(&before, old_columns).await;
    assert_eq!(logs.len(), 2);
    drop(before);
    let db = open(&path).await.expect("upgrade");
    assert_eq!(rows(&db, old_columns).await, logs);
    let new = "SELECT count(*) AS n FROM logs \
               WHERE mode IS NULL AND queue_id IS NULL AND queued_at IS NULL";
    assert_eq!(rows(&db, new).await[0].int("n").unwrap(), 2);
    let bots = rows(&db, "SELECT * FROM bots ORDER BY name").await;
    let got: Vec<_> = bots
        .iter()
        .map(|b| {
            (
                b.text("name").unwrap(),
                b.text("while_working").unwrap(),
                b.opt_int("can_steer").unwrap(),
                b.int("agent_seen").unwrap(),
                b.opt_text("started_at").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("ann", "queue", None, 1, None),
            ("bea", "queue", None, 0, None),
            ("cat", "queue", None, 0, None)
        ]
    );
    let profile = &rows(&db, "SELECT * FROM profiles").await[0];
    assert_eq!(profile.text("while_working").unwrap(), "queue");
    assert_eq!(count(&db, "team_members").await, 1);
    assert_eq!(count(&db, "send_queue").await, 0);
    assert_eq!(count(&db, "settings").await, 0);
}

/// What the database holds of the audit log: the table, its indexes and its
/// triggers, without what the upgrade is to change. A renamed table is stored
/// with its name in quotes.
async fn audit_schema(db: &SqliteDb) -> Vec<(String, String, String, String)> {
    let of = "SELECT type, name, tbl_name, sql FROM sqlite_master \
              WHERE tbl_name LIKE 'audit_log%' ORDER BY type, name";
    let text = |row: &zuis_store::Row, column| {
        let value = row.opt_text(column).expect("text");
        value.unwrap_or_default().to_owned()
    };
    rows(db, of)
        .await
        .iter()
        .map(|row| {
            let sql = text(row, "sql").replace(", 'runner'", "").replace('"', "");
            let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
            (
                text(row, "type"),
                text(row, "name"),
                text(row, "tbl_name"),
                sql,
            )
        })
        .collect()
}

// The audit log is made again for its new CHECK: nothing of it is lost, and no
// id is given twice.
#[tokio::test]
async fn a_0_7_audit_log_upgrades_with_its_rows_and_goes_on_numbering() {
    let add = |via: &str| {
        Stmt::new(
            "INSERT INTO audit_log (at, via, actor, action, target, size, outcome) \
             VALUES (7, ?, 'ci', 'POST /x', 'ann', 3, 'ok')",
        )
        .bind(via)
    };
    let all = "SELECT id, at, via, actor, action, target, size, outcome FROM audit_log ORDER BY id";
    // Rows left, and none left: the highest id given was 3 in both.
    for left in ["id < 3", "0"] {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("zuis.db");
        make_07(&path).await;
        let old = SqliteDb::open(&path).expect("open");
        let delete = Stmt::new(format!("DELETE FROM audit_log WHERE NOT ({left})"));
        old.batch(vec![add("none"), add("setup"), add("none"), delete])
            .await
            .expect("rows");
        let before = rows(&old, all).await;
        let was = audit_schema(&old).await;
        drop(old);
        let db = open(&path).await.expect("upgrade");
        assert_eq!(rows(&db, all).await, before, "{left}");
        // Only the CHECK differs, and nothing of the table that was made for
        // the copy is left.
        assert_eq!(audit_schema(&db).await, was, "{left}");
        db.batch(vec![add("runner")]).await.expect("runner");
        let newest = "SELECT max(id) AS n FROM audit_log";
        assert_eq!(rows(&db, newest).await[0].int("n").unwrap(), 4, "{left}");
        db.batch(vec![add("elsewhere")]).await.expect_err("unknown");
    }
}
