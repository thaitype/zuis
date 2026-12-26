//! A terminal engine, a registry and homes that live in memory.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use zuis_claude::{ClaudeCode, SessionFiles};
use zuis_core::Teams;
use zuis_core::terminal::{
    AgentKind, BotLabel, BuiltinProfile, Conversation, EngineError, EngineInfo, EngineKind, Found,
    Host, KindTable, Launch, LaunchInput, SessionRef, SessionSpec, StateHint, TerminalAgent,
    TerminalEngine, builtin_profiles, resolve_profile,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, BotView, Caller, Command, CommandOutput, Context,
    Core, CoreError, ErrorCode, HomeMaker, Input, Key, Lifecycle, PaneSize, Profile, ProfileInfo,
    ProfileName, ProfileSet, ProfileSpec, ProfileStore, ScreenRequest, ScreenText, SendLog,
    SendRecord,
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
    pub slow_label: Option<String>,
    /// What `find` answers once text was submitted.
    pub after_submit: Option<Vec<Found>>,
    pub specs: Vec<SessionSpec>,
    pub submitted: Vec<String>,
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

    async fn send_keys(&self, _session: &SessionRef, _keys: &[Input]) -> Result<(), EngineError> {
        let mut script = self.script();
        script.calls.push("keys".into());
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
        self.script().calls.push("peek".into());
        Ok(ScreenText {
            text: self
                .script()
                .screen
                .clone()
                .unwrap_or_else(|| "screen".into()),
            size: request.size.then_some(PaneSize { cols: 80, rows: 24 }),
        })
    }
}

#[derive(Default)]
pub struct MemoryRegistry(pub Mutex<BTreeMap<BotName, Binding>>, Mutex<Teams>);

impl BotRegistry for MemoryRegistry {
    fn get(&self, bot: &BotName) -> Option<Binding> {
        self.0.lock().expect("registry").get(bot).cloned()
    }

    fn list(&self) -> Vec<Binding> {
        self.0.lock().expect("registry").values().cloned().collect()
    }

    fn save(&self, binding: &Binding) -> Result<(), CoreError> {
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

/// Every conversation was saved.
struct AllSaved;

impl SessionFiles for AllSaved {
    fn exists(&self, _: &std::path::Path, _: &std::path::Path, _: &str) -> bool {
        true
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

fn world_with(log: Option<Arc<MemoryLog>>) -> World {
    let engine = Arc::new(FakeEngine::default());
    let registry = Arc::new(MemoryRegistry::default());
    let homes = Arc::new(MemoryHomes::default());
    let kinds = kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let agent = TerminalAgent::new(vec![engine.clone()], kinds).with_host(Host {
        user_home: "/".into(),
        env: Vec::new(),
    });
    let core = Core::new(
        registry.clone(),
        homes.clone(),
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

/// Claude Code over `files`, and [`Other`].
pub fn kinds_with(files: Arc<dyn SessionFiles>) -> KindTable {
    KindTable::new(vec![
        Arc::new(ClaudeCode::with_files(files)),
        Arc::new(Other),
    ])
}

/// zuisd's own environment, with or without a config directory variable.
pub fn env(config_dir: Option<String>) -> Vec<(String, String)> {
    let var = |dir| ("CLAUDE_CONFIG_DIR".to_owned(), dir);
    config_dir.into_iter().map(var).collect()
}

/// For a test that does not look at saved conversations.
pub fn kinds() -> KindTable {
    kinds_with(Arc::new(AllSaved))
}
