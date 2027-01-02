//! The queue (@ref CORE-14): `send_queue`, one row per message that waits or is
//! being typed. Storage only: nothing here decides when a message is typed.
//!
//! A message leaves the queue in the same transaction that writes its row in
//! `logs`, so it is always in exactly one of the two. A call on a message that
//! is not in the state it needs changes nothing and answers `false` or `None`.
//! Times are in the form of [`crate::logs::NewLog::ts`], given by the caller.

use std::collections::BTreeMap;

use crate::db::{Db, DbError, Row, Stmt, Value};
use crate::logs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Queue,
    Steer,
    Now,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Queue => "queue",
            Mode::Steer => "steer",
            Mode::Now => "now",
        }
    }

    fn parse(text: &str) -> Result<Self, DbError> {
        match text {
            "queue" => Ok(Mode::Queue),
            "steer" => Ok(Mode::Steer),
            "now" => Ok(Mode::Now),
            other => Err(DbError::Column(format!("mode: unknown {other:?}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Sending,
}

/// What became of a message that was being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    Uncertain,
    /// With the error code.
    Failed(String),
}

/// Why a waiting message was never typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Deleted,
    BotStopped,
    BotRemoved,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Deleted => "deleted",
            Reason::BotStopped => "bot_stopped",
            Reason::BotRemoved => "bot_removed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    pub bot: String,
    /// After cleaning, without the sender tag.
    pub text: String,
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub mode: Mode,
    pub queued_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    /// Never used again, also after the message has left.
    pub id: i64,
    pub bot: String,
    pub text: String,
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub mode: Mode,
    pub state: State,
    pub queued_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Added {
    pub id: i64,
    /// 1 is next. A message being typed does not count.
    pub position: i64,
}

pub(crate) const COLUMNS: &str = "id, bot, text, via, actor, from_bot, mode, state, queued_at";

pub(crate) fn queued(row: &Row) -> Result<Queued, DbError> {
    let optional = |column| Ok::<_, DbError>(row.opt_text(column)?.map(str::to_owned));
    Ok(Queued {
        id: row.int("id")?,
        bot: row.text("bot")?.to_owned(),
        text: row.text("text")?.to_owned(),
        via: row.text("via")?.to_owned(),
        actor: optional("actor")?,
        from_bot: optional("from_bot")?,
        mode: Mode::parse(row.text("mode")?)?,
        state: match row.text("state")? {
            "waiting" => State::Waiting,
            "sending" => State::Sending,
            other => return Err(DbError::Column(format!("state: unknown {other:?}"))),
        },
        queued_at: row.text("queued_at")?.to_owned(),
    })
}

/// The first row of the last statement of a batch.
fn first(out: Vec<Vec<Row>>) -> Option<Row> {
    out.into_iter().next_back()?.into_iter().next()
}

/// Adds a message. Its mode says where: a `now` message goes before the first
/// message that is not `now`, one being typed included, and every other one at
/// the end. So a message that is [`put_back`] is behind a `now` message that
/// came while it was being typed, unless it is a `now` message itself.
pub async fn add(db: &dyn Db, message: &NewMessage) -> Result<Added, DbError> {
    let end = "SELECT COALESCE(MAX(place), 0) + 1 FROM send_queue WHERE bot = ?";
    let place = match message.mode {
        Mode::Now => format!(
            "COALESCE((SELECT MIN(place) FROM send_queue \
             WHERE bot = ? AND mode <> 'now'), ({end}))"
        ),
        Mode::Queue | Mode::Steer => format!("({end})"),
    };
    let sql = format!(
        "INSERT INTO send_queue (bot, place, text, via, actor, from_bot, mode, state, queued_at) \
         VALUES (?, {place}, ?, ?, ?, ?, ?, 'waiting', ?)"
    );
    let mut insert = Stmt::new(sql).bind(message.bot.as_str());
    if message.mode == Mode::Now {
        insert = insert.bind(message.bot.as_str());
    }
    let insert = insert
        .bind(message.bot.as_str())
        .bind(message.text.as_str())
        .bind(message.via.as_str())
        .bind(message.actor.clone())
        .bind(message.from_bot.clone())
        .bind(message.mode.as_str())
        .bind(message.queued_at.as_str());
    // The new row has the highest id there is. What was at its place or behind
    // it moves back by one.
    let shift = Stmt::new(
        "UPDATE send_queue SET place = place + 1 \
         WHERE bot = ? AND id < (SELECT MAX(id) FROM send_queue) \
         AND place >= (SELECT place FROM send_queue ORDER BY id DESC LIMIT 1)",
    )
    .bind(message.bot.as_str());
    let added = Stmt::new(
        "SELECT n.id AS id, count(*) AS position FROM send_queue n \
         JOIN send_queue q ON q.bot = n.bot AND q.place <= n.place AND q.state = 'waiting' \
         WHERE n.id = (SELECT MAX(id) FROM send_queue)",
    );
    let out = db.batch(vec![insert, shift, added]).await?;
    let row = first(out).ok_or_else(|| DbError::Other("the message was not added".into()))?;
    Ok(Added {
        id: row.int("id")?,
        position: row.int("position")?,
    })
}

/// The ids of `list` and whether each is being typed, without reading a text.
pub async fn places(db: &dyn Db, bot: &str) -> Result<Vec<(i64, bool)>, DbError> {
    let stmt = Stmt::new(
        "SELECT id, state = 'sending' AS sending FROM send_queue WHERE bot = ? \
         ORDER BY state <> 'sending', place, id",
    );
    let rows = db.query(stmt.bind(bot)).await?;
    rows.iter()
        .map(|row| Ok((row.int("id")?, row.int("sending")? != 0)))
        .collect()
}

/// The messages of a bot: the one being typed first, whatever its place, then
/// the waiting ones, the next one first.
pub async fn list(db: &dyn Db, bot: &str) -> Result<Vec<Queued>, DbError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM send_queue WHERE bot = ? \
         ORDER BY state <> 'sending', place, id"
    );
    let rows = db.query(Stmt::new(sql).bind(bot)).await?;
    rows.iter().map(queued).collect()
}

/// How many messages wait for each bot. A bot with none is not there, and a
/// message being typed does not count.
pub async fn waiting_counts(db: &dyn Db) -> Result<BTreeMap<String, i64>, DbError> {
    let sql = "SELECT bot, count(*) AS n FROM send_queue WHERE state = 'waiting' GROUP BY bot";
    let rows = db.query(Stmt::new(sql)).await?;
    rows.iter()
        .map(|row| Ok((row.text("bot")?.to_owned(), row.int("n")?)))
        .collect()
}

/// Takes the head: it becomes `sending` and is returned. `None` when nothing
/// waits, or a message of this bot is being typed already.
pub async fn take(db: &dyn Db, bot: &str) -> Result<Option<Queued>, DbError> {
    let sql = format!(
        "UPDATE send_queue SET state = 'sending' \
         WHERE id = (SELECT id FROM send_queue WHERE bot = ? ORDER BY place, id LIMIT 1) \
         AND NOT EXISTS (SELECT 1 FROM send_queue WHERE bot = ? AND state = 'sending') \
         RETURNING {COLUMNS}"
    );
    let out = db.batch(vec![Stmt::new(sql).bind(bot).bind(bot)]).await?;
    first(out).as_ref().map(queued).transpose()
}

/// Puts a message that is being typed back, waiting. It kept its place.
pub async fn put_back(db: &dyn Db, id: i64) -> Result<bool, DbError> {
    let stmt = Stmt::new(
        "UPDATE send_queue SET state = 'waiting' WHERE id = ? AND state = 'sending' RETURNING id",
    )
    .bind(id);
    Ok(first(db.batch(vec![stmt]).await?).is_some())
}

/// Moves a waiting message before another waiting one of the same bot, or to
/// the end with `None`. `false` when either is not waiting.
pub async fn move_message(
    db: &dyn Db,
    bot: &str,
    id: i64,
    before: Option<i64>,
) -> Result<bool, DbError> {
    const MOVED: &str = "id = ? AND bot = ? AND state = 'waiting'";
    let stmts = match before {
        None => vec![
            Stmt::new(format!(
                "UPDATE send_queue \
                 SET place = (SELECT MAX(place) + 1 FROM send_queue WHERE bot = ?) \
                 WHERE {MOVED} RETURNING id"
            ))
            .bind(bot)
            .bind(id)
            .bind(bot),
        ],
        Some(before) if before == id => vec![
            Stmt::new(format!("SELECT id FROM send_queue WHERE {MOVED}"))
                .bind(id)
                .bind(bot),
        ],
        Some(before) => {
            // Room in front of `before`, when both may move; then into it.
            let shift = Stmt::new(format!(
                "UPDATE send_queue SET place = place + 1 \
                 WHERE bot = ? AND id <> ? \
                 AND place >= (SELECT place FROM send_queue WHERE {MOVED}) \
                 AND EXISTS (SELECT 1 FROM send_queue WHERE {MOVED})"
            ))
            .bind(bot)
            .bind(id)
            .bind(before)
            .bind(bot)
            .bind(id)
            .bind(bot);
            let put = Stmt::new(format!(
                "UPDATE send_queue \
                 SET place = (SELECT place FROM send_queue WHERE id = ?) - 1 \
                 WHERE {MOVED} AND EXISTS (SELECT 1 FROM send_queue WHERE {MOVED}) \
                 RETURNING id"
            ))
            .bind(before)
            .bind(id)
            .bind(bot)
            .bind(before)
            .bind(bot);
            vec![shift, put]
        }
    };
    Ok(first(db.batch(stmts).await?).is_some())
}

/// The rows `filter` picks go to the send log, oldest first, and leave the
/// queue, in one transaction. Returns how many.
async fn leave(
    db: &dyn Db,
    ts: &str,
    state: &str,
    error: Option<&str>,
    filter: &str,
    args: Vec<Value>,
) -> Result<usize, DbError> {
    let log = logs::insert_from_queue(ts, state, error, filter, args.clone());
    let mut delete = Stmt::new(format!(
        "DELETE FROM send_queue WHERE {filter} RETURNING id"
    ));
    delete.args = args;
    let mut out = db.batch(vec![log, delete]).await?;
    Ok(out.pop().map_or(0, |rows| rows.len()))
}

/// A message that was being typed leaves with its outcome.
pub async fn finish(db: &dyn Db, id: i64, outcome: &Outcome, ts: &str) -> Result<bool, DbError> {
    let (state, error) = match outcome {
        Outcome::Delivered => ("delivered", None),
        Outcome::Uncertain => ("uncertain", None),
        Outcome::Failed(error) => ("failed", Some(error.as_str())),
    };
    let filter = "id = ? AND state = 'sending'";
    Ok(leave(db, ts, state, error, filter, vec![id.into()]).await? > 0)
}

/// Cancels one waiting message of a bot.
pub async fn cancel(
    db: &dyn Db,
    bot: &str,
    id: i64,
    reason: Reason,
    ts: &str,
) -> Result<bool, DbError> {
    let filter = "id = ? AND bot = ? AND state = 'waiting'";
    let args = vec![id.into(), bot.into()];
    let left = leave(db, ts, "cancelled", Some(reason.as_str()), filter, args).await?;
    Ok(left > 0)
}

/// Cancels every waiting message of a bot and returns how many. One that is
/// being typed stays.
pub async fn cancel_all(
    db: &dyn Db,
    bot: &str,
    reason: Reason,
    ts: &str,
) -> Result<usize, DbError> {
    let filter = "bot = ? AND state = 'waiting'";
    let args = vec![bot.into()];
    leave(db, ts, "cancelled", Some(reason.as_str()), filter, args).await
}

/// For a start of zuisd: what was being typed when it died is `uncertain`, and
/// is not typed again. Returns how many.
pub async fn recover(db: &dyn Db, ts: &str) -> Result<usize, DbError> {
    let filter = "state = 'sending'";
    leave(db, ts, "uncertain", None, filter, Vec::new()).await
}
