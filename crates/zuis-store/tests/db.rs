use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use zuis_store::schema::{Migration, apply};
use zuis_store::{Db, DbError, SqliteDb, Stmt, Value, open};

fn temp() -> tempfile::TempDir {
    tempfile::tempdir().expect("dir")
}

fn insert(name: &str) -> Stmt {
    Stmt::new("INSERT INTO t (v) VALUES (?)").bind(name)
}

async fn count(db: &SqliteDb) -> i64 {
    let rows = db.query(Stmt::new("SELECT count(*) AS n FROM t")).await;
    rows.expect("count")[0].int("n").expect("int")
}

#[tokio::test]
async fn a_batch_applies_all_of_it_or_nothing() {
    let dir = temp();
    let db = SqliteDb::open(&dir.path().join("t.db")).expect("open");
    let table = Stmt::new("CREATE TABLE t (v TEXT UNIQUE) STRICT");
    db.batch(vec![table]).await.expect("table");
    let failed = db.batch(vec![insert("a"), insert("b"), insert("a")]).await;
    assert!(matches!(failed, Err(DbError::Constraint(_))), "{failed:?}");
    assert_eq!(count(&db).await, 0);
    db.batch(vec![insert("a"), insert("b")])
        .await
        .expect("batch");
    assert_eq!(count(&db).await, 2);
    assert!(db.query(insert("c")).await.is_err(), "a query only reads");
}

#[tokio::test]
async fn the_files_are_for_the_owner_only() {
    let dir = temp();
    let path = dir.path().join("t.db");
    std::fs::write(&path, "").expect("file");
    let loose = std::fs::Permissions::from_mode(0o644);
    std::fs::set_permissions(&path, loose).expect("chmod");
    let _db = open(&path).await.expect("open");
    for suffix in ["", "-wal", "-shm"] {
        let file = format!("{}{suffix}", path.display());
        let mode = std::fs::metadata(&file).expect(&file).permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{file}");
    }
}

/// What `open` says about a database after `sql` ran on it.
async fn refused(path: &Path, sql: &str) -> String {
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
async fn a_database_of_another_schema_is_refused() {
    let dir = temp();
    let ours = |name: &str| {
        let path = dir.path().join(name);
        async move {
            open(&path).await.expect("first");
            open(&path).await.expect("again");
            path
        }
    };
    let why = refused(
        &ours("changed").await,
        "UPDATE schema_migrations SET sha256 = 'x'",
    )
    .await;
    assert!(why.contains("differs"), "{why}");
    let why = refused(
        &ours("newer").await,
        "INSERT INTO schema_migrations (version, name, sha256) \
         SELECT max(version) + 1, 'more', 'x' FROM schema_migrations",
    )
    .await;
    assert!(why.contains("another version"), "{why}");
    let other = dir.path().join("other");
    let why = refused(&other, "CREATE TABLE theirs (v TEXT)").await;
    assert!(why.contains("something else"), "{why}");
    let db = SqliteDb::open(&other).expect("open");
    let bots = "SELECT name FROM sqlite_master WHERE name = 'bots'";
    assert!(db.query(Stmt::new(bots)).await.expect("query").is_empty());

    let garbage = dir.path().join("garbage");
    std::fs::write(
        &garbage,
        "not a database, but long enough to look".repeat(9),
    )
    .expect("write");
    let failed = open(&garbage).await.map(|_| ());
    assert!(matches!(failed, Err(DbError::Corrupt(_))), "{failed:?}");
}

#[tokio::test]
async fn a_schema_file_applies_whole_or_not_at_all() {
    let dir = temp();
    let db = SqliteDb::open(&dir.path().join("t.db")).expect("open");
    let broken = [Migration {
        version: 1,
        name: "x",
        sql: "CREATE TABLE a (v TEXT);\nCREATE TABLE a (v TEXT);\n",
    }];
    assert!(apply(&db, &broken).await.is_err());
    let tables = Stmt::new("SELECT name FROM sqlite_master WHERE name = 'a'");
    assert!(db.query(tables).await.expect("query").is_empty());
}

#[tokio::test]
async fn values_keep_their_type() {
    let dir = temp();
    let db = SqliteDb::open(&dir.path().join("t.db")).expect("open");
    for value in [
        Value::Null,
        Value::Int(i64::MIN),
        Value::Text("สวัสดี".into()),
    ] {
        let stmt = Stmt::new("SELECT ? AS v").bind(value.clone());
        let rows = db.query(stmt).await.expect("query");
        assert_eq!(rows[0].get("v").expect("v"), &value);
    }
}
