//! A terminal engine, a registry and homes that live in memory.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use zuis_claude::ClaudeCode;
use zuis_core::Teams;
use zuis_core::terminal::{
    AgentKind, BotLabel, BuiltinProfile, Conversation, EngineError, EngineInfo, EngineKind, Found,
    Host, KindTable, Launch, LaunchInput, SessionRef, SessionSpec, StateHint, TerminalAgent,
    TerminalEngine, builtin_profiles, resolve_profile,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, BotView, Caller, Command, CommandOutput, Context,
    Core, CoreError, ErrorCode, HomeMaker, Input, Key, Lifecycle, PaneSize, Profile, ProfileEdit,
    ProfileInfo, ProfileName, ProfileSet, ProfileSpec, ProfileStore, ScreenRequest, ScreenText,
    SendLog, SendRecord,
};

pub fn agent(hint: StateHint) -> Found {
    Found {
        session: SessionRef("p1".into()),
        foreground: vec!["claude".into()],
        agent: Some("claude".into()),
        hint,
    }
}

/// The agent has exited; the engine still says idle.
pub fn stale_idle() -> Found {
    Found {
        session: SessionRef("p1".into()),
        foreground: vec!["bash".into()],
        agent: None,
        hint: StateHint::Idle,
    }
}

#[derive(Default)]
pub struct Script {
    /// What the screen shows; `screen` when not set.
    pub screen: Option<String>,
    /// What the next reads show, before `screen` does.
    pub screens: VecDeque<String>,
    pub calls: Vec<String>,
    /// Answers of `find`; the last one stays.
    pub finds: VecDeque<Vec<Found>>,
    pub down: bool,
    /// There is no server at all.
    pub gone: bool,
    /// `ensure_running` brings a down engine back.
    pub can_start: bool,
    pub submit_error: Option<EngineError>,
    pub keys_error: Option<EngineError>,
    pub close_error: Option<EngineError>,
    pub submit_delay: Duration,
    /// How long a read of the screen takes.
    pub peek_delay: Duration,
    /// How long it takes to find a bot's pane.
    pub find_delay: Duration,
    pub slow_label: Option<String>,
    /// What `find` answers once text was submitted.
    pub after_submit: Option<Vec<Found>>,
    pub specs: Vec<SessionSpec>,
    pub submitted: Vec<String>,
    /// Every key sent, and when.
    pub pressed: Vec<(tokio::time::Instant, Input)>,
    /// The screen and the answer of `find` that each next key brings.
    pub after_keys: VecDeque<(String, Vec<Found>)>,
    /// Which of the next reads of the screen fail, in order.
    pub peek_fails: VecDeque<bool>,
    /// `peek_fails` as the next key leaves it.
    pub fails_after_key: Vec<bool>,
    pub running: usize,
    pub most_running: usize,
}

#[derive(Default)]
pub struct FakeEngine(pub Mutex<Script>);

impl FakeEngine {
    pub fn script(&self) -> MutexGuard<'_, Script> {
        self.0.lock().expect("script")
    }

    pub fn set(&self, found: Vec<Found>) {
        self.script().finds = VecDeque::from([found]);
    }

    pub fn play(&self, finds: impl IntoIterator<Item = Vec<Found>>) {
        self.script().finds = finds.into_iter().collect();
    }

    pub fn calls(&self) -> Vec<String> {
        self.script().calls.clone()
    }

    pub fn forget(&self) {
        let mut script = self.script();
        script.calls.clear();
        script.submitted.clear();
    }

    pub fn writes(&self) -> Vec<String> {
        let mut calls = self.calls();
        calls.retain(|c| c != "find" && c != "peek");
        calls
    }
}

#[async_trait]
impl TerminalEngine for FakeEngine {
    fn kind(&self) -> EngineKind {
        EngineKind("fake")
    }

    async fn check(&self) -> Result<EngineInfo, EngineError> {
        Ok(EngineInfo {
            version: "0".into(),
        })
    }

    async fn ensure_running(&self) -> Result<(), EngineError> {
        let mut script = self.script();
        script.down &= !script.can_start;
        script.gone &= !script.can_start;
        if script.down || script.gone {
            return Err(EngineError::Unavailable("down".into()));
        }
        Ok(())
    }

    async fn find(&self, label: &BotLabel) -> Result<Vec<Found>, EngineError> {
        let delay = self.script().find_delay;
        tokio::time::sleep(delay).await;
        let mut script = self.script();
        script.calls.push("find".into());
        if script.gone {
            return Err(EngineError::NoServer(label.0.clone()));
        }
        if script.down {
            return Err(EngineError::Unavailable(label.0.clone()));
        }
        let next = match script.finds.len() {
            0 => Vec::new(),
            1 => script.finds[0].clone(),
            _ => script.finds.pop_front().unwrap_or_default(),
        };
        // The session name tells `submit` which bot it is writing to.
        Ok(next
            .into_iter()
            .map(|mut f| {
                f.session = SessionRef(label.0.clone());
                f
            })
            .collect())
    }

    async fn start_session(&self, spec: &SessionSpec) -> Result<Found, EngineError> {
        let mut script = self.script();
        script.calls.push("start".into());
        script.specs.push(spec.clone());
        Ok(stale_idle())
    }

    async fn stop_session(&self, _session: &SessionRef) -> Result<(), EngineError> {
        let mut script = self.script();
        script.calls.push("close".into());
        script.close_error.clone().map_or(Ok(()), Err)
    }

    async fn submit(&self, session: &SessionRef, text: &str) -> Result<(), EngineError> {
        let delay = {
            let mut script = self.script();
            script.calls.push("submit".into());
            script.submitted.push(text.to_owned());
            script.running += 1;
            script.most_running = script.most_running.max(script.running);
            match &script.slow_label {
                Some(label) if !session.0.starts_with(label) => Duration::ZERO,
                _ => script.submit_delay,
            }
        };
        tokio::time::sleep(delay).await;
        let mut script = self.script();
        script.running -= 1;
        if let Some(after) = script.after_submit.take() {
            script.finds = VecDeque::from([after]);
        }
        script.submit_error.clone().map_or(Ok(()), Err)
    }

    async fn send_keys(&self, _session: &SessionRef, keys: &[Input]) -> Result<(), EngineError> {
        let mut script = self.script();
        script.calls.push("keys".into());
        let now = tokio::time::Instant::now();
        script.pressed.extend(keys.iter().map(|k| (now, k.clone())));
        if let Some((screen, found)) = script.after_keys.pop_front() {
            script.screen = Some(screen);
            script.finds = VecDeque::from([found]);
        }
        if !script.fails_after_key.is_empty() {
            script.peek_fails = std::mem::take(&mut script.fails_after_key).into();
        }
        script.keys_error.clone().map_or(Ok(()), Err)
    }

    async fn resize(&self, _session: &SessionRef, size: PaneSize) -> Result<(), EngineError> {
        let call = format!("resize {}x{}", size.cols, size.rows);
        self.script().calls.push(call);
        Ok(())
    }

    async fn peek(
        &self,
        _session: &SessionRef,
        request: &ScreenRequest,
    ) -> Result<ScreenText, EngineError> {
        let delay = self.script().peek_delay;
        tokio::time::sleep(delay).await;
        let mut script = self.script();
        script.calls.push("peek".into());
        if script.peek_fails.pop_front() == Some(true) {
            return Err(EngineError::Timeout);
        }
        let next = script.screens.pop_front().or_else(|| script.screen.clone());
        Ok(ScreenText {
            text: next.unwrap_or_else(|| "screen".into()),
            size: request.size.then_some(PaneSize { cols: 80, rows: 24 }),
        })
    }
}

#[derive(Default)]
pub struct MemoryRegistry(
    pub Mutex<BTreeMap<BotName, Binding>>,
    Mutex<Teams>,
    /// While set, a save fails.
    pub std::sync::atomic::AtomicBool,
);

impl BotRegistry for MemoryRegistry {
    fn get(&self, bot: &BotName) -> Option<Binding> {
        self.0.lock().expect("registry").get(bot).cloned()
    }

    fn list(&self) -> Vec<Binding> {
        self.0.lock().expect("registry").values().cloned().collect()
    }

    fn save(&self, binding: &Binding) -> Result<(), CoreError> {
        if self.2.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(CoreError::new(zuis_core::ErrorCode::Internal, "disk full"));
        }
        let mut map = self.0.lock().expect("registry");
        map.insert(binding.bot.clone(), binding.clone());
        Ok(())
    }

    fn remove(&self, bot: &BotName) -> Result<(), CoreError> {
        self.0.lock().expect("registry").remove(bot);
        self.1.lock().expect("teams").drop_member(bot);
        Ok(())
    }

    fn teams(&self) -> Teams {
        self.1.lock().expect("teams").clone()
    }

    fn replace_teams(&self, mut teams: Teams) -> Result<Teams, CoreError> {
        let bots = self.0.lock().expect("registry");
        let mut held = self.1.lock().expect("teams");
        teams.follows(held.rev, |bot| bots.contains_key(bot))?;
        teams.rev += 1;
        *held = teams.clone();
        Ok(teams)
    }
}

#[derive(Default)]
pub struct MemoryHomes(pub Mutex<Vec<(PathBuf, String)>>);

impl HomeMaker for MemoryHomes {
    fn create(
        &self,
        bot: &BotName,
        home: Option<PathBuf>,
        instruction_file: &str,
    ) -> Result<PathBuf, CoreError> {
        let home = home.unwrap_or_else(|| PathBuf::from("/srv/bots").join(bot.as_str()));
        let mut made = self.0.lock().expect("homes");
        made.push((home.clone(), instruction_file.to_owned()));
        Ok(home)
    }
}

/// A fixed set for the built-ins; what is created is kept beside it.
pub struct MemoryProfiles {
    pub fixed: ProfileSet,
    pub stored: Mutex<BTreeMap<ProfileName, Profile>>,
}

impl MemoryProfiles {
    pub fn new(fixed: ProfileSet) -> Self {
        Self {
            fixed,
            stored: Mutex::default(),
        }
    }
}

impl ProfileStore for MemoryProfiles {
    fn get(&self, name: &ProfileName) -> Option<Profile> {
        let stored = self.stored.lock().expect("profiles").get(name).cloned();
        stored.or_else(|| self.fixed.get(name).cloned())
    }

    fn list(&self) -> Vec<ProfileInfo> {
        self.fixed.list()
    }

    fn create(&self, name: &ProfileName, spec: ProfileSpec) -> Result<ProfileInfo, CoreError> {
        let kinds = kinds();
        let profile = resolve_profile(name, spec, &kinds, Path::new("/")).expect("profile");
        let mut stored = self.stored.lock().expect("profiles");
        stored.insert(name.clone(), profile);
        Ok(self.fixed.list().remove(0))
    }

    /// Edits are tested against the real store.
    fn update(&self, _: &ProfileName, _: ProfileEdit) -> Result<ProfileInfo, CoreError> {
        Err(CoreError::new(ErrorCode::Unsupported, "no edit here"))
    }

    fn remove(&self, name: &ProfileName) -> Result<(), CoreError> {
        self.stored.lock().expect("profiles").remove(name);
        Ok(())
    }
}

pub struct World {
    pub engine: Arc<FakeEngine>,
    pub registry: Arc<MemoryRegistry>,
    pub homes: Arc<MemoryHomes>,
    pub core: Core,
}

pub fn name(s: &str) -> BotName {
    BotName::new(s).expect("name")
}

/// The folder of the hook logs, with a quote in it to see it quoted.
pub const LOGS: &str = "/srv/st'ate";

/// The files of a Claude Code bot, in memory: conversations by id, wherever they
/// are asked for, and the hook logs by label.
#[derive(Default)]
pub struct Saved {
    /// By id: when it was written, and what is in it.
    pub saved: Mutex<BTreeMap<String, (i64, String)>>,
    pub logs: Mutex<BTreeMap<String, String>>,
    /// Every id is saved.
    pub any: std::sync::atomic::AtomicBool,
    /// If set, a conversation is saved only under this config directory.
    pub there: Mutex<Option<PathBuf>>,
    /// The config directories a conversation was looked for in.
    pub asked: Mutex<Vec<PathBuf>>,
    /// When every conversation was last written, if the test says.
    pub written: Mutex<Option<std::time::SystemTime>>,
    /// A read of the hook log of a bot whose label has this in it waits.
    pub slow: Mutex<Option<(String, std::time::Duration)>>,
}

impl Saved {
    /// Every conversation was saved.
    pub fn everything() -> Self {
        let files = Self::default();
        files.any.store(true, std::sync::atomic::Ordering::Relaxed);
        files
    }

    pub fn save(&self, id: &str, at: i64, raw: String) {
        self.saved
            .lock()
            .expect("lock")
            .insert(id.into(), (at, raw));
    }

    /// What the hook would append for the one bot there is.
    pub fn tell(&self, id: &str) {
        let mut logs = self.logs.lock().expect("lock");
        let log = logs.values_mut().next().expect("a bot was started");
        log.push_str(&format!("{{\"session_id\":\"{id}\"}}\n"));
    }

    /// `(config dir, id)` of a conversation's path.
    fn transcript(path: &std::path::Path) -> Option<(PathBuf, String)> {
        let id = path
            .file_name()?
            .to_str()?
            .strip_suffix(".jsonl")?
            .to_owned();
        let mut config = PathBuf::new();
        for part in path.components() {
            if part.as_os_str() == "projects" {
                return Some((config, id));
            }
            config.push(part);
        }
        None
    }

    fn label(path: &std::path::Path) -> Option<String> {
        (path.parent()? == std::path::Path::new(LOGS))
            .then(|| path.file_stem()?.to_str().map(str::to_owned))?
    }

    fn here(&self, config: &std::path::Path, id: &str) -> bool {
        let there = self.there.lock().expect("lock");
        let known = self.any.load(std::sync::atomic::Ordering::Relaxed)
            || self.saved.lock().expect("lock").contains_key(id);
        known && there.as_deref().is_none_or(|there| there == config)
    }

    fn file(&self, id: &str) -> zuis_core::Stat {
        let saved = self.saved.lock().expect("lock");
        let at = |s: i64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s.max(0) as u64);
        let (size, modified) = saved
            .get(id)
            .map_or((0, at(0)), |(s, raw)| (raw.len() as u64, at(*s)));
        zuis_core::Stat {
            size,
            modified: self.written.lock().expect("lock").unwrap_or(modified),
            kind: zuis_core::FileType::File,
        }
    }
}

#[async_trait::async_trait]
impl zuis_core::BotFiles for Saved {
    async fn realpath(&self, path: &std::path::Path) -> Result<PathBuf, zuis_core::FilesError> {
        Ok(path.to_owned())
    }

    async fn stat(&self, path: &std::path::Path) -> Result<zuis_core::Stat, zuis_core::FilesError> {
        use zuis_core::{FileType, FilesError, Stat};
        if let Some((config, id)) = Self::transcript(path) {
            self.asked.lock().expect("lock").push(config.clone());
            return if self.here(&config, &id) {
                Ok(self.file(&id))
            } else {
                Err(FilesError::NotFound)
            };
        }
        if let Some(label) = Self::label(path) {
            let logs = self.logs.lock().expect("lock");
            let log = logs.get(&label).ok_or(FilesError::NotFound)?;
            return Ok(Stat {
                size: log.len() as u64,
                modified: std::time::UNIX_EPOCH,
                kind: FileType::File,
            });
        }
        Err(FilesError::NotFound)
    }

    async fn list(
        &self,
        path: &std::path::Path,
    ) -> Result<Vec<zuis_core::Entry>, zuis_core::FilesError> {
        let ids: Vec<String> = self.saved.lock().expect("lock").keys().cloned().collect();
        let config = path
            .components()
            .take_while(|c| c.as_os_str() != "projects")
            .collect::<PathBuf>();
        Ok(ids
            .into_iter()
            .filter(|id| self.here(&config, id))
            .map(|id| zuis_core::Entry {
                stat: self.file(&id),
                name: format!("{id}.jsonl"),
            })
            .collect())
    }

    async fn read(
        &self,
        path: &std::path::Path,
        offset: u64,
        max: u64,
    ) -> Result<Vec<u8>, zuis_core::FilesError> {
        use zuis_core::FilesError;
        let whole = if let Some((_, id)) = Self::transcript(path) {
            let saved = self.saved.lock().expect("lock");
            saved.get(&id).ok_or(FilesError::NotFound)?.1.clone()
        } else if let Some(label) = Self::label(path) {
            let slow = self.slow.lock().expect("lock").clone();
            if let Some((who, wait)) = slow
                && label.contains(&who)
            {
                tokio::time::sleep(wait).await;
            }
            self.logs
                .lock()
                .expect("lock")
                .get(&label)
                .cloned()
                .ok_or(FilesError::NotFound)?
        } else {
            return Err(FilesError::NotFound);
        };
        let bytes = whole.as_bytes();
        let from = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let to = from
            .saturating_add(usize::try_from(max).unwrap_or(usize::MAX))
            .min(bytes.len());
        Ok(bytes[from..to].to_vec())
    }

    async fn clear_hook_log(&self, path: &std::path::Path) -> Result<(), zuis_core::FilesError> {
        let label = Self::label(path)
            .ok_or_else(|| zuis_core::FilesError::Denied("not a hook log".into()))?;
        self.logs.lock().expect("lock").insert(label, String::new());
        Ok(())
    }
}

pub fn world() -> World {
    world_with(None)
}

/// A world whose core records each message it is given in the send log.
pub fn logged() -> (World, Arc<MemoryLog>) {
    let log = Arc::new(MemoryLog::default());
    (world_with(Some(log.clone())), log)
}

/// What the send log was told, in order.
#[derive(Default)]
pub struct MemoryLog(pub Mutex<Vec<SendRecord>>);

#[async_trait::async_trait]
impl SendLog for MemoryLog {
    async fn record(&self, record: SendRecord) {
        self.0.lock().expect("log").push(record);
    }
}

impl MemoryLog {
    pub fn rows(&self) -> Vec<SendRecord> {
        self.0.lock().expect("log").clone()
    }
}

/// The Local runtime of the tests: the world's fake engine, its homes and files.
pub struct TestLocal {
    /// The programs `check_command` was asked about, and what it answers.
    pub checked: Mutex<Vec<String>>,
    pub command_error: Mutex<Option<CoreError>>,
    /// What `agent_env` gives.
    pub agent_env: Mutex<zuis_core::AgentEnv>,
    /// What `agent_home` gives.
    pub agent_home: Mutex<Option<std::path::PathBuf>>,
    /// The profile the last start was given.
    pub started_with: Mutex<Option<zuis_core::ProfileName>>,
    /// Whether the last start said the profile sets the config folder.
    pub started_explicit: Mutex<bool>,
    /// What `status` says; `Running` when unset.
    pub status: Mutex<Option<zuis_core::RuntimeStatus>>,
    pub engine: Arc<FakeEngine>,
    pub homes: Arc<dyn HomeMaker>,
    pub files: Arc<dyn zuis_core::BotFiles>,
    /// If the files are `Saved`, a destroyed bot's hook log goes from them.
    pub saved: Option<Arc<Saved>>,
    /// The bots `destroy` was called for.
    pub destroyed: Mutex<Vec<String>>,
    /// The folder of the hook logs.
    pub logs: PathBuf,
}

#[async_trait::async_trait]
impl zuis_core::Runtime for TestLocal {
    fn name(&self) -> zuis_core::RuntimeName {
        zuis_core::RuntimeName::local()
    }
    fn sandboxed(&self) -> bool {
        false
    }
    fn run_as(&self) -> zuis_core::RunAs {
        zuis_core::RunAs {
            uid: Some(0),
            same_user: Some(true),
            user_namespace: zuis_core::UserNamespace::None,
        }
    }
    fn engine_kind(&self) -> Option<zuis_core::terminal::EngineKind> {
        Some(zuis_core::terminal::TerminalEngine::kind(&*self.engine))
    }
    async fn provision(
        &self,
        new: &zuis_core::NewBot<'_>,
    ) -> Result<zuis_core::Provisioned, CoreError> {
        let home = self
            .homes
            .create(new.bot, new.home.clone(), new.instruction_file)?;
        Ok(zuis_core::Provisioned { home, boxed: None })
    }
    async fn check_command(
        &self,
        _bot: &zuis_core::BotRef<'_>,
        command: &str,
    ) -> Result<(), CoreError> {
        self.checked.lock().expect("lock").push(command.to_owned());
        self.command_error
            .lock()
            .expect("lock")
            .clone()
            .map_or(Ok(()), Err)
    }
    fn agent_home(&self) -> Option<std::path::PathBuf> {
        self.agent_home.lock().expect("lock").clone()
    }
    fn agent_env(
        &self,
        _bot: &zuis_core::BotRef<'_>,
        _profile: &zuis_core::ProfileName,
    ) -> Result<zuis_core::AgentEnv, CoreError> {
        Ok(self.agent_env.lock().expect("lock").clone())
    }
    async fn start(
        &self,
        _bot: &zuis_core::BotRef<'_>,
        ctx: &zuis_core::StartContext,
    ) -> Result<(), CoreError> {
        // Like a runtime whose place was removed: it says what is missing.
        if let Some(zuis_core::RuntimeStatus::Gone(missing)) = *self.status.lock().expect("lock") {
            return Err(CoreError::new(
                zuis_core::ErrorCode::RuntimeGone,
                format!("the {missing:?} of {} is gone", _bot.bot),
            ));
        }
        *self.started_with.lock().expect("lock") = ctx.profile.clone();
        *self.started_explicit.lock().expect("lock") = ctx.config_explicit;
        zuis_core::terminal::TerminalEngine::ensure_running(&*self.engine)
            .await
            .map_err(zuis_core::terminal::engine_error)
    }
    async fn stop(&self, _bot: &zuis_core::BotRef<'_>) -> Result<(), CoreError> {
        Ok(())
    }
    async fn destroy(
        &self,
        bot: &zuis_core::BotRef<'_>,
    ) -> Result<Option<zuis_core::Leftover>, CoreError> {
        self.destroyed
            .lock()
            .expect("lock")
            .push(bot.bot.to_string());
        if let Some(saved) = &self.saved {
            saved.logs.lock().expect("lock").remove(&bot.label.0);
        }
        Ok(None)
    }
    async fn status(&self, _bot: &zuis_core::BotRef<'_>) -> zuis_core::RuntimeStatus {
        self.status
            .lock()
            .expect("lock")
            .unwrap_or(zuis_core::RuntimeStatus::Running)
    }
    async fn engine(
        &self,
        bot: &zuis_core::BotRef<'_>,
    ) -> Result<Arc<dyn zuis_core::terminal::TerminalEngine>, zuis_core::terminal::EngineError>
    {
        if bot.engine == zuis_core::terminal::TerminalEngine::kind(&*self.engine) {
            Ok(self.engine.clone())
        } else {
            Err(zuis_core::terminal::EngineError::NotFound)
        }
    }
    async fn files(
        &self,
        _bot: &zuis_core::BotRef<'_>,
    ) -> Result<Arc<dyn zuis_core::BotFiles>, zuis_core::terminal::EngineError> {
        Ok(self.files.clone())
    }
    async fn sessions(
        &self,
        _bot: &zuis_core::BotRef<'_>,
        kind: &Arc<dyn zuis_core::terminal::AgentKind>,
    ) -> Result<Option<Arc<dyn zuis_core::terminal::SessionStore>>, zuis_core::terminal::EngineError>
    {
        Ok(kind.sessions())
    }
    fn hook_log_dir(&self, _bot: &zuis_core::BotRef<'_>) -> PathBuf {
        self.logs.clone()
    }
}

/// The set of runtimes of a test: the Local one over `files`.
pub fn local_set(
    engine: &Arc<FakeEngine>,
    homes: Arc<dyn HomeMaker>,
    files: Arc<dyn zuis_core::BotFiles>,
) -> (Arc<zuis_core::RuntimeSet>, Arc<TestLocal>) {
    let local = Arc::new(TestLocal {
        checked: Mutex::default(),
        command_error: Mutex::default(),
        agent_env: Mutex::default(),
        agent_home: Mutex::default(),
        started_with: Mutex::default(),
        started_explicit: Mutex::default(),
        status: Mutex::default(),
        engine: engine.clone(),
        homes,
        files,
        saved: None,
        destroyed: Mutex::default(),
        logs: PathBuf::from(LOGS),
    });
    (
        Arc::new(zuis_core::RuntimeSet::new(vec![local.clone()])),
        local,
    )
}

impl World {
    /// The runtimes over `files`, with this world's engine and homes.
    pub fn runtimes(&self, files: Arc<dyn zuis_core::BotFiles>) -> Arc<zuis_core::RuntimeSet> {
        local_set(&self.engine, self.homes.clone(), files).0
    }

    /// The runtimes over `files`, with the hook logs in `logs`.
    pub fn runtimes_in(
        &self,
        files: Arc<dyn zuis_core::BotFiles>,
        logs: PathBuf,
    ) -> Arc<zuis_core::RuntimeSet> {
        let local = Arc::new(TestLocal {
            checked: Mutex::default(),
            command_error: Mutex::default(),
            agent_env: Mutex::default(),
            agent_home: Mutex::default(),
            started_with: Mutex::default(),
            started_explicit: Mutex::default(),
            status: Mutex::default(),
            engine: self.engine.clone(),
            homes: self.homes.clone(),
            files,
            saved: None,
            destroyed: Mutex::default(),
            logs,
        });
        Arc::new(zuis_core::RuntimeSet::new(vec![local]))
    }

    /// The runtimes over a `Saved` that goes with a destroyed bot's hook log.
    pub fn runtimes_saved(
        &self,
        files: Arc<Saved>,
    ) -> (Arc<zuis_core::RuntimeSet>, Arc<TestLocal>) {
        let local = Arc::new(TestLocal {
            checked: Mutex::default(),
            command_error: Mutex::default(),
            agent_env: Mutex::default(),
            agent_home: Mutex::default(),
            started_with: Mutex::default(),
            started_explicit: Mutex::default(),
            status: Mutex::default(),
            engine: self.engine.clone(),
            homes: self.homes.clone(),
            files: files.clone(),
            saved: Some(files),
            destroyed: Mutex::default(),
            logs: PathBuf::from(LOGS),
        });
        (
            Arc::new(zuis_core::RuntimeSet::new(vec![local.clone()])),
            local,
        )
    }
}

fn world_with(log: Option<Arc<MemoryLog>>) -> World {
    let engine = Arc::new(FakeEngine::default());
    let registry = Arc::new(MemoryRegistry::default());
    let homes = Arc::new(MemoryHomes::default());
    let kinds = kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let (runtimes, _) = local_set(&engine, homes.clone(), Arc::new(Saved::everything()));
    let agent = TerminalAgent::new(runtimes.clone(), kinds).with_host(Host {
        user_home: "/".into(),
        env: Vec::new(),
    });
    let core = Core::new(
        registry.clone(),
        runtimes,
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    let core = match log {
        Some(log) => core.with_send_log(log),
        None => core,
    };
    World {
        engine,
        registry,
        homes,
        core,
    }
}

/// A world over the runtimes `make` builds from this world's engine and homes,
/// with a store for runner tokens if one is given.
pub fn world_over(
    make: impl FnOnce(&Arc<FakeEngine>, &Arc<MemoryHomes>) -> Arc<zuis_core::RuntimeSet>,
    tokens: Option<Arc<dyn zuis_core::RunnerTokens>>,
) -> World {
    let engine = Arc::new(FakeEngine::default());
    let registry = Arc::new(MemoryRegistry::default());
    let homes = Arc::new(MemoryHomes::default());
    let kinds = kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let runtimes = make(&engine, &homes);
    let mut agent = TerminalAgent::new(runtimes.clone(), kinds).with_host(Host {
        user_home: "/".into(),
        env: Vec::new(),
    });
    if let Some(tokens) = tokens {
        agent = agent.with_runner_tokens(tokens);
    }
    let core = Core::new(
        registry.clone(),
        runtimes,
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    World {
        engine,
        registry,
        homes,
        core,
    }
}

impl World {
    pub async fn run(&self, command: Command) -> Result<CommandOutput, CoreError> {
        let context = Context {
            caller: Caller::Local,
        };
        self.core.execute(&context, command).await
    }

    pub async fn run_as(
        &self,
        caller: Caller,
        command: Command,
    ) -> Result<CommandOutput, CoreError> {
        self.core.execute(&Context { caller }, command).await
    }

    pub async fn create(&self, bot: &str, profile: &str) -> Result<CommandOutput, CoreError> {
        self.run(Command::CreateBot {
            bot: name(bot),
            profile: ProfileName::new(profile).expect("profile"),
            home: None,
            runtime: None,
        })
        .await
    }

    /// A created bot whose record says it was started once.
    pub async fn started(&self, bot: &str) {
        self.create(bot, "claude").await.expect("create");
        let mut binding = self.record(bot);
        binding.lifecycle = Lifecycle::Started;
        binding.epoch = 1;
        self.registry.save(&binding).expect("save");
        self.engine.forget();
    }

    pub fn record(&self, bot: &str) -> Binding {
        self.registry.get(&name(bot)).expect("record")
    }

    pub fn label(&self, bot: &str) -> String {
        let AgentBinding::Terminal(terminal) = self.record(bot).agent else {
            panic!("not a terminal bot");
        };
        terminal.label.0
    }

    pub async fn send(&self, bot: &str, text: &str) -> Result<CommandOutput, CoreError> {
        self.run(Command::SendMessage {
            bot: name(bot),
            text: text.into(),
            from_bot: None,
            mode: None,
        })
        .await
    }

    pub async fn keys(
        &self,
        bot: &str,
        keys: &[Key],
        epoch: Option<u32>,
    ) -> Result<CommandOutput, CoreError> {
        self.run(Command::SendKeys {
            bot: name(bot),
            keys: keys.iter().copied().map(Input::Key).collect(),
            epoch,
        })
        .await
    }

    pub async fn view(&self, bot: &str) -> BotView {
        match self.run(Command::GetBot { bot: name(bot) }).await {
            Ok(CommandOutput::Bot(view)) => view,
            other => panic!("not a bot: {other:?}"),
        }
    }
}

pub fn code(result: Result<CommandOutput, CoreError>) -> ErrorCode {
    result.expect_err("an error").code
}

/// A second kind of agent: no sessions, no flags, no config directory.
pub struct Other;

impl AgentKind for Other {
    fn name(&self) -> &'static str {
        "other"
    }

    fn process(&self) -> &'static str {
        "other"
    }

    fn engine_agent(&self) -> Option<&'static str> {
        Some("other")
    }

    fn instruction_file(&self) -> &'static str {
        "AGENTS.md"
    }

    fn builtin_profile(&self) -> Option<BuiltinProfile> {
        Some(BuiltinProfile {
            name: "other",
            command: "other",
            description: "Other",
        })
    }

    fn launch(&self, input: &LaunchInput) -> Result<Launch, CoreError> {
        if !matches!(input.conversation, Conversation::New(_)) {
            return Err(CoreError::new(ErrorCode::Unsupported, "no sessions"));
        }
        Ok(Launch {
            argv: input.profile.argv.clone(),
            env: input.profile.env.clone(),
            session: None,
        })
    }
}

/// zuisd's own environment, with or without a config directory variable.
pub fn env(config_dir: Option<String>) -> Vec<(String, String)> {
    let var = |dir| ("CLAUDE_CONFIG_DIR".to_owned(), dir);
    config_dir.into_iter().map(var).collect()
}

/// Claude Code and [`Other`].
pub fn kinds_for() -> KindTable {
    KindTable::new(vec![Arc::new(ClaudeCode::new()), Arc::new(Other)])
}

/// For a test that does not look at saved conversations.
pub fn kinds() -> KindTable {
    KindTable::new(vec![Arc::new(ClaudeCode::new()), Arc::new(Other)])
}
