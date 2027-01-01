//! Storage for zuisd: a small database seam, SQLite behind it, and the schema
//! (@ref SERVER-2).

pub mod auth;
pub mod db;
pub mod logs;
pub mod queue;
pub mod schema;
pub mod settings;
pub mod sqlite;

use std::path::Path;

pub use db::{Db, DbError, Row, Stmt, Value};
pub use sqlite::SqliteDb;

use schema::Migration;

/// The schema files in order. A file that has been released is never edited:
/// its hash is recorded in each database, and a database whose record differs
/// is refused. A change is a new file at the end.
const SCHEMA: &[Migration] = &[
    Migration {
        version: 1,
        name: "init",
        sql: include_str!("../schema/0001_init.sql"),
    },
    Migration {
        version: 2,
        name: "auth",
        sql: include_str!("../schema/0002_auth.sql"),
    },
    Migration {
        version: 3,
        name: "logs",
        sql: include_str!("../schema/0003_logs.sql"),
    },
    Migration {
        version: 4,
        name: "runtime",
        sql: include_str!("../schema/0004_runtime.sql"),
    },
    Migration {
        version: 5,
        name: "runner_tokens",
        sql: include_str!("../schema/0005_runner_tokens.sql"),
    },
    Migration {
        version: 6,
        name: "queue",
        sql: include_str!("../schema/0006_queue.sql"),
    },
];

/// Opens the database of zuisd, making it if it is not there.
pub async fn open(path: &Path) -> Result<SqliteDb, DbError> {
    let db = SqliteDb::open(path)?;
    schema::apply(&db, SCHEMA).await?;
    auth::check(&db).await?;
    Ok(db)
}
