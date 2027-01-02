//! The settings of zuisd (@ref SERVER-11): one row per setting, by name.
//! Storage only: what a name means, and its default, is the caller's.

use std::collections::BTreeMap;

use crate::db::{Db, DbError, Stmt};

/// Every setting that was written.
pub async fn read(db: &dyn Db) -> Result<BTreeMap<String, String>, DbError> {
    let rows = db
        .query(Stmt::new("SELECT name, value FROM settings"))
        .await?;
    rows.iter()
        .map(|row| Ok((row.text("name")?.to_owned(), row.text("value")?.to_owned())))
        .collect()
}

/// Writes these settings, all or none. One that is not named keeps its value.
pub async fn write(db: &dyn Db, settings: &[(&str, &str)]) -> Result<(), DbError> {
    let stmts = settings
        .iter()
        .map(|&(name, value)| {
            Stmt::new(
                "INSERT INTO settings (name, value) VALUES (?, ?) \
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            )
            .bind(name)
            .bind(value)
        })
        .collect();
    db.batch(stmts).await?;
    Ok(())
}
