//! The registry: a record per bot, and the profiles users stored, in `zuis.db`
//! (@ref SERVER-2). It never holds a pane id, because engines give old ids to new
//! panes.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use time::format_description::well_known::Rfc3339;
use zuis_core::terminal::{
    BotLabel, ConfigDir, EngineKind, KindTable, TerminalBinding, resolve_profile,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, CoreError, ErrorCode, KindName, Lifecycle,
    Profile, ProfileEdit, ProfileInfo, ProfileName, ProfileSet, ProfileSource, ProfileSpec,
    ProfileStore, RuntimeName, Settings, SettingsStore, Team, Teams, Timestamp, WhileWorking,
};
use zuis_store::{Db, DbError, Row, SqliteDb, Stmt};

const FILE: &str = "zuis.db";
const LOCK: &str = "zuisd.lock";
const AUTO_TRUST: &str = "auto_trust";

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{0}: another zuisd holds this lock")]
    Locked(PathBuf),
    #[error("{path}: {reason}")]
    Invalid { path: PathBuf, reason: String },
    #[error("{path}: {reason}; zuisd stops and leaves the file as it is")]
    Schema { path: PathBuf, reason: String },
}

/// An upsert, not `INSERT OR REPLACE`: replacing deletes the row first, and
/// with it what refers to the bot.
const SAVE: &str = "\
INSERT INTO bots (name, profile, home, provider, kind, engine, label, expect_process,
  agent_session, config_dir, config_dir_explicit, lifecycle, epoch, created_at, last_active_at,
  runtime, box, while_working, agent_seen, can_steer, started_at)
VALUES (?, ?, ?, 'terminal', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (name) DO UPDATE SET
  profile = excluded.profile, home = excluded.home, provider = excluded.provider,
  kind = excluded.kind,
  engine = excluded.engine, label = excluded.label,
  expect_process = excluded.expect_process, agent_session = excluded.agent_session,
  config_dir = excluded.config_dir, config_dir_explicit = excluded.config_dir_explicit,
  lifecycle = excluded.lifecycle, epoch = excluded.epoch, created_at = excluded.created_at,
  last_active_at = excluded.last_active_at, runtime = excluded.runtime, box = excluded.box,
  while_working = excluded.while_working, agent_seen = excluded.agent_seen,
  can_steer = excluded.can_steer, started_at = excluded.started_at";

fn save_stmt(binding: &Binding) -> Result<Stmt, String> {
    let AgentBinding::Terminal(t) = &binding.agent else {
        return Err(format!(
            "cannot store provider {}",
            binding.agent.provider()
        ));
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
    let last_active_at = binding
        .last_active_at
        .map(|at| at.format(&Rfc3339))
        .transpose()
        .map_err(|e| e.to_string())?;
    let started_at = binding
        .started_at
        .map(|at| at.format(&Rfc3339))
        .transpose()
        .map_err(|e| e.to_string())?;
    Ok(Stmt::new(SAVE)
        .bind(binding.bot.to_string())
        .bind(binding.profile.to_string())
        .bind(home)
        .bind(binding.kind.0.as_str())
        .bind(t.engine.0)
        .bind(t.label.0.as_str())
        .bind(t.expect_process.as_str())
        .bind(t.agent_session.clone())
        .bind(t.config_dir.as_ref().map(|c| c.path.clone()))
        .bind(t.config_dir.as_ref().map(|c| i64::from(c.explicit)))
        .bind(lifecycle)
        .bind(i64::from(binding.epoch))
        .bind(created_at)
        .bind(last_active_at)
        .bind(binding.runtime.as_str())
        .bind(binding.boxed.clone())
        .bind(binding.while_working.as_str())
        .bind(i64::from(binding.agent_seen))
        .bind(binding.can_steer.map(i64::from))
        .bind(started_at))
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
        kind: KindName(text("kind")?.to_owned()),
        agent: AgentBinding::Terminal(TerminalBinding {
            engine,
            label: BotLabel(text("label")?.to_owned()),
            expect_process: text("expect_process")?.to_owned(),
            agent_session: optional("agent_session")?,
            config_dir,
        }),
        runtime: RuntimeName::new(text("runtime")?),
        boxed: optional("box")?,
        while_working: WhileWorking::parse(text("while_working")?)
            .ok_or("an unknown while_working")?,
        agent_seen: row.int("agent_seen").map_err(|e| e.to_string())? != 0,
        can_steer: row
            .opt_int("can_steer")
            .map_err(|e| e.to_string())?
            .map(|v| v != 0),
        lifecycle: match text("lifecycle")? {
            "created" => Lifecycle::Created,
            "started" => Lifecycle::Started,
            "stopped" => Lifecycle::Stopped,
            other => return Err(format!("unknown lifecycle {other:?}")),
        },
        epoch: u32::try_from(epoch).map_err(|e| e.to_string())?,
        created_at: Timestamp::parse(text("created_at")?, &Rfc3339).map_err(|e| e.to_string())?,
        last_active_at: optional("last_active_at")?
            .map(|at| Timestamp::parse(&at, &Rfc3339))
            .transpose()
            .map_err(|e| e.to_string())?,
        started_at: optional("started_at")?
            .map(|at| Timestamp::parse(&at, &Rfc3339))
            .transpose()
            .map_err(|e| e.to_string())?,
    })
}

/// Deletes only a profile that no bot names, in the one statement.
const REMOVE_PROFILE: &str = "\
DELETE FROM profiles WHERE name = ?
  AND NOT EXISTS (SELECT 1 FROM bots WHERE profile = ?)
RETURNING name";

/// What the profiles of this run are made of, beside the stored ones.
pub struct ProfileBase {
    /// Built in and from `config.toml`. They win over a stored one of the same
    /// name, and cannot be removed.
    pub fixed: ProfileSet,
    /// For checking stored and new profiles.
    pub kinds: KindTable,
    pub user_home: PathBuf,
}

impl ProfileBase {
    fn check(&self, name: &ProfileName, spec: ProfileSpec) -> Result<Profile, CoreError> {
        let refused = |code, why: String| CoreError::new(code, format!("profile {name}: {why}"));
        if self.kinds.get(&spec.kind).is_none() {
            let why = format!("unknown kind {:?}", spec.kind);
            return Err(refused(ErrorCode::ProfileUnknownKind, why));
        }
        let mut profile = resolve_profile(name, spec, &self.kinds, &self.user_home)
            .map_err(|e| refused(ErrorCode::InvalidRequest, e.reason))?;
        profile.source = ProfileSource::Stored;
        Ok(profile)
    }
}

/// The registry kept in `<dir>/zuis.db`.
///
/// Every record is also held in memory, which answers all reads. It changes
/// only after the database has committed.
pub struct SqliteRegistry {
    db: Arc<SqliteDb>,
    bots: Mutex<BTreeMap<BotName, Binding>>,
    /// Taken after `bots` when both are needed.
    teams: Mutex<Teams>,
    base: ProfileBase,
    stored: Mutex<BTreeMap<ProfileName, Profile>>,
    settings: Mutex<Settings>,
    /// One write of the settings at a time, so the copy above stays what is on disk.
    writing_settings: tokio::sync::Mutex<()>,
    /// Held for as long as the registry lives: two daemons would not see each
    /// other's writes.
    _lock: File,
}

impl SqliteRegistry {
    /// The tokens of runners, kept in the same database.
    pub fn runner_tokens(&self) -> crate::tokens::RunnerTokenStore {
        crate::tokens::RunnerTokenStore::new(self.db.clone())
    }

    /// Takes the lock and loads the records. A database that cannot be read is
    /// an error, never an empty list.
    pub async fn open(
        dir: &Path,
        engines: &[EngineKind],
        base: ProfileBase,
    ) -> Result<Self, RegistryError> {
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
        let db = Arc::new(zuis_store::open(&path).await.map_err(failed)?);
        let rows = db
            .query(Stmt::new("SELECT * FROM bots"))
            .await
            .map_err(failed)?;
        let mut bots = BTreeMap::new();
        for row in &rows {
            let binding = from_row(row, engines).map_err(&invalid)?;
            bots.insert(binding.bot.clone(), binding);
        }
        let revision = db
            .query(Stmt::new("SELECT rev FROM teams_revision"))
            .await
            .map_err(failed)?;
        let groups = db
            .query(Stmt::new("SELECT * FROM teams ORDER BY position"))
            .await
            .map_err(failed)?;
        let members = db
            .query(Stmt::new("SELECT * FROM team_members ORDER BY position"))
            .await
            .map_err(failed)?;
        let teams = teams_from(&revision, &groups, &members).map_err(&invalid)?;
        // A stored profile is checked again: this build may know other kinds.
        let rows = db
            .query(Stmt::new("SELECT * FROM profiles"))
            .await
            .map_err(failed)?;
        let mut stored = BTreeMap::new();
        for row in &rows {
            let (name, spec) = profile_row(row).map_err(&invalid)?;
            let profile = base.check(&name, spec).map_err(|e| invalid(e.message))?;
            stored.insert(name, profile);
        }
        let written = zuis_store::settings::read(&*db).await.map_err(failed)?;
        let settings = Settings {
            auto_trust: written.get(AUTO_TRUST).is_some_and(|v| v == "true"),
        };
        Ok(Self {
            settings: Mutex::new(settings),
            writing_settings: tokio::sync::Mutex::new(()),
            db,
            bots: Mutex::new(bots),
            teams: Mutex::new(teams),
            base,
            stored: Mutex::new(stored),
            _lock: lock,
        })
    }

    /// The database, for what else zuisd keeps in it (auth).
    pub fn db(&self) -> Arc<SqliteDb> {
        Arc::clone(&self.db)
    }

    fn bots(&self) -> MutexGuard<'_, BTreeMap<BotName, Binding>> {
        // Each change is one insert or remove, so a poisoned lock holds good data.
        self.bots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn held_teams(&self) -> MutexGuard<'_, Teams> {
        // Replaced as a whole.
        self.teams.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Commits one statement and returns its rows.
    fn write(&self, stmt: Stmt) -> Result<Vec<Row>, CoreError> {
        let rows = self.db.batch_blocking(vec![stmt]);
        let rows = rows.map_err(|e| unwritten(e.to_string()))?;
        Ok(rows.into_iter().flatten().collect())
    }

    fn stored(&self) -> MutexGuard<'_, BTreeMap<ProfileName, Profile>> {
        // As for the bots.
        self.stored.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn profile_row(row: &Row) -> Result<(ProfileName, ProfileSpec), String> {
    let text = |column| {
        let value = row.text(column).map_err(|e| e.to_string());
        value.map(str::to_owned)
    };
    let optional = |column| {
        let value = row.opt_text(column).map_err(|e| e.to_string());
        value.map(|v| v.map(str::to_owned))
    };
    let spec = ProfileSpec {
        kind: text("kind")?,
        command: text("command")?,
        description: optional("description")?,
        model: optional("model")?,
        permission_mode: optional("permission_mode")?,
        while_working: optional("while_working")?,
    };
    let name = ProfileName::new(text("name")?).map_err(|e| e.message)?;
    Ok((name, spec))
}

fn teams_from(revision: &[Row], groups: &[Row], members: &[Row]) -> Result<Teams, String> {
    let why = |e: DbError| e.to_string();
    let rev = match revision.first() {
        Some(row) => u64::try_from(row.int("rev").map_err(why)?).map_err(|e| e.to_string())?,
        None => 0,
    };
    let mut teams = Vec::new();
    for row in groups {
        let id = row.text("id").map_err(why)?.to_owned();
        let mut listed = Vec::new();
        for member in members {
            if member.text("team").map_err(why)? == id {
                let bot = member.text("bot").map_err(why)?;
                listed.push(BotName::new(bot).map_err(|e| e.message)?);
            }
        }
        teams.push(Team {
            name: row.text("name").map_err(why)?.to_owned(),
            id,
            members: listed,
        });
    }
    Ok(Teams { rev, teams })
}

const SAVE_REVISION: &str = "\
INSERT INTO teams_revision (only, rev) VALUES (1, ?)
ON CONFLICT (only) DO UPDATE SET rev = excluded.rev";

/// The whole document anew. Members go with their teams.
fn teams_stmts(teams: &Teams) -> Result<Vec<Stmt>, String> {
    let number = |n: usize| i64::try_from(n).map_err(|e| e.to_string());
    let rev = i64::try_from(teams.rev).map_err(|e| e.to_string())?;
    let mut stmts = vec![
        Stmt::new("DELETE FROM teams"),
        Stmt::new(SAVE_REVISION).bind(rev),
    ];
    for (position, team) in teams.teams.iter().enumerate() {
        stmts.push(
            Stmt::new("INSERT INTO teams (id, name, position) VALUES (?, ?, ?)")
                .bind(team.id.as_str())
                .bind(team.name.as_str())
                .bind(number(position)?),
        );
        for (position, bot) in team.members.iter().enumerate() {
            stmts.push(
                Stmt::new("INSERT INTO team_members (bot, team, position) VALUES (?, ?, ?)")
                    .bind(bot.to_string())
                    .bind(team.id.as_str())
                    .bind(number(position)?),
            );
        }
    }
    Ok(stmts)
}

fn info(profile: &Profile) -> ProfileInfo {
    ProfileInfo {
        name: profile.name.clone(),
        kind: profile.kind.clone(),
        description: profile.description.clone(),
        model: profile.model.clone(),
        permission_mode: profile.permission_mode.clone(),
        while_working: profile.while_working,
        source: profile.source,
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
        let mut teams = self.held_teams();
        let mut left = teams.clone();
        left.drop_member(bot);
        let rev = i64::try_from(left.rev).map_err(|e| unwritten(e.to_string()))?;
        // The membership goes with the row of the bot, in the same transaction.
        let stmts = vec![
            Stmt::new("DELETE FROM bots WHERE name = ?").bind(bot.to_string()),
            Stmt::new(SAVE_REVISION).bind(rev),
        ];
        let done = self.db.batch_blocking(stmts);
        done.map_err(|e| unwritten(e.to_string()))?;
        bots.remove(bot);
        *teams = left;
        Ok(())
    }

    fn teams(&self) -> Teams {
        self.held_teams().clone()
    }

    fn replace_teams(&self, mut next: Teams) -> Result<Teams, CoreError> {
        // The bots are held too: none may go between the look and the write.
        let bots = self.bots();
        let mut teams = self.held_teams();
        next.follows(teams.rev, |bot| bots.contains_key(bot))?;
        next.rev += 1;
        let done = self
            .db
            .batch_blocking(teams_stmts(&next).map_err(unwritten)?);
        done.map_err(|e| unwritten(e.to_string()))?;
        *teams = next.clone();
        Ok(next)
    }
}

#[async_trait]
impl SettingsStore for SqliteRegistry {
    fn settings(&self) -> Settings {
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn set_settings(&self, settings: Settings) -> Result<(), CoreError> {
        let _writing = self.writing_settings.lock().await;
        let auto_trust = if settings.auto_trust { "true" } else { "false" };
        zuis_store::settings::write(&*self.db, &[(AUTO_TRUST, auto_trust)])
            .await
            .map_err(|e| unwritten(e.to_string()))?;
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        Ok(())
    }
}

impl ProfileStore for SqliteRegistry {
    fn get(&self, name: &ProfileName) -> Option<Profile> {
        let fixed = self.base.fixed.get(name).cloned();
        fixed.or_else(|| self.stored().get(name).cloned())
    }

    fn list(&self) -> Vec<ProfileInfo> {
        let stored = self.stored();
        let mut all: BTreeMap<_, _> = stored.values().map(|p| (p.name.clone(), info(p))).collect();
        all.extend(
            self.base
                .fixed
                .list()
                .into_iter()
                .map(|p| (p.name.clone(), p)),
        );
        all.into_values().collect()
    }

    fn create(&self, name: &ProfileName, spec: ProfileSpec) -> Result<ProfileInfo, CoreError> {
        // Held over the write, as for the bots.
        let mut stored = self.stored();
        if self.base.fixed.get(name).is_some() || stored.contains_key(name) {
            return Err(CoreError::new(
                ErrorCode::ProfileExists,
                format!("there is already a profile {name}"),
            ));
        }
        let profile = self.base.check(name, spec.clone())?;
        let insert = Stmt::new(
            "INSERT INTO profiles \
             (name, kind, command, description, model, permission_mode, while_working) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(name.to_string())
        .bind(spec.kind)
        .bind(spec.command)
        .bind(spec.description)
        .bind(spec.model)
        .bind(spec.permission_mode)
        .bind(profile.while_working.as_str());
        self.write(insert)?;
        let made = info(&profile);
        stored.insert(name.clone(), profile);
        Ok(made)
    }

    fn update(&self, name: &ProfileName, edit: ProfileEdit) -> Result<ProfileInfo, CoreError> {
        let mut stored = self.stored();
        let refused = |code, why: &str| CoreError::new(code, format!("profile {name} {why}"));
        if self.base.fixed.get(name).is_some() {
            return Err(refused(
                ErrorCode::ProfileReadOnly,
                "is built in or in config.toml",
            ));
        }
        let Some(old) = stored.get(name) else {
            return Err(refused(
                ErrorCode::ProfileNotFound,
                "is not a stored profile",
            ));
        };
        if edit.kind.as_ref().is_some_and(|kind| *kind != old.kind.0) {
            return Err(refused(
                ErrorCode::InvalidRequest,
                "keeps its kind, since its bots depend on it",
            ));
        }
        let spec = ProfileSpec {
            kind: old.kind.0.clone(),
            command: edit.command.unwrap_or_else(|| old.command.clone()),
            description: edit.description,
            model: edit.model,
            permission_mode: edit.permission_mode,
            while_working: edit.while_working,
        };
        let profile = self.base.check(name, spec.clone())?;
        let update = Stmt::new(
            "UPDATE profiles SET command = ?, description = ?, model = ?, permission_mode = ?, \
             while_working = ? WHERE name = ?",
        )
        .bind(spec.command)
        .bind(spec.description)
        .bind(spec.model)
        .bind(spec.permission_mode)
        .bind(profile.while_working.as_str())
        .bind(name.to_string());
        self.write(update)?;
        let made = info(&profile);
        stored.insert(name.clone(), profile);
        Ok(made)
    }

    fn remove(&self, name: &ProfileName) -> Result<(), CoreError> {
        let mut stored = self.stored();
        let refused = |code, why: &str| Err(CoreError::new(code, format!("profile {name} {why}")));
        if self.base.fixed.get(name).is_some() {
            return refused(ErrorCode::ProfileReadOnly, "is built in or in config.toml");
        }
        if !stored.contains_key(name) {
            return refused(ErrorCode::ProfileNotFound, "is not a stored profile");
        }
        let delete = Stmt::new(REMOVE_PROFILE)
            .bind(name.to_string())
            .bind(name.to_string());
        if self.write(delete)?.is_empty() {
            return refused(ErrorCode::ProfileInUse, "is used by a bot");
        }
        stored.remove(name);
        Ok(())
    }
}
