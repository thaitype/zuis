//! The state file: one JSON file with a record per bot (SERVER-2). It never
//! holds a pane id, because engines give old ids to new panes.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use zuis_core::terminal::{BotLabel, ConfigDir, EngineKind, TerminalBinding};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, CoreError, ErrorCode, Lifecycle, ProfileName,
    Timestamp,
};

const VERSION: u64 = 2;
const FILE: &str = "bots.json";
const LOCK: &str = "zuisd.lock";

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{0}: another zuisd holds this lock")]
    Locked(PathBuf),
    #[error("{path}: {reason}")]
    Invalid { path: PathBuf, reason: String },
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u64,
    bots: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
struct Row {
    name: String,
    profile: String,
    home: PathBuf,
    agent: Agent,
    lifecycle: RowLifecycle,
    epoch: u32,
    created_at: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Agent {
    Terminal {
        engine: String,
        label: String,
        expect_process: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_session: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_dir: Option<RowConfigDir>,
    },
}

#[derive(Serialize, Deserialize)]
struct RowConfigDir {
    path: String,
    explicit: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum RowLifecycle {
    Created,
    Started,
    Stopped,
}

fn to_row(binding: &Binding) -> Result<Row, String> {
    let agent = match &binding.agent {
        AgentBinding::Terminal(t) => Agent::Terminal {
            engine: t.engine.0.to_owned(),
            label: t.label.0.clone(),
            expect_process: t.expect_process.clone(),
            agent_session: t.agent_session.clone(),
            config_dir: t.config_dir.as_ref().map(|c| RowConfigDir {
                path: c.path.clone(),
                explicit: c.explicit,
            }),
        },
        other => return Err(format!("cannot store agent kind {}", other.kind())),
    };
    Ok(Row {
        name: binding.bot.to_string(),
        profile: binding.profile.to_string(),
        home: binding.home.clone(),
        agent,
        lifecycle: match binding.lifecycle {
            Lifecycle::Created => RowLifecycle::Created,
            Lifecycle::Started => RowLifecycle::Started,
            Lifecycle::Stopped => RowLifecycle::Stopped,
        },
        epoch: binding.epoch,
        created_at: binding
            .created_at
            .format(&Rfc3339)
            .map_err(|e| e.to_string())?,
    })
}

fn from_row(row: Row, engines: &[EngineKind]) -> Result<Binding, String> {
    let Agent::Terminal {
        engine,
        label,
        expect_process,
        agent_session,
        config_dir,
    } = row.agent;
    let engine = *engines
        .iter()
        .find(|e| e.0 == engine)
        .ok_or_else(|| format!("unknown engine {engine:?}"))?;
    Ok(Binding {
        bot: BotName::new(row.name).map_err(|e| e.message)?,
        profile: ProfileName::new(row.profile).map_err(|e| e.message)?,
        home: row.home,
        agent: AgentBinding::Terminal(TerminalBinding {
            engine,
            label: BotLabel(label),
            expect_process,
            agent_session,
            config_dir: config_dir.map(|c| ConfigDir {
                path: c.path,
                explicit: c.explicit,
            }),
        }),
        lifecycle: match row.lifecycle {
            RowLifecycle::Created => Lifecycle::Created,
            RowLifecycle::Started => Lifecycle::Started,
            RowLifecycle::Stopped => Lifecycle::Stopped,
        },
        epoch: row.epoch,
        created_at: Timestamp::parse(&row.created_at, &Rfc3339).map_err(|e| e.to_string())?,
    })
}

fn load(path: &Path, engines: &[EngineKind]) -> Result<BTreeMap<BotName, Binding>, StateError> {
    let invalid = |reason: String| StateError::Invalid {
        path: path.to_owned(),
        reason,
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(source) => {
            return Err(StateError::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))?;
    // Checked first, so an old or new file is named as such.
    if value.get("version").and_then(serde_json::Value::as_u64) != Some(VERSION) {
        return Err(invalid(format!("unknown version, expected {VERSION}")));
    }
    let file: StateFile = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
    let mut bots = BTreeMap::new();
    for row in file.bots {
        let binding = from_row(row, engines).map_err(&invalid)?;
        let name = binding.bot.clone();
        if bots.insert(name.clone(), binding).is_some() {
            return Err(invalid(format!("bot {name} is listed twice")));
        }
    }
    Ok(bots)
}

/// The registry kept in `<dir>/bots.json`.
pub struct StateStore {
    dir: PathBuf,
    bots: Mutex<BTreeMap<BotName, Binding>>,
    /// Held for as long as the store lives.
    _lock: File,
}

impl StateStore {
    /// Takes the lock and loads the file. A missing file means no bots; a
    /// broken or unknown one is an error, never an empty list.
    pub fn open(dir: &Path, engines: &[EngineKind]) -> Result<Self, StateError> {
        let io_error = |path: &Path| {
            let path = path.to_owned();
            move |source| StateError::Io { path, source }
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
            Err(fs::TryLockError::WouldBlock) => return Err(StateError::Locked(lock_path)),
            Err(fs::TryLockError::Error(e)) => return Err(io_error(&lock_path)(e)),
        }
        let bots = load(&dir.join(FILE), engines)?;
        Ok(Self {
            dir: dir.to_owned(),
            bots: Mutex::new(bots),
            _lock: lock,
        })
    }

    fn bots(&self) -> MutexGuard<'_, BTreeMap<BotName, Binding>> {
        // The map is only replaced whole, so a poisoned lock holds good data.
        self.bots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Atomic: a crash leaves the old file or the new one.
    fn write(&self, bots: &BTreeMap<BotName, Binding>) -> io::Result<()> {
        let rows = bots
            .values()
            .map(to_row)
            .collect::<Result<_, _>>()
            .map_err(io::Error::other)?;
        let json = serde_json::to_vec_pretty(&StateFile {
            version: VERSION,
            bots: rows,
        })?;
        let tmp = self.dir.join(format!("{FILE}.tmp"));
        match fs::remove_file(&tmp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
        fs::rename(&tmp, self.dir.join(FILE))?;
        File::open(&self.dir)?.sync_all()
    }

    fn change(&self, edit: impl FnOnce(&mut BTreeMap<BotName, Binding>)) -> Result<(), CoreError> {
        let mut bots = self.bots();
        let mut next = bots.clone();
        edit(&mut next);
        self.write(&next).map_err(|e| {
            CoreError::new(ErrorCode::Internal, format!("cannot write the state: {e}"))
        })?;
        *bots = next;
        Ok(())
    }
}

impl BotRegistry for StateStore {
    fn get(&self, bot: &BotName) -> Option<Binding> {
        self.bots().get(bot).cloned()
    }

    fn list(&self) -> Vec<Binding> {
        self.bots().values().cloned().collect()
    }

    fn save(&self, binding: &Binding) -> Result<(), CoreError> {
        self.change(|bots| {
            bots.insert(binding.bot.clone(), binding.clone());
        })
    }

    fn remove(&self, bot: &BotName) -> Result<(), CoreError> {
        self.change(|bots| {
            bots.remove(bot);
        })
    }
}
