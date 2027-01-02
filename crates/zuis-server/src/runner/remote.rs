//! The terminal, the files and the readers of a bot, as they are reached
//! through its runner.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use zuis_core::terminal::{
    AgentKind, BotLabel, EngineError, EngineInfo, EngineKind, Found, SessionRef, SessionSpec,
    SessionStore, TerminalEngine, Where,
};
use zuis_core::{
    BotFiles, BotName, CoreError, Entry, FilesError, Input, PaneSize, ScreenRequest, ScreenText,
    SessionSummary, Stat, Transcript, Window,
};
use zuis_runner_proto::body::{WireScreen, WireStat, WireWhere};
use zuis_runner_proto::calls::{
    CheckRes, CurrentReq, Empty, FilesClearHookLog, FilesList, FilesRead, FilesRealpath, FilesStat,
    FindReq, PathReq, PeekReq, ReadReq, ResizeReq, SendKeysReq, SessionAt, SessionCurrent,
    SessionExists, SessionId, SessionList, SessionReq, SessionResumable, SessionStamp,
    SessionTranscript, StartSessionReq, SubmitReq, TermCheck, TermEnsureRunning, TermFind,
    TermPeek, TermResize, TermSendKeys, TermStartSession, TermStopSession, TermSubmit,
    TranscriptReq,
};
use zuis_runner_proto::convert::path_text;
use zuis_runner_proto::{Code, decode_data};

use super::hub::{CallError, RunnerHub};

fn engine_error(error: CallError) -> EngineError {
    match error {
        CallError::Unavailable(why) => EngineError::Unavailable(why),
        CallError::Timeout => EngineError::Timeout,
        CallError::Lost => EngineError::Lost,
        CallError::Remote(body) => body.into_engine_error(),
    }
}

/// What the engine certainly did not take is told apart, since the queue types
/// that again. A runner that took the request and answered with something else
/// may have typed it.
fn submit_error(error: CallError) -> EngineError {
    match error {
        CallError::Remote(body) => match body.code {
            Code::EngineUnavailable
            | Code::EngineNoServer
            | Code::EngineNotFound
            | Code::EngineRejected
            | Code::EngineTimeout
            | Code::EngineLost => body.into_engine_error(),
            _ => EngineError::Lost,
        },
        other => engine_error(other),
    }
}

fn files_error(error: CallError) -> FilesError {
    match error {
        CallError::Unavailable(why) => FilesError::Unavailable(why),
        CallError::Timeout => FilesError::Unavailable("the runner did not answer".into()),
        CallError::Lost => FilesError::Unavailable("the runner went away".into()),
        CallError::Remote(body) => body.into_files_error(),
    }
}

fn core_error(error: CallError) -> CoreError {
    match error {
        CallError::Unavailable(why) => CoreError::new(zuis_core::ErrorCode::EngineUnavailable, why),
        CallError::Timeout | CallError::Lost => CoreError::new(
            zuis_core::ErrorCode::EngineUnavailable,
            "the runner did not answer",
        ),
        CallError::Remote(body) => body.into_core_error(),
    }
}

/// The terminal engine of a bot, in its runner.
pub struct RemoteEngine {
    hub: Arc<RunnerHub>,
    bot: BotName,
}

impl RemoteEngine {
    pub fn new(hub: Arc<RunnerHub>, bot: BotName) -> Self {
        Self { hub, bot }
    }

    fn wait(&self) -> Duration {
        self.hub.timing().request
    }
}

#[async_trait]
impl TerminalEngine for RemoteEngine {
    fn kind(&self) -> EngineKind {
        EngineKind("herdr")
    }

    async fn check(&self) -> Result<EngineInfo, EngineError> {
        let CheckRes { version } = self
            .hub
            .call::<TermCheck>(&self.bot, &Empty {}, self.wait())
            .await
            .map_err(engine_error)?;
        Ok(EngineInfo { version })
    }

    async fn ensure_running(&self) -> Result<(), EngineError> {
        self.hub
            .call::<TermEnsureRunning>(&self.bot, &Empty {}, self.wait())
            .await
            .map(|Empty {}| ())
            .map_err(engine_error)
    }

    async fn find(&self, label: &BotLabel) -> Result<Vec<Found>, EngineError> {
        let found = self
            .hub
            .call::<TermFind>(
                &self.bot,
                &FindReq {
                    label: label.0.clone(),
                },
                self.wait(),
            )
            .await
            .map_err(engine_error)?;
        Ok(found.found.into_iter().map(Found::from).collect())
    }

    async fn start_session(&self, spec: &SessionSpec) -> Result<Found, EngineError> {
        let found = self
            .hub
            .call::<TermStartSession>(
                &self.bot,
                &StartSessionReq { spec: spec.into() },
                self.wait(),
            )
            .await
            .map_err(engine_error)?;
        Ok(found.into())
    }

    async fn stop_session(&self, session: &SessionRef) -> Result<(), EngineError> {
        self.hub
            .call::<TermStopSession>(
                &self.bot,
                &SessionReq {
                    session: session.0.clone(),
                },
                self.wait(),
            )
            .await
            .map(|Empty {}| ())
            .map_err(engine_error)
    }

    async fn submit(&self, session: &SessionRef, text: &str) -> Result<(), EngineError> {
        self.hub
            .call::<TermSubmit>(
                &self.bot,
                &SubmitReq {
                    session: session.0.clone(),
                    text: text.to_owned(),
                },
                self.wait(),
            )
            .await
            .map(|Empty {}| ())
            .map_err(submit_error)
    }

    async fn send_keys(&self, session: &SessionRef, keys: &[Input]) -> Result<(), EngineError> {
        self.hub
            .call::<TermSendKeys>(
                &self.bot,
                &SendKeysReq {
                    session: session.0.clone(),
                    keys: keys.iter().map(Into::into).collect(),
                },
                self.wait(),
            )
            .await
            .map(|Empty {}| ())
            .map_err(engine_error)
    }

    async fn resize(&self, session: &SessionRef, size: PaneSize) -> Result<(), EngineError> {
        self.hub
            .call::<TermResize>(
                &self.bot,
                &ResizeReq {
                    session: session.0.clone(),
                    size: size.into(),
                },
                self.wait(),
            )
            .await
            .map(|Empty {}| ())
            .map_err(engine_error)
    }

    async fn peek(
        &self,
        session: &SessionRef,
        request: &ScreenRequest,
    ) -> Result<ScreenText, EngineError> {
        let screen: WireScreen = self
            .hub
            .call::<TermPeek>(
                &self.bot,
                &PeekReq {
                    session: session.0.clone(),
                    request: (*request).into(),
                },
                self.wait(),
            )
            .await
            .map_err(engine_error)?;
        Ok(screen.into())
    }
}

/// The files of a bot, in its runner.
pub struct RemoteFiles {
    hub: Arc<RunnerHub>,
    bot: BotName,
}

impl RemoteFiles {
    pub fn new(hub: Arc<RunnerHub>, bot: BotName) -> Self {
        Self { hub, bot }
    }

    fn wait(&self) -> Duration {
        self.hub.timing().request
    }

    fn at(path: &Path) -> PathReq {
        PathReq {
            path: path_text(path),
        }
    }
}

#[async_trait]
impl BotFiles for RemoteFiles {
    async fn realpath(&self, path: &Path) -> Result<PathBuf, FilesError> {
        let got = self
            .hub
            .call::<FilesRealpath>(&self.bot, &Self::at(path), self.wait())
            .await
            .map_err(files_error)?;
        Ok(PathBuf::from(got.path))
    }

    async fn stat(&self, path: &Path) -> Result<Stat, FilesError> {
        let got: WireStat = self
            .hub
            .call::<FilesStat>(&self.bot, &Self::at(path), self.wait())
            .await
            .map_err(files_error)?;
        Ok(got.into())
    }

    async fn list(&self, path: &Path) -> Result<Vec<Entry>, FilesError> {
        let got = self
            .hub
            .call::<FilesList>(&self.bot, &Self::at(path), self.wait())
            .await
            .map_err(files_error)?;
        Ok(got.entries.into_iter().map(Entry::from).collect())
    }

    async fn read(&self, path: &Path, offset: u64, max: u64) -> Result<Vec<u8>, FilesError> {
        if max > zuis_runner_proto::MAX_READ {
            return Err(FilesError::TooLarge {
                asked: max,
                cap: zuis_runner_proto::MAX_READ,
            });
        }
        let got = self
            .hub
            .call::<FilesRead>(
                &self.bot,
                &ReadReq {
                    path: path_text(path),
                    offset,
                    max,
                },
                self.wait(),
            )
            .await
            .map_err(files_error)?;
        decode_data(&got.data).map_err(|e| FilesError::Io(e.to_string()))
    }

    async fn clear_hook_log(&self, path: &Path) -> Result<(), FilesError> {
        self.hub
            .call::<FilesClearHookLog>(&self.bot, &Self::at(path), self.wait())
            .await
            .map(|Empty {}| ())
            .map_err(files_error)
    }
}

/// The readers of a bot's conversations, run in its runner. The kind's own
/// store here only says what the hook log is.
pub struct RemoteSessions {
    hub: Arc<RunnerHub>,
    bot: BotName,
    kind: Arc<dyn AgentKind>,
    local: Option<Arc<dyn SessionStore>>,
    hook_log: PathBuf,
}

impl RemoteSessions {
    pub fn new(
        hub: Arc<RunnerHub>,
        bot: BotName,
        kind: Arc<dyn AgentKind>,
        hook_log: PathBuf,
    ) -> Self {
        let local = kind.sessions();
        Self {
            hub,
            bot,
            kind,
            local,
            hook_log,
        }
    }

    fn wait(&self) -> Duration {
        self.hub.timing().request
    }

    fn at(&self, at: &Where<'_>) -> WireWhere {
        WireWhere {
            agent: self.kind.name().to_owned(),
            home: path_text(at.home),
            config_dir: at.config_dir.map(path_text),
            hook_log: Some(path_text(&self.hook_log)),
        }
    }
}

#[async_trait]
impl SessionStore for RemoteSessions {
    async fn exists(&self, at: Where<'_>, id: &str) -> bool {
        let request = SessionId {
            at: self.at(&at),
            id: id.to_owned(),
        };
        self.hub
            .call::<SessionExists>(&self.bot, &request, self.wait())
            .await
            .is_ok_and(|r| r.exists)
    }

    async fn list(&self, at: Where<'_>) -> Vec<SessionSummary> {
        let request = SessionAt { at: self.at(&at) };
        match self
            .hub
            .call::<SessionList>(&self.bot, &request, self.wait())
            .await
        {
            Ok(got) => got
                .sessions
                .into_iter()
                .filter_map(|s| s.into_core().ok())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    async fn transcript(
        &self,
        at: Where<'_>,
        id: &str,
        window: Window,
    ) -> Result<Transcript, CoreError> {
        let request = TranscriptReq {
            at: self.at(&at),
            id: id.to_owned(),
            window: window.into(),
        };
        self.hub
            .call::<SessionTranscript>(&self.bot, &request, self.wait())
            .await
            .map(Transcript::from)
            .map_err(core_error)
    }

    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<(u64, SystemTime)> {
        let request = SessionId {
            at: self.at(&at),
            id: id.to_owned(),
        };
        let got = self
            .hub
            .call::<SessionStamp>(&self.bot, &request, self.wait())
            .await
            .ok()?;
        got.stamp.map(|s| (s.size, s.modified.into()))
    }

    /// The runner reads its own hook log, so the text `_log` is not used.
    async fn current(
        &self,
        at: Where<'_>,
        _log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        let request = CurrentReq {
            at: self.at(&at),
            stored: stored.map(str::to_owned),
        };
        self.hub
            .call::<SessionCurrent>(&self.bot, &request, self.wait())
            .await
            .ok()?
            .id
    }

    async fn resumable(
        &self,
        at: Where<'_>,
        _log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String> {
        let request = CurrentReq {
            at: self.at(&at),
            stored: stored.map(str::to_owned),
        };
        self.hub
            .call::<SessionResumable>(&self.bot, &request, self.wait())
            .await
            .ok()?
            .id
    }

    fn hook_log(&self) -> Option<&dyn zuis_core::terminal::HookLog> {
        self.local.as_ref()?.hook_log()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zuis_runner_proto::ErrorBody;

    /// Only an error the engine itself gave says that nothing was typed.
    #[test]
    fn an_answer_to_a_submit_that_is_not_the_engines_is_lost() {
        let of = |code| submit_error(CallError::Remote(ErrorBody::new(code, "why")));
        assert!(matches!(of(Code::Internal), EngineError::Lost));
        assert!(matches!(of(Code::FilesNotFound), EngineError::Lost));
        assert!(matches!(of(Code::EngineNotFound), EngineError::NotFound));
        assert!(matches!(
            of(Code::EngineUnavailable),
            EngineError::Unavailable(_)
        ));
    }
}
