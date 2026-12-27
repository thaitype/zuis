//! Runs numbered schema files, each once, and refuses a file that holds
//! anything else (@ref SERVER-2). It needs only [`Db`].
//!
//! The runner splits a file on lines that end with `;`. So a file has one
//! statement per such block, and no triggers, transaction statements or
//! `PRAGMA`: connection settings belong to the backend.

use sha2::{Digest, Sha256};

use crate::db::{Db, DbError, Stmt};

/// One `NNNN_name.sql` file, embedded with `include_str!`.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

impl Migration {
    fn file(&self) -> String {
        file_name(self.version.into(), self.name)
    }

    fn sha256(&self) -> String {
        Sha256::digest(self.sql.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn statements(&self) -> Result<Vec<String>, DbError> {
        let refused = |why: &str| DbError::Other(format!("{}: {why}", self.file()));
        let mut chunks = vec![String::new()];
        for line in self.sql.split_inclusive('\n') {
            if let Some(chunk) = chunks.last_mut() {
                chunk.push_str(line);
            }
            if line.trim_end().ends_with(';') {
                chunks.push(String::new());
            }
        }
        let mut statements = Vec::new();
        for chunk in chunks {
            let code = code_of(&chunk);
            let code = code.trim();
            if code.is_empty() {
                continue;
            }
            if code.find(';') != Some(code.len() - 1) {
                return Err(refused(
                    "each statement must end its own line with `;` \
                     (a comment after the `;` on that line is not allowed)",
                ));
            }
            // A trigger needs no rule of its own: its body puts a second `;`
            // on the line, or leaves `END;` as the next statement.
            let first = code
                .split(|c: char| !c.is_ascii_alphabetic())
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            if [
                "BEGIN",
                "COMMIT",
                "END",
                "ROLLBACK",
                "SAVEPOINT",
                "RELEASE",
                "PRAGMA",
            ]
            .contains(&first.as_str())
            {
                return Err(refused(&format!("{first} is not allowed")));
            }
            statements.push(chunk);
        }
        Ok(statements)
    }
}

fn file_name(version: i64, name: &str) -> String {
    format!("{version:04}_{name}.sql")
}

/// `sql` without its comments, and with the inside of every quoted string or
/// name removed.
fn code_of(sql: &str) -> String {
    let mut out = String::new();
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '-' if chars.peek() == Some(&'-') => while chars.next_if(|&c| c != '\n').is_some() {},
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            '\'' | '"' | '`' | '[' => {
                let close = if c == '[' { ']' } else { c };
                chars.by_ref().find(|&c| c == close);
                out.push(c);
                out.push(close);
            }
            _ => out.push(c),
        }
    }
    out
}

/// The set is numbered 1, 2, 3 … and every file follows the rules.
fn check_set(set: &[Migration]) -> Result<(), DbError> {
    for (expected, migration) in (1..).zip(set) {
        if migration.version != expected {
            return Err(DbError::Other(format!(
                "{}: expected version {expected} here",
                migration.file()
            )));
        }
        migration.statements()?;
    }
    Ok(())
}

/// The files of `set` that the database has not applied. Only reads.
///
/// Fails if the database records a file that was changed since or one that
/// `set` does not have, or has tables and records none.
pub async fn pending<'a>(db: &dyn Db, set: &'a [Migration]) -> Result<Vec<&'a Migration>, DbError> {
    check_set(set)?;
    let exists = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'";
    if db.query(Stmt::new(exists)).await?.is_empty() {
        let any = "SELECT name FROM sqlite_master LIMIT 1";
        if !db.query(Stmt::new(any)).await?.is_empty() {
            return Err(DbError::Schema("it holds tables of something else".into()));
        }
        return Ok(set.iter().collect());
    }
    let records = "SELECT version, name, sha256 FROM schema_migrations ORDER BY version";
    let records = db.query(Stmt::new(records)).await?;
    for (expected, record) in (1..).zip(&records) {
        let version = record.int("version")?;
        if version != expected {
            return Err(DbError::Schema(format!(
                "schema_migrations has no record of version {expected}"
            )));
        }
        match set.get(expected as usize - 1) {
            None => {
                return Err(DbError::Schema(format!(
                    "{} is from another version of zuisd",
                    file_name(version, record.text("name")?)
                )));
            }
            Some(known) if known.sha256() != record.text("sha256")? => {
                return Err(DbError::Schema(format!(
                    "{} differs from the one in this zuisd",
                    known.file()
                )));
            }
            Some(_) => {}
        }
    }
    Ok(set.iter().skip(records.len()).collect())
}

/// Apply what [`pending`] reports, in order, and return those versions. Each
/// file and its record are one batch, so a file applies fully or not at all.
pub async fn apply(db: &dyn Db, set: &[Migration]) -> Result<Vec<u32>, DbError> {
    let todo = pending(db, set).await?;
    if todo.is_empty() {
        return Ok(Vec::new());
    }
    db.batch(vec![Stmt::new(
        "CREATE TABLE IF NOT EXISTS schema_migrations \
         (version INTEGER PRIMARY KEY, name TEXT, sha256 TEXT, applied_at TEXT)",
    )])
    .await?;
    let mut applied = Vec::new();
    for migration in todo {
        // The record goes first: a second runner fails on its primary key
        // before it touches the schema.
        let record = Stmt::new(
            "INSERT INTO schema_migrations (version, name, sha256, applied_at) \
             VALUES (?, ?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        )
        .bind(i64::from(migration.version))
        .bind(migration.name)
        .bind(migration.sha256());
        let mut batch = vec![record];
        batch.extend(migration.statements()?.into_iter().map(Stmt::new));
        db.batch(batch).await?;
        applied.push(migration.version);
    }
    Ok(applied)
}
