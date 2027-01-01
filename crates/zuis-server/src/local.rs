//! The Local runtime (@ref CORE-11): the bot runs on this machine, in the terminal
//! engine of zuisd, and its files are read on this disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use zuis_botfiles::DiskFiles;
use zuis_core::terminal::{AgentKind, EngineError, EngineKind, SessionStore, TerminalEngine};
use zuis_core::{
    BotFiles, BotName, BotRef, CoreError, HomeMaker, NewBot, Provisioned, RunAs, Runtime,
    RuntimeName, RuntimeStatus, StartContext,
};

/// What was made of the files of one bot, and for what.
struct Kept {
    home: PathBuf,
    config_dir: Option<PathBuf>,
    files: Arc<DiskFiles>,
}

pub struct LocalRuntime {
    engines: Vec<Arc<dyn TerminalEngine>>,
    homes: Arc<dyn HomeMaker>,
    /// The folder of the hook logs: `node/state/sessions`.
    hook_logs: PathBuf,
    files: Mutex<HashMap<BotName, Kept>>,
}

impl LocalRuntime {
    /// The first engine gets new bots.
    pub fn new(
        engines: Vec<Arc<dyn TerminalEngine>>,
        homes: Arc<dyn HomeMaker>,
        hook_logs: PathBuf,
    ) -> Self {
        Self {
            engines,
            homes,
            hook_logs,
            files: Mutex::default(),
        }
    }

    fn engine_of(&self, kind: EngineKind) -> Option<&Arc<dyn TerminalEngine>> {
        self.engines.iter().find(|e| e.kind() == kind)
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, HashMap<BotName, Kept>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl Runtime for LocalRuntime {
    fn name(&self) -> RuntimeName {
        RuntimeName::local()
    }

    fn sandboxed(&self) -> bool {
        false
    }

    fn run_as(&self) -> RunAs {
        RunAs {
            uid: Some(rustix::process::geteuid().as_raw()),
            same_user: Some(true),
            user_namespace: zuis_core::UserNamespace::None,
        }
    }

    fn engine_kind(&self) -> Option<EngineKind> {
        self.engines.first().map(|e| e.kind())
    }

    async fn provision(&self, new: &NewBot<'_>) -> Result<Provisioned, CoreError> {
        let home = self
            .homes
            .create(new.bot, new.home.clone(), new.instruction_file)?;
        Ok(Provisioned { home, boxed: None })
    }

    /// Brings the engine's server up if it is not (@ref HERDR-3). The runner token
    /// is for a runtime with a runner and is not used here.
    async fn start(&self, bot: &BotRef<'_>, ctx: &StartContext) -> Result<(), CoreError> {
        let engine = self.engine_of(bot.engine).ok_or_else(|| {
            CoreError::new(
                zuis_core::ErrorCode::EngineUnavailable,
                format!("no engine {}", bot.engine.0),
            )
        })?;
        engine
            .ensure_running()
            .await
            .map_err(zuis_core::terminal::engine_error)?;
        // A start that cannot record it goes on: the agent asks (@ref SERVER-11).
        if let Some(trust) = ctx.trust.clone() {
            let home = bot.home.to_owned();
            let file = trust.path.display().to_string();
            let written =
                tokio::task::spawn_blocking(move || zuis_botfiles::record_trust(&trust, &home));
            if let Err(why) = written.await.unwrap_or_else(|e| Err(e.to_string())) {
                eprintln!("zuisd: trust not recorded in {file}: {why}");
            }
        }
        Ok(())
    }

    /// The agent is stopped by the provider (@ref CORE-6); there is no place to stop.
    async fn stop(&self, _bot: &BotRef<'_>) -> Result<(), CoreError> {
        Ok(())
    }

    /// Lets go of what was made for the bot: its hook log, and what is kept of
    /// its files. The home stays (@ref PRN-10).
    async fn destroy(&self, bot: &BotRef<'_>) -> Result<Option<zuis_core::Leftover>, CoreError> {
        self.kept().remove(bot.bot);
        let log = self.hook_logs.join(format!("{}.jsonl", bot.label.0));
        let removed = tokio::task::spawn_blocking(move || std::fs::remove_file(log))
            .await
            .map_err(|e| CoreError::new(zuis_core::ErrorCode::Internal, e.to_string()))?;
        match removed {
            Ok(()) => Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(CoreError::new(
                zuis_core::ErrorCode::Internal,
                format!("the hook log could not be removed: {e}"),
            )),
        }
    }

    /// There is no place apart from this machine to ask about: whether the
    /// agent runs is the engine's to say (@ref CORE-3).
    async fn status(&self, _bot: &BotRef<'_>) -> RuntimeStatus {
        RuntimeStatus::Running
    }

    async fn engine(&self, bot: &BotRef<'_>) -> Result<Arc<dyn TerminalEngine>, EngineError> {
        self.engine_of(bot.engine)
            .cloned()
            .ok_or(EngineError::NotFound)
    }

    /// The home and the config directory of the agent, and the folder of the
    /// hook logs: nothing else. Made once for a bot, and again when the config
    /// directory changes.
    async fn files(&self, bot: &BotRef<'_>) -> Result<Arc<dyn BotFiles>, EngineError> {
        if let Some(kept) = self.kept().get(bot.bot)
            && kept.home == bot.home
            && kept.config_dir.as_deref() == bot.config_dir
        {
            return Ok(kept.files.clone());
        }
        let roots = [Some(bot.home), bot.config_dir]
            .into_iter()
            .flatten()
            .map(Path::to_owned);
        let files = Arc::new(DiskFiles::new(roots, self.hook_logs.clone()));
        self.kept().insert(
            bot.bot.clone(),
            Kept {
                home: bot.home.to_owned(),
                config_dir: bot.config_dir.map(Path::to_owned),
                files: files.clone(),
            },
        );
        Ok(files)
    }

    async fn sessions(
        &self,
        _bot: &BotRef<'_>,
        kind: &Arc<dyn AgentKind>,
    ) -> Result<Option<Arc<dyn SessionStore>>, EngineError> {
        Ok(kind.sessions())
    }

    fn hook_log_dir(&self, _bot: &BotRef<'_>) -> PathBuf {
        self.hook_logs.clone()
    }
}
