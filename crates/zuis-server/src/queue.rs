//! The queue of zuisd (@ref CORE-14): what the core asks, on the tables of
//! `zuis-store`.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use time::OffsetDateTime;
use zuis_core::{
    Added, BotName, CancelReason, CoreError, ErrorCode, NewMessage, Outcome, Queued, SendQueue,
};
use zuis_store::SqliteDb;
use zuis_store::queue as store;

use crate::logs::stamp;

pub struct Queue {
    db: Arc<SqliteDb>,
}

impl Queue {
    pub fn new(db: Arc<SqliteDb>) -> Self {
        Self { db }
    }
}

fn now() -> String {
    stamp(OffsetDateTime::now_utc())
}

fn failed(e: impl std::fmt::Display) -> CoreError {
    CoreError::new(ErrorCode::Internal, format!("cannot use the queue: {e}"))
}

#[async_trait]
impl SendQueue for Queue {
    async fn add(&self, message: &NewMessage) -> Result<Added, CoreError> {
        let mode = match message.mode {
            zuis_core::Mode::Queue => store::Mode::Queue,
            zuis_core::Mode::Steer => store::Mode::Steer,
            zuis_core::Mode::Now => store::Mode::Now,
        };
        let row = store::NewMessage {
            bot: message.bot.to_string(),
            text: message.text.clone(),
            via: message.via.clone(),
            actor: message.actor.clone(),
            from_bot: message.from_bot.clone(),
            mode,
            queued_at: now(),
        };
        let added = store::add(&*self.db, &row).await.map_err(failed)?;
        Ok(Added {
            id: added.id,
            position: added.position,
        })
    }

    async fn list(&self, bot: &BotName) -> Result<Vec<Queued>, CoreError> {
        let rows = store::list(&*self.db, bot.as_str()).await;
        Ok(rows.map_err(failed)?.into_iter().map(queued).collect())
    }

    async fn places(&self, bot: &BotName) -> Result<Vec<(i64, bool)>, CoreError> {
        let places = store::places(&*self.db, bot.as_str()).await;
        places.map_err(failed)
    }

    async fn bots(&self) -> Result<Vec<BotName>, CoreError> {
        let counts: BTreeMap<String, i64> =
            store::waiting_counts(&*self.db).await.map_err(failed)?;
        counts.into_keys().map(BotName::new).collect()
    }

    async fn take(&self, bot: &BotName) -> Result<Option<Queued>, CoreError> {
        let row = store::take(&*self.db, bot.as_str()).await;
        Ok(row.map_err(failed)?.map(queued))
    }

    async fn put_back(&self, id: i64) -> Result<(), CoreError> {
        store::put_back(&*self.db, id).await.map_err(failed)?;
        Ok(())
    }

    async fn finish(&self, id: i64, outcome: Outcome) -> Result<(), CoreError> {
        let outcome = match outcome {
            Outcome::Delivered => store::Outcome::Delivered,
            Outcome::Uncertain => store::Outcome::Uncertain,
            Outcome::Failed(code) => store::Outcome::Failed(code),
        };
        let done = store::finish(&*self.db, id, &outcome, &now()).await;
        done.map_err(failed)?;
        Ok(())
    }

    async fn delete(&self, bot: &BotName, id: i64) -> Result<bool, CoreError> {
        let reason = store::Reason::Deleted;
        let done = store::cancel(&*self.db, bot.as_str(), id, reason, &now()).await;
        done.map_err(failed)
    }

    async fn move_before(
        &self,
        bot: &BotName,
        id: i64,
        before: Option<i64>,
    ) -> Result<bool, CoreError> {
        let done = store::move_message(&*self.db, bot.as_str(), id, before).await;
        done.map_err(failed)
    }

    async fn cancel_all(&self, bot: &BotName, reason: CancelReason) -> Result<usize, CoreError> {
        let reason = match reason {
            CancelReason::Deleted => store::Reason::Deleted,
            CancelReason::BotStopped => store::Reason::BotStopped,
            CancelReason::BotRemoved => store::Reason::BotRemoved,
        };
        let done = store::cancel_all(&*self.db, bot.as_str(), reason, &now()).await;
        done.map_err(failed)
    }

    async fn recover(&self) -> Result<usize, CoreError> {
        store::recover(&*self.db, &now()).await.map_err(failed)
    }
}

fn queued(row: store::Queued) -> Queued {
    Queued {
        id: row.id,
        text: row.text,
        from_bot: row.from_bot,
        via: row.via,
        actor: row.actor,
        mode: match row.mode {
            store::Mode::Queue => zuis_core::Mode::Queue,
            store::Mode::Steer => zuis_core::Mode::Steer,
            store::Mode::Now => zuis_core::Mode::Now,
        },
        queued_at: row.queued_at,
        sending: row.state == store::State::Sending,
    }
}
