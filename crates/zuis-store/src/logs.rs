//! The send log (@ref SERVER-6): `logs` and its epoch. Storage only. Nothing here
//! changes or removes a row of `logs`. Rows are added by [`insert`], and by the
//! queue for a message that leaves it (`crate::queue`); what they write is
//! said here.

use crate::db::{Db, DbError, Row, Stmt, Value};
use crate::queue::{COLUMNS, Queued, queued};

/// What every new row is given.
const WRITTEN: &str = "ts, via, actor, from_bot, bot, text, state, error";

/// One row to add. `ts` is given by the caller: RFC 3339 in UTC with nine
/// decimals, so that text order is time order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLog {
    pub ts: String,
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub bot: String,
    pub text: String,
    pub state: String,
    pub error: Option<String>,
    /// How it was sent: set for every message of 0.8.
    pub mode: Option<String>,
}

/// One row as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRow {
    pub id: i64,
    pub ts: String,
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub bot: String,
    pub text: String,
    pub state: String,
    pub error: Option<String>,
    /// These three are set for a message that waited in the queue.
    pub mode: Option<String>,
    pub queue_id: Option<i64>,
    pub queued_at: Option<String>,
}

/// A kind of sender (@ref SERVER-6), told by `from_bot` and `via`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    Person,
    Program,
    Bot,
}

/// Which way a page reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Rows with an id above this, the oldest first.
    After(i64),
    /// The newest rows with an id below this.
    Before(i64),
    /// The newest rows.
    Latest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogQuery {
    pub direction: Direction,
    pub limit: u32,
    pub bot: Option<String>,
    pub from_bot: Option<String>,
    pub state: Option<String>,
    /// Empty: any sender.
    pub senders: Vec<Sender>,
    pub q: Option<String>,
    /// Already in the form of `ts`.
    pub since: Option<String>,
    pub until: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogPage {
    /// Ascending by id.
    pub rows: Vec<LogRow>,
    pub has_more: bool,
    /// The id to pass as `after` for what comes after this page.
    pub next: i64,
}

/// Adds a row. A single transaction on the single writer, so the order of
/// `id` is the order in which rows become readable.
pub async fn insert(db: &dyn Db, row: &NewLog) -> Result<(), DbError> {
    let stmt = Stmt::new(format!(
        "INSERT INTO logs ({WRITTEN}, mode) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"
    ))
    .bind(row.ts.as_str())
    .bind(row.via.as_str())
    .bind(row.actor.clone())
    .bind(row.from_bot.clone())
    .bind(row.bot.as_str())
    .bind(row.text.as_str())
    .bind(row.state.as_str())
    .bind(row.error.clone())
    .bind(row.mode.clone());
    db.batch(vec![stmt]).await?;
    Ok(())
}

/// The statement that adds a row for each message of `send_queue` that `filter`
/// picks, oldest first. `filter` is a fixed text of the queue, `args` are its
/// parameters.
pub(crate) fn insert_from_queue(
    ts: &str,
    state: &str,
    error: Option<&str>,
    filter: &str,
    args: Vec<Value>,
) -> Stmt {
    let mut stmt = Stmt::new(format!(
        "INSERT INTO logs ({WRITTEN}, mode, queue_id, queued_at) \
         SELECT ?, via, actor, from_bot, bot, text, ?, ?, mode, id, queued_at \
         FROM send_queue WHERE {filter} ORDER BY id"
    ))
    .bind(ts)
    .bind(state)
    .bind(error);
    stmt.args.extend(args);
    stmt
}

/// The epoch: the random id of this log.
pub async fn epoch(db: &dyn Db) -> Result<String, DbError> {
    let rows = db.query(Stmt::new("SELECT epoch FROM logs_epoch")).await?;
    match rows.first() {
        Some(row) => Ok(row.text("epoch")?.to_owned()),
        None => Err(DbError::Schema("logs_epoch has no row".into())),
    }
}

/// The size of the database file as SQLite counts it.
pub async fn db_size(db: &dyn Db) -> Result<u64, DbError> {
    let rows = db
        .query(Stmt::new(
            "SELECT page_count * page_size AS size \
             FROM pragma_page_count(), pragma_page_size()",
        ))
        .await?;
    let size = rows
        .first()
        .ok_or_else(|| DbError::Other("no page count".into()))?
        .int("size")?;
    Ok(u64::try_from(size).unwrap_or(0))
}

fn row_of(row: &Row) -> Result<LogRow, DbError> {
    Ok(LogRow {
        id: row.int("id")?,
        ts: row.text("ts")?.to_owned(),
        via: row.text("via")?.to_owned(),
        actor: row.opt_text("actor")?.map(str::to_owned),
        from_bot: row.opt_text("from_bot")?.map(str::to_owned),
        bot: row.text("bot")?.to_owned(),
        text: row.text("text")?.to_owned(),
        state: row.text("state")?.to_owned(),
        error: row.opt_text("error")?.map(str::to_owned),
        mode: row.opt_text("mode")?.map(str::to_owned),
        queue_id: row.opt_int("queue_id")?,
        queued_at: row.opt_text("queued_at")?.map(str::to_owned),
    })
}

/// The condition for the kinds of sender, joined by OR.
fn senders_clause(senders: &[Sender]) -> Option<String> {
    if senders.is_empty() {
        return None;
    }
    let parts: Vec<&str> = senders
        .iter()
        .map(|s| match s {
            Sender::Bot => "from_bot IS NOT NULL",
            Sender::Person => "(from_bot IS NULL AND via IN ('web-password', 'web-oidc', 'none'))",
            Sender::Program => "(from_bot IS NULL AND via IN ('client-local', 'client-oidc'))",
        })
        .collect();
    Some(format!("({})", parts.join(" OR ")))
}

/// The conditions of a query on the columns that the send log and the queue
/// share. `time` is the column that `since` and `until` are about.
fn filters(query: &LogQuery, time: &str) -> (Vec<String>, Vec<Value>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut args: Vec<Value> = Vec::new();
    let mut eq = |column: &str, value: &Option<String>| {
        if let Some(value) = value {
            clauses.push(format!("{column} = ?"));
            args.push(value.as_str().into());
        }
    };
    eq("bot", &query.bot);
    eq("from_bot", &query.from_bot);
    if let Some(clause) = senders_clause(&query.senders) {
        clauses.push(clause);
    }
    if let Some(q) = &query.q {
        clauses.push("instr(lower(text), lower(?)) > 0".into());
        args.push(q.as_str().into());
    }
    if let Some(since) = &query.since {
        clauses.push(format!("{time} >= ?"));
        args.push(since.as_str().into());
    }
    if let Some(until) = &query.until {
        clauses.push(format!("{time} < ?"));
        args.push(until.as_str().into());
    }
    (clauses, args)
}

/// The waiting messages that the filters of `query` match, the oldest first, at
/// most its limit. Where the page of the log is read from does not apply to
/// them, and a state other than `queued` matches none.
pub async fn waiting(db: &dyn Db, query: &LogQuery) -> Result<Vec<Queued>, DbError> {
    if query
        .state
        .as_deref()
        .is_some_and(|state| state != "queued")
    {
        return Ok(Vec::new());
    }
    let (mut clauses, args) = filters(query, "queued_at");
    clauses.push("state = 'waiting'".into());
    let mut stmt = Stmt::new(format!(
        "SELECT {COLUMNS} FROM send_queue WHERE {} ORDER BY id LIMIT ?",
        clauses.join(" AND ")
    ));
    stmt.args = args;
    let rows = db.query(stmt.bind(i64::from(query.limit))).await?;
    rows.iter().map(queued).collect()
}

/// One page. The filters are joined with AND. `q` matches ASCII letters in
/// either case (`lower` and `instr` of SQLite fold ASCII only).
pub async fn page(db: &dyn Db, query: &LogQuery) -> Result<LogPage, DbError> {
    // Read before the rows: rows are only added, so an empty page can move
    // its cursor to here without skipping a row that would match.
    let newest = db
        .query(Stmt::new("SELECT COALESCE(MAX(id), 0) AS id FROM logs"))
        .await?
        .first()
        .map_or(Ok(0), |r| r.int("id"))?;

    let (mut clauses, mut args) = filters(query, "ts");
    if let Some(state) = &query.state {
        clauses.push("state = ?".into());
        args.push(state.as_str().into());
    }
    let (order, ascending) = match query.direction {
        Direction::After(id) => {
            clauses.push("id > ?".into());
            args.push(id.into());
            ("ASC", true)
        }
        Direction::Before(id) => {
            clauses.push("id < ?".into());
            args.push(id.into());
            ("DESC", false)
        }
        Direction::Latest => ("DESC", false),
    };
    let wanted = i64::from(query.limit);
    let filter = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT id, {WRITTEN}, mode, queue_id, queued_at FROM logs \
         {filter} ORDER BY id {order} LIMIT ?"
    );
    let mut stmt = Stmt::new(sql);
    stmt.args = args;
    // One more than asked, to know whether there is more.
    let stmt = stmt.bind(wanted + 1);
    let mut rows = db
        .query(stmt)
        .await?
        .iter()
        .map(row_of)
        .collect::<Result<Vec<_>, _>>()?;
    let has_more = rows.len() as i64 > wanted;
    rows.truncate(wanted as usize);
    if !ascending {
        rows.reverse();
    }
    let next = match (rows.last(), query.direction) {
        (Some(last), _) => last.id,
        (None, Direction::After(id)) => id.max(newest),
        (None, Direction::Latest) => newest,
        (None, Direction::Before(id)) => (id - 1).max(0),
    };
    Ok(LogPage {
        rows,
        has_more,
        next,
    })
}
