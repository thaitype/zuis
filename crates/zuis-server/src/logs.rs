//! The send log of zuisd (@ref SERVER-6): the rows the core reports, and the pages
//! `GET /v1/logs` reads. The tables are in `zuis-store`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use zuis_api::{LogEntry, LogPage, LogsQuery};
use zuis_core::{CoreError, ErrorCode, SendLog, SendRecord};
use zuis_store::SqliteDb;
use zuis_store::logs::{self as store, Direction, LogQuery, NewLog, Sender};

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 1000;
/// What a reader of this zuisd knows. A row of any other state is skipped.
const STATES: [&str; 4] = ["delivered", "uncertain", "failed", "cancelled"];

pub struct Logs {
    db: Arc<SqliteDb>,
    /// 0 is off.
    warn_size: u64,
    /// The states already said to be unknown, so that each is said once.
    said: Mutex<HashSet<String>>,
    /// Where a line for the operator goes: the error output of zuisd.
    say: Box<dyn Fn(&str) + Send + Sync>,
}

impl Logs {
    pub fn new(db: Arc<SqliteDb>, warn_size: u64) -> Self {
        Self {
            db,
            warn_size,
            said: Mutex::default(),
            say: Box::new(|line| eprintln!("zuisd: {line}")),
        }
    }

    /// Sends the lines for the operator somewhere else than the error output.
    pub fn with_say(mut self, say: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.say = Box::new(say);
        self
    }

    /// One page, or `logs_reset` with the epoch there is in `detail`.
    pub async fn read(&self, params: &LogsQuery) -> Result<LogPage, CoreError> {
        let query = parse(params)?;
        let epoch = store::epoch(&*self.db).await.map_err(internal)?;
        if params.epoch.as_deref().is_some_and(|held| held != epoch) {
            return Err(CoreError::new(
                ErrorCode::LogsReset,
                "the send log is another one; read it again from the newest",
            )
            .with_detail(epoch));
        }
        let page = store::page(&*self.db, &query).await.map_err(internal)?;
        let entries = page
            .rows
            .into_iter()
            .filter(|row| self.known(&row.state))
            .map(|row| LogEntry {
                id: row.id,
                ts: row.ts,
                via: row.via,
                actor: row.actor,
                from_bot: row.from_bot,
                bot: row.bot,
                text: row.text,
                state: row.state,
                error: row.error,
                mode: row.mode,
                queue_id: row.queue_id,
                queued_at: row.queued_at,
            })
            .collect();
        Ok(LogPage {
            epoch,
            entries,
            has_more: page.has_more,
            next: page.next.to_string(),
            queued: Vec::new(),
        })
    }

    /// The waiting messages a query matches; what they wait for is not in the
    /// database.
    pub async fn waiting(
        &self,
        params: &LogsQuery,
    ) -> Result<Vec<zuis_store::queue::Queued>, CoreError> {
        let query = parse(params)?;
        store::waiting(&*self.db, &query).await.map_err(internal)
    }

    /// A state this zuisd does not know is skipped, and said once.
    fn known(&self, state: &str) -> bool {
        if STATES.contains(&state) {
            return true;
        }
        let first = self
            .said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(state.to_owned());
        if first {
            (self.say)(&format!(
                "the send log has a row of state {state:?}, which this zuisd skips"
            ));
        }
        false
    }

    /// While the database is over the limit, one line per insert.
    async fn warn_if_large(&self) {
        if self.warn_size == 0 {
            return;
        }
        match store::db_size(&*self.db).await {
            Ok(size) if size > self.warn_size => (self.say)(&format!(
                "warning: zuis.db is {size} bytes, over ZUIS_LOGS_WARN_SIZE of {} bytes; \
                 the send log is never deleted",
                self.warn_size
            )),
            Ok(_) => {}
            Err(e) => (self.say)(&format!("cannot read the size of zuis.db: {e}")),
        }
    }
}

#[async_trait]
impl SendLog for Logs {
    async fn record(&self, record: SendRecord) {
        let row = NewLog {
            ts: stamp(OffsetDateTime::now_utc()),
            via: record.via,
            actor: record.actor,
            from_bot: record.from_bot,
            bot: record.bot,
            text: record.text,
            state: record.state.as_str().to_owned(),
            error: record.error,
            mode: Some(record.mode.as_str().to_owned()),
        };
        if let Err(e) = store::insert(&*self.db, &row).await {
            (self.say)(&format!("cannot write the send log: {e}"));
        }
        self.warn_if_large().await;
    }
}

fn internal(e: impl std::fmt::Display) -> CoreError {
    CoreError::new(
        ErrorCode::Internal,
        format!("cannot read the send log: {e}"),
    )
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidRequest, message)
}

/// UTC, RFC 3339, nine decimals: text order is time order.
pub fn stamp(at: OffsetDateTime) -> String {
    let at = at.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:09}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        at.nanosecond()
    )
}

fn instant(name: &str, text: &str) -> Result<String, CoreError> {
    OffsetDateTime::parse(text, &Rfc3339)
        .map(stamp)
        .map_err(|_| invalid(format!("{name} is not an RFC 3339 time")))
}

fn parse(params: &LogsQuery) -> Result<LogQuery, CoreError> {
    let limit = params.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(invalid(format!("limit is 1 to {MAX_LIMIT}")));
    }
    let direction = match (&params.after, &params.before) {
        (Some(_), Some(_)) => return Err(invalid("after and before exclude each other")),
        (Some(after), None) => Direction::After(
            after
                .parse::<i64>()
                .ok()
                .filter(|id| *id >= 0)
                .ok_or_else(|| invalid("after is not a cursor"))?,
        ),
        (None, Some(before)) if before == "latest" => Direction::Latest,
        (None, Some(before)) => Direction::Before(
            before
                .parse::<i64>()
                .ok()
                .filter(|id| *id >= 1)
                .ok_or_else(|| invalid("before is an id or latest"))?,
        ),
        (None, None) => Direction::Latest,
    };
    let mut senders = Vec::new();
    if let Some(list) = &params.sender {
        for kind in list.split(',') {
            senders.push(match kind {
                "person" => Sender::Person,
                "program" => Sender::Program,
                "bot" => Sender::Bot,
                _ => {
                    return Err(invalid(format!(
                        "sender takes person, program and bot, joined by commas, not {kind:?}"
                    )));
                }
            });
        }
    }
    Ok(LogQuery {
        direction,
        limit,
        bot: params.bot.clone(),
        from_bot: params.from_bot.clone(),
        state: params.state.clone(),
        senders,
        q: params.q.clone(),
        since: params
            .since
            .as_deref()
            .map(|t| instant("since", t))
            .transpose()?,
        until: params
            .until
            .as_deref()
            .map(|t| instant("until", t))
            .transpose()?,
    })
}
