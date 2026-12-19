//! Storage for zuisd: a small database seam, SQLite behind it, and the schema
//! (SERVER-2).

pub mod db;
pub mod schema;
pub mod sqlite;

use std::path::Path;

pub use db::{Db, DbError, Row, Stmt, Value};
pub use sqlite::SqliteDb;

use schema::Migration;

/// Edited in place until zuis is launched: a database made by another edit of
/// it is refused.
const SCHEMA: &[Migration] = &[Migration {
    version: 1,
    name: "init",
    sql: include_str!("../schema/0001_init.sql"),
}];

/// Opens the database of zuisd, making it if it is not there.
pub async fn open(path: &Path) -> Result<SqliteDb, DbError> {
    let db = SqliteDb::open(path)?;
    schema::apply(&db, SCHEMA).await?;
    Ok(db)
}
