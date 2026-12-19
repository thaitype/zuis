//! The registry: a record per bot in `zuis.db` (SERVER-2). It never holds a
//! pane id, because engines give old ids to new panes.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use time::format_description::well_known::Rfc3339;
use zuis_core::terminal::{BotLabel, ConfigDir, EngineKind, TerminalBinding};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, CoreError, ErrorCode, Lifecycle, ProfileName,
    Timestamp,
};
use zuis_store::{Db, DbError, Row, SqliteDb, Stmt};

const FILE: &str = "zuis.db";
const LOCK: &str = "zuisd.lock";

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{0}: another zuisd holds this lock")]
    Locked(PathBuf),
    #[error("{path}: {reason}")]
    Invalid { path: PathBuf, reason: String },
    #[error("{path}: {reason}; zuis is not launched and moves no data, so delete this file")]
    Schema { path: PathBuf, reason: String },
}

/// An upsert, not `INSERT OR REPLACE`: replacing deletes the row first, and
/// with it what refers to the bot.
const SAVE: &str = "\
INSERT INTO bots (name, profile, home, agent_kind, engine, label, expect_process,
  agent_session, config_dir, config_dir_explicit, lifecycle, epoch, created_at)
VALUES (?, ?, ?, 'terminal', ?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (name) DO UPDATE SET
  profile = excluded.profile, home = excluded.home, agent_kind = excluded.agent_kind,
  engine = excluded.engine, label = excluded.label,
  expect_process = excluded.expect_process, agent_session = excluded.agent_session,
  config_dir = excluded.config_dir, config_dir_explicit = excluded.config_dir_explicit,
  lifecycle = excluded.lifecycle, epoch = excluded.epoch, created_at = excluded.created_at";

fn save_stmt(binding: &Binding) -> Result<Stmt, String> {
    let AgentBinding::Terminal(t) = &binding.agent else {
        return Err(format!("cannot store agent kind {}", binding.agent.kind()));
    };
    let home = binding.home.to_str().ok_or("the home is not UTF-8")?;
    let lifecycle = match binding.lifecycle {
        Lifecycle::Created => "created",
        Lifecycle::Started => "started",
        Lifecycle::Stopped => "stopped",
    };
    let created_at = binding
        .created_at
        .format(&Rfc3339)
        .map_err(|e| e.to_string())?;
    Ok(Stmt::new(SAVE)
        .bind(binding.bot.to_string())
        .bind(binding.profile.to_string())
        .bind(home)
        .bind(t.engine.0)
        .bind(t.label.0.as_str())
        .bind(t.expect_process.as_str())
        .bind(t.agent_session.clone())
        .bind(t.config_dir.as_ref().map(|c| c.path.clone()))
        .bind(t.config_dir.as_ref().map(|c| i64::from(c.explicit)))
        .bind(lifecycle)
        .bind(i64::from(binding.epoch))
        .bind(created_at))
}

fn from_row(row: &Row, engines: &[EngineKind]) -> Result<Binding, String> {
    let text = |column| row.text(column).map_err(|e| e.to_string());
    let optional = |column| {
        let value = row.opt_text(column).map_err(|e| e.to_string());
        value.map(|v| v.map(str::to_owned))
    };
    let engine = text("engine")?;
    let engine = *engines
        .iter()
        .find(|e| e.0 == engine)
        .ok_or_else(|| format!("unknown engine {engine:?}"))?;
    let config_dir = match optional("config_dir")? {
        Some(path) => Some(ConfigDir {
            path,
            explicit: row.int("config_dir_explicit").map_err(|e| e.to_string())? != 0,
        }),
        None => None,
    };
    let epoch = row.int("epoch").map_err(|e| e.to_string())?;
    Ok(Binding {
        bot: BotName::new(text("name")?).map_err(|e| e.message)?,
        profile: ProfileName::new(text("profile")?).map_err(|e| e.message)?,
        home: text("home")?.into(),
        agent: AgentBinding::Terminal(TerminalBinding {
            engine,
            label: BotLabel(text("label")?.to_owned()),
            expect_process: text("expect_process")?.to_owned(),
            agent_session: optional("agent_session")?,
            config_dir,
        }),
        lifecycle: match text("lifecycle")? {
            "created" => Lifecycle::Created,
            "started" => Lifecycle::Started,
            "stopped" => Lifecycle::Stopped,
            other => return Err(format!("unknown lifecycle {other:?}")),
        },
        epoch: u32::try_from(epoch).map_err(|e| e.to_string())?,
        created_at: Timestamp::parse(text("created_at")?, &Rfc3339).map_err(|e| e.to_string())?,
    })
}

/// The registry kept in `<dir>/zuis.db`.
///
/// Every record is also held in memory, which answers all reads. It changes
/// only after the database has committed.
pub struct SqliteRegistry {
    db: SqliteDb,
    bots: Mutex<BTreeMap<BotName, Binding>>,
    /// Held for as long as the registry lives: two daemons would not see each
    /// other's writes.
    _lock: File,
}

impl SqliteRegistry {
    /// Takes the lock and loads the records. A database that cannot be read is
    /// an error, never an empty list.
    pub async fn open(dir: &Path, engines: &[EngineKind]) -> Result<Self, RegistryError> {
        let io_error = |path: &Path| {
            let path = path.to_owned();
            move |source| RegistryError::Io { path, source }
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io_error(dir))?;
        let lock_path = dir.join(LOCK);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&lock_path)
            .map_err(io_error(&lock_path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(RegistryError::Locked(lock_path)),
            Err(fs::TryLockError::Error(e)) => return Err(io_error(&lock_path)(e)),
        }

        let path = dir.join(FILE);
        let invalid = |reason: String| RegistryError::Invalid {
            path: path.clone(),
            reason,
        };
        let failed = |e: DbError| match e {
            DbError::Schema(reason) => RegistryError::Schema {
                path: path.clone(),
                reason,
            },
            e => invalid(e.to_string()),
        };
        let db = zuis_store::open(&path).await.map_err(failed)?;
        let rows = db
            .query(Stmt::new("SELECT * FROM bots"))
            .await
            .map_err(failed)?;
        let mut bots = BTreeMap::new();
        for row in &rows {
            let binding = from_row(row, engines).map_err(&invalid)?;
            bots.insert(binding.bot.clone(), binding);
        }
        Ok(Self {
            db,
            bots: Mutex::new(bots),
            _lock: lock,
        })
    }

    fn bots(&self) -> MutexGuard<'_, BTreeMap<BotName, Binding>> {
        // Each change is one insert or remove, so a poisoned lock holds good data.
        self.bots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, stmt: Stmt) -> Result<(), CoreError> {
        self.db
            .batch_blocking(vec![stmt])
            .map(drop)
            .map_err(|e| unwritten(e.to_string()))
    }
}

fn unwritten(why: String) -> CoreError {
    CoreError::new(
        ErrorCode::Internal,
        format!("cannot write the state: {why}"),
    )
}

impl BotRegistry for SqliteRegistry {
    fn get(&self, bot: &BotName) -> Option<Binding> {
        self.bots().get(bot).cloned()
    }

    fn list(&self) -> Vec<Binding> {
        self.bots().values().cloned().collect()
    }

    fn save(&self, binding: &Binding) -> Result<(), CoreError> {
        // Held over the write, so that memory follows the order of commits.
        let mut bots = self.bots();
        self.write(save_stmt(binding).map_err(unwritten)?)?;
        bots.insert(binding.bot.clone(), binding.clone());
        Ok(())
    }

    fn remove(&self, bot: &BotName) -> Result<(), CoreError> {
        let mut bots = self.bots();
        self.write(Stmt::new("DELETE FROM bots WHERE name = ?").bind(bot.to_string()))?;
        bots.remove(bot);
        Ok(())
    }
}
