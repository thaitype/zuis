//! The four auth tables (@ref SERVER-2, @ref SERVER-5, @ref SERVER-8). Storage only: nothing here
//! decides who may do what.
//!
//! A client's secret and a session's cookie value come in as the secret and
//! go to disk as their sha256, so no caller can store one in the clear. The
//! password comes in as an argon2id hash made by the caller. Times are Unix
//! seconds, given by the caller. No function changes or removes a row of
//! `audit_log`.

use sha2::{Digest, Sha256};

use crate::db::{Db, DbError, Row, Stmt};

/// The sha256 of `secret`, as 64 lower-case hex digits.
pub fn sha256_hex(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Reads every row of the tables that zuisd loads at start, so that a row that
/// cannot be read stops zuisd there and not at the first request. The audit
/// log is read when asked for.
pub async fn check(db: &dyn Db) -> Result<(), DbError> {
    password_hash(db).await?;
    clients(db).await?;
    sessions(db).await?;
    Ok(())
}

fn one(rows: Vec<Row>) -> Option<Row> {
    rows.into_iter().next()
}

/// Whether a statement with `RETURNING` changed a row.
async fn changed(db: &dyn Db, stmt: Stmt) -> Result<bool, DbError> {
    let mut out = db.batch(vec![stmt]).await?;
    Ok(out.pop().is_some_and(|rows| !rows.is_empty()))
}

// ---- the instance password ----

/// The stored argon2id hash, if a password is set.
pub async fn password_hash(db: &dyn Db) -> Result<Option<String>, DbError> {
    let rows = db
        .query(Stmt::new("SELECT hash FROM instance_password"))
        .await?;
    one(rows)
        .map(|row| row.text("hash").map(str::to_owned))
        .transpose()
}

/// Sets the password, replacing the one there is. `hash` must be an argon2id
/// hash in PHC form: the clear password is refused.
pub async fn set_password(db: &dyn Db, hash: &str, now: i64) -> Result<(), DbError> {
    if !hash.starts_with("$argon2id$") {
        return Err(DbError::Other("the password hash is not argon2id".into()));
    }
    let stmt = Stmt::new(
        "INSERT INTO instance_password (only, hash, changed_at) VALUES (1, ?, ?) \
         ON CONFLICT (only) DO UPDATE SET hash = excluded.hash, changed_at = excluded.changed_at",
    )
    .bind(hash)
    .bind(now);
    db.batch(vec![stmt]).await.map(drop)
}

/// Sets the password only when none is set, in one statement, and says whether
/// it did. Two callers that both saw no password cannot both win.
pub async fn set_first_password(db: &dyn Db, hash: &str, now: i64) -> Result<bool, DbError> {
    if !hash.starts_with("$argon2id$") {
        return Err(DbError::Other("the password hash is not argon2id".into()));
    }
    let stmt = Stmt::new(
        "INSERT INTO instance_password (only, hash, changed_at) VALUES (1, ?, ?) \
         ON CONFLICT (only) DO NOTHING RETURNING only",
    )
    .bind(hash)
    .bind(now);
    let rows = db.batch(vec![stmt]).await?;
    Ok(rows.first().is_some_and(|r| !r.is_empty()))
}

// ---- machine clients ----

/// A machine client. Its secret is not here: only its sha256 is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    /// The name the user chose. It is the client's id everywhere.
    pub name: String,
    pub generation: i64,
    pub disabled: bool,
    pub created_at: i64,
}

fn client_of(row: &Row) -> Result<Client, DbError> {
    Ok(Client {
        name: row.text("name")?.to_owned(),
        generation: row.int("generation")?,
        disabled: row.int("disabled")? != 0,
        created_at: row.int("created_at")?,
    })
}

const CLIENT: &str = "SELECT name, generation, disabled, created_at FROM machine_clients";

/// Adds an enabled client at generation 1. A taken name, or one that is not
/// `[a-z][a-z0-9-]{0,31}`, is [`DbError::Constraint`].
pub async fn add_client(db: &dyn Db, name: &str, secret: &str, now: i64) -> Result<(), DbError> {
    let stmt = Stmt::new(
        "INSERT INTO machine_clients (name, secret_sha256, generation, disabled, created_at) \
         VALUES (?, ?, 1, 0, ?)",
    )
    .bind(name)
    .bind(sha256_hex(secret))
    .bind(now);
    db.batch(vec![stmt]).await.map(drop)
}

pub async fn client(db: &dyn Db, name: &str) -> Result<Option<Client>, DbError> {
    let rows = db
        .query(Stmt::new(format!("{CLIENT} WHERE name = ?")).bind(name))
        .await?;
    one(rows).map(|row| client_of(&row)).transpose()
}

/// Every client, the oldest first.
pub async fn clients(db: &dyn Db) -> Result<Vec<Client>, DbError> {
    let rows = db
        .query(Stmt::new(format!("{CLIENT} ORDER BY created_at, name")))
        .await?;
    rows.iter().map(client_of).collect()
}

/// The client `name` when `secret` is its secret, disabled or not. A secret
/// that does not match is `None`, the same as an unknown name.
pub async fn client_with_secret(
    db: &dyn Db,
    name: &str,
    secret: &str,
) -> Result<Option<Client>, DbError> {
    let stmt = Stmt::new(format!("{CLIENT} WHERE name = ? AND secret_sha256 = ?"))
        .bind(name)
        .bind(sha256_hex(secret));
    one(db.query(stmt).await?)
        .map(|row| client_of(&row))
        .transpose()
}

/// Replaces the secret and adds 1 to the generation, which is returned.
/// `None` if there is no such client.
pub async fn rotate_client(db: &dyn Db, name: &str, secret: &str) -> Result<Option<i64>, DbError> {
    let stmt = Stmt::new(
        "UPDATE machine_clients SET secret_sha256 = ?, generation = generation + 1 \
         WHERE name = ? RETURNING generation",
    )
    .bind(sha256_hex(secret))
    .bind(name);
    let mut out = db.batch(vec![stmt]).await?;
    let rows = out.pop().unwrap_or_default();
    one(rows).map(|row| row.int("generation")).transpose()
}

/// Disables or enables a client. A client is never deleted. `false` if there
/// is no such client.
pub async fn set_client_disabled(db: &dyn Db, name: &str, disabled: bool) -> Result<bool, DbError> {
    let stmt = Stmt::new("UPDATE machine_clients SET disabled = ? WHERE name = ? RETURNING name")
        .bind(i64::from(disabled))
        .bind(name);
    changed(db, stmt).await
}

// ---- web sessions ----

/// A browser session. The cookie value is not here: only its sha256 is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub csrf: String,
    /// `web-password` or `web-oidc`.
    pub via: String,
    pub actor: Option<String>,
    pub created_at: i64,
    pub last_used_at: i64,
}

fn session_of(row: &Row) -> Result<Session, DbError> {
    Ok(Session {
        csrf: row.text("csrf")?.to_owned(),
        via: row.text("via")?.to_owned(),
        actor: row.opt_text("actor")?.map(str::to_owned),
        created_at: row.int("created_at")?,
        last_used_at: row.int("last_used_at")?,
    })
}

const SESSION: &str = "SELECT csrf, via, actor, created_at, last_used_at FROM web_sessions";

/// Stores a new session, last used now.
pub async fn add_session(
    db: &dyn Db,
    cookie: &str,
    csrf: &str,
    via: &str,
    actor: Option<&str>,
    now: i64,
) -> Result<(), DbError> {
    let stmt = Stmt::new(
        "INSERT INTO web_sessions (cookie_sha256, csrf, via, actor, created_at, last_used_at) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(sha256_hex(cookie))
    .bind(csrf)
    .bind(via)
    .bind(actor)
    .bind(now)
    .bind(now);
    db.batch(vec![stmt]).await.map(drop)
}

pub async fn session(db: &dyn Db, cookie: &str) -> Result<Option<Session>, DbError> {
    let stmt = Stmt::new(format!("{SESSION} WHERE cookie_sha256 = ?")).bind(sha256_hex(cookie));
    one(db.query(stmt).await?)
        .map(|row| session_of(&row))
        .transpose()
}

/// Every session.
pub async fn sessions(db: &dyn Db) -> Result<Vec<Session>, DbError> {
    let rows = db
        .query(Stmt::new(format!(
            "{SESSION} ORDER BY created_at, cookie_sha256"
        )))
        .await?;
    rows.iter().map(session_of).collect()
}

/// Sets the time of last use. `false` if there is no such session.
pub async fn touch_session(db: &dyn Db, cookie: &str, now: i64) -> Result<bool, DbError> {
    let stmt = Stmt::new(
        "UPDATE web_sessions SET last_used_at = ? WHERE cookie_sha256 = ? RETURNING csrf",
    )
    .bind(now)
    .bind(sha256_hex(cookie));
    changed(db, stmt).await
}

/// Ends one session. `false` if there is no such session.
pub async fn end_session(db: &dyn Db, cookie: &str) -> Result<bool, DbError> {
    let stmt = Stmt::new("DELETE FROM web_sessions WHERE cookie_sha256 = ? RETURNING csrf")
        .bind(sha256_hex(cookie));
    changed(db, stmt).await
}

/// Ends every session but `keep`, if given. Returns how many it ended.
pub async fn end_sessions_except(db: &dyn Db, keep: Option<&str>) -> Result<usize, DbError> {
    let stmt = Stmt::new("DELETE FROM web_sessions WHERE cookie_sha256 IS NOT ? RETURNING csrf")
        .bind(keep.map(sha256_hex));
    let mut out = db.batch(vec![stmt]).await?;
    Ok(out.pop().map_or(0, |rows| rows.len()))
}

/// Ends the sessions that began before `began_before` or were last used
/// before `used_before`. Returns how many it ended.
pub async fn end_old_sessions(
    db: &dyn Db,
    began_before: i64,
    used_before: i64,
) -> Result<usize, DbError> {
    let stmt = Stmt::new(
        "DELETE FROM web_sessions WHERE created_at < ? OR last_used_at < ? RETURNING csrf",
    )
    .bind(began_before)
    .bind(used_before);
    let mut out = db.batch(vec![stmt]).await?;
    Ok(out.pop().map_or(0, |rows| rows.len()))
}

// ---- the audit log ----

/// One row of the log. Never holds message text or keys: the caller writes the
/// action, the bot and a size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audit {
    pub at: i64,
    /// `web-password`, `web-oidc`, `client-local`, `client-oidc`, `setup` or
    /// `none` (auth is off).
    pub via: String,
    pub actor: Option<String>,
    pub action: String,
    pub target: Option<String>,
    /// Bytes of the message or keys; `None` for any other action.
    pub size: Option<i64>,
    pub outcome: String,
}

/// Adds a row to the end of the log.
pub async fn audit_append(db: &dyn Db, entry: &Audit) -> Result<(), DbError> {
    let stmt = Stmt::new(
        "INSERT INTO audit_log (at, via, actor, action, target, size, outcome) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(entry.at)
    .bind(entry.via.as_str())
    .bind(entry.actor.as_deref())
    .bind(entry.action.as_str())
    .bind(entry.target.as_deref())
    .bind(entry.size)
    .bind(entry.outcome.as_str());
    db.batch(vec![stmt]).await.map(drop)
}

/// The newest `limit` rows, newest first.
pub async fn audit_newest(db: &dyn Db, limit: u32) -> Result<Vec<Audit>, DbError> {
    let stmt = Stmt::new(
        "SELECT at, via, actor, action, target, size, outcome FROM audit_log ORDER BY id DESC LIMIT ?",
    )
    .bind(i64::from(limit));
    let rows = db.query(stmt).await?;
    rows.iter()
        .map(|row| {
            Ok(Audit {
                at: row.int("at")?,
                via: row.text("via")?.to_owned(),
                actor: row.opt_text("actor")?.map(str::to_owned),
                action: row.text("action")?.to_owned(),
                target: row.opt_text("target")?.map(str::to_owned),
                size: row.opt_int("size")?,
                outcome: row.text("outcome")?.to_owned(),
            })
        })
        .collect()
}
