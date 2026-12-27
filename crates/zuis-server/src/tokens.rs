//! The tokens of runners (@ref RUNNER-1): 32 random bytes for a bot at each start,
//! of which only the sha256 is kept, one row for each bot.

use std::sync::Arc;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use zuis_core::{BotName, CoreError, ErrorCode, RunnerToken, RunnerTokens};
use zuis_store::{Db, SqliteDb, Stmt};

use crate::auth::crypto::{hex, random};

pub struct RunnerTokenStore {
    db: Arc<SqliteDb>,
}

fn unmade(why: impl std::fmt::Display) -> CoreError {
    // Never the token: only what went wrong.
    CoreError::new(
        ErrorCode::Internal,
        format!("a runner token could not be made: {why}"),
    )
}

fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

impl RunnerTokenStore {
    pub fn new(db: Arc<SqliteDb>) -> Self {
        Self { db }
    }

    /// The bot a token belongs to, if it is the current token of one.
    pub async fn bot_of(&self, presented: &str) -> Option<BotName> {
        let rows = self
            .db
            .query(
                Stmt::new("SELECT bot FROM runner_tokens WHERE sha256 = ?").bind(digest(presented)),
            )
            .await
            .ok()?;
        BotName::new(rows.first()?.text("bot").ok()?).ok()
    }
}

impl std::fmt::Debug for RunnerTokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunnerTokenStore(..)")
    }
}

#[async_trait]
impl RunnerTokens for RunnerTokenStore {
    async fn issue(&self, bot: &BotName) -> Result<RunnerToken, CoreError> {
        let token = hex(&random(32).map_err(unmade)?);
        let made = OffsetDateTime::now_utc().format(&Rfc3339).map_err(unmade)?;
        // A new token replaces the old one in the same statement.
        let stmt = Stmt::new(
            "INSERT INTO runner_tokens (bot, sha256, made_at) VALUES (?, ?, ?) \
             ON CONFLICT (bot) DO UPDATE SET sha256 = excluded.sha256, made_at = excluded.made_at",
        )
        .bind(bot.to_string())
        .bind(digest(&token))
        .bind(made);
        self.db.batch(vec![stmt]).await.map_err(unmade)?;
        Ok(RunnerToken::new(token))
    }

    async fn void(&self, bot: &BotName) {
        let _ = self
            .db
            .batch(vec![
                Stmt::new("DELETE FROM runner_tokens WHERE bot = ?").bind(bot.to_string()),
            ])
            .await;
    }
}
