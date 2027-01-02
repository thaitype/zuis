//! Turns each request of the node into a call of the engine, the files or the
//! agent's reader, and the result into an answer (@ref RUNNER-1).
//!
//! This is the one file of the runner that types into a pane or reads a
//! screen: a test of the runner's sources fails if `.submit(` or `.peek(`
//! appears in another.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use zuis_botfiles::DiskFiles;
use zuis_core::terminal::{
    BotLabel, KindTable, SessionRef, SessionSpec, SessionStore, TerminalEngine, Where,
};
use zuis_core::{BotFiles, Input};
use zuis_core::{TrustFile, TrustFormat};
use zuis_runner_proto::body::{WireFound, WireScreen, WireSession, WireTranscript, WireWhere};
use zuis_runner_proto::calls::*;
use zuis_runner_proto::{Call, Code, ErrorBody, Frame, Kind, encode_data};

use crate::prepare;

/// What a runner is, as the dispatcher needs it.
pub struct Setup {
    /// The one bot this runner has.
    pub bot: String,
    /// The home, inside the runtime: the only place a home may be.
    pub home: PathBuf,
    /// The folder the hook log is in.
    pub hook_dir: PathBuf,
    pub version: String,
}

pub struct Dispatcher {
    setup: Setup,
    engine: Arc<dyn TerminalEngine>,
    kinds: KindTable,
    /// The files, made again when `bot.prepare` names the agent's config
    /// directory.
    files: Mutex<Arc<DiskFiles>>,
}

fn bad(why: impl std::fmt::Display) -> ErrorBody {
    ErrorBody::new(Code::BadRequest, why.to_string())
}

fn eng(e: zuis_core::terminal::EngineError) -> ErrorBody {
    ErrorBody::from(&e)
}

fn fil(e: zuis_core::FilesError) -> ErrorBody {
    ErrorBody::from(&e)
}

impl Dispatcher {
    pub fn new(setup: Setup, engine: Arc<dyn TerminalEngine>, kinds: KindTable) -> Self {
        let files = Arc::new(DiskFiles::new([setup.home.clone()], setup.hook_dir.clone()));
        Self {
            setup,
            engine,
            kinds,
            files: Mutex::new(files),
        }
    }

    fn files(&self) -> Arc<DiskFiles> {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn bot(&self) -> &str {
        &self.setup.bot
    }

    pub fn version(&self) -> &str {
        &self.setup.version
    }

    pub fn engine_answers(&self) -> impl Future<Output = bool> + use<> {
        let engine = self.engine.clone();
        async move { engine.check().await.is_ok() }
    }

    /// The answer to a request of the node. A call for another bot is an
    /// `unknown_bot` error, whatever its group.
    pub async fn handle(&self, frame: &Frame) -> Frame {
        if frame.bot != self.setup.bot {
            return frame.fail(&ErrorBody::unknown_bot(&frame.bot));
        }
        match frame.kind {
            Kind::TermFind => answer::<TermFind, _>(frame, |r| self.find(r)).await,
            Kind::TermCheck => answer::<TermCheck, _>(frame, |_| self.check()).await,
            Kind::TermEnsureRunning => {
                answer::<TermEnsureRunning, _>(frame, |_| self.ensure_running()).await
            }
            Kind::TermStartSession => {
                answer::<TermStartSession, _>(frame, |r| self.start_session(r)).await
            }
            Kind::TermStopSession => {
                answer::<TermStopSession, _>(frame, |r| self.stop_session(r)).await
            }
            Kind::TermSubmit => answer::<TermSubmit, _>(frame, |r| self.submit(r)).await,
            Kind::TermSendKeys => answer::<TermSendKeys, _>(frame, |r| self.send_keys(r)).await,
            Kind::TermResize => answer::<TermResize, _>(frame, |r| self.resize(r)).await,
            Kind::TermPeek => answer::<TermPeek, _>(frame, |r| self.peek(r)).await,
            Kind::SessionExists => {
                answer::<SessionExists, _>(frame, |r| self.session_exists(r)).await
            }
            Kind::SessionList => answer::<SessionList, _>(frame, |r| self.session_list(r)).await,
            Kind::SessionTranscript => {
                answer::<SessionTranscript, _>(frame, |r| self.session_transcript(r)).await
            }
            Kind::SessionStamp => answer::<SessionStamp, _>(frame, |r| self.session_stamp(r)).await,
            Kind::SessionCurrent => {
                answer::<SessionCurrent, _>(frame, |r| self.session_current(r, false)).await
            }
            Kind::SessionResumable => {
                answer::<SessionResumable, _>(frame, |r| self.session_current(r, true)).await
            }
            Kind::FilesRealpath => answer::<FilesRealpath, _>(frame, |r| self.realpath(r)).await,
            Kind::FilesStat => answer::<FilesStat, _>(frame, |r| self.stat(r)).await,
            Kind::FilesList => answer::<FilesList, _>(frame, |r| self.list(r)).await,
            Kind::FilesRead => answer::<FilesRead, _>(frame, |r| self.read(r)).await,
            Kind::FilesClearHookLog => {
                answer::<FilesClearHookLog, _>(frame, |r| self.clear_hook_log(r)).await
            }
            Kind::BotProvision => answer::<BotProvision, _>(frame, |r| self.provision(r)).await,
            Kind::BotPrepare => answer::<BotPrepare, _>(frame, |r| self.prepare(r)).await,
            Kind::BotStatus => answer::<BotStatus, _>(frame, |_| self.status()).await,
            // What the runner itself sends, or what is not asked in 0.7.
            Kind::BotHello | Kind::BotSend | Kind::BotInterrupt | Kind::TermChanged => {
                frame.fail(&bad(format!(
                    "the runner does not take {} as a request",
                    frame.kind
                )))
            }
        }
    }

    // term.*

    async fn find(&self, r: FindReq) -> Result<FindRes, ErrorBody> {
        let found = self.engine.find(&BotLabel(r.label)).await.map_err(eng)?;
        Ok(FindRes {
            found: found.iter().map(WireFound::from).collect(),
        })
    }

    async fn check(&self) -> Result<CheckRes, ErrorBody> {
        let info = self.engine.check().await.map_err(eng)?;
        Ok(CheckRes {
            version: info.version,
        })
    }

    async fn ensure_running(&self) -> Result<Empty, ErrorBody> {
        self.engine.ensure_running().await.map_err(eng)?;
        Ok(Empty {})
    }

    async fn start_session(&self, r: StartSessionReq) -> Result<WireFound, ErrorBody> {
        let found = self
            .engine
            .start_session(&SessionSpec::from(r.spec))
            .await
            .map_err(eng)?;
        Ok(WireFound::from(&found))
    }

    async fn stop_session(&self, r: SessionReq) -> Result<Empty, ErrorBody> {
        self.engine
            .stop_session(&SessionRef(r.session))
            .await
            .map_err(eng)?;
        Ok(Empty {})
    }

    async fn submit(&self, r: SubmitReq) -> Result<Empty, ErrorBody> {
        self.engine
            .submit(&SessionRef(r.session), &r.text)
            .await
            .map_err(eng)?;
        Ok(Empty {})
    }

    async fn send_keys(&self, r: SendKeysReq) -> Result<Empty, ErrorBody> {
        let keys: Vec<Input> = r.keys.into_iter().map(Input::from).collect();
        self.engine
            .send_keys(&SessionRef(r.session), &keys)
            .await
            .map_err(eng)?;
        Ok(Empty {})
    }

    async fn resize(&self, r: ResizeReq) -> Result<Empty, ErrorBody> {
        self.engine
            .resize(&SessionRef(r.session), r.size.into())
            .await
            .map_err(eng)?;
        Ok(Empty {})
    }

    async fn peek(&self, r: PeekReq) -> Result<WireScreen, ErrorBody> {
        let screen = self
            .engine
            .peek(&SessionRef(r.session), &r.request.into())
            .await
            .map_err(eng)?;
        Ok(WireScreen::from(&screen))
    }

    // session.*

    /// The reader of the agent the bot runs, and where it looks.
    fn reader(&self, at: &WireWhere) -> Result<Arc<dyn SessionStore>, ErrorBody> {
        let kind = self
            .kinds
            .get(&at.agent)
            .ok_or_else(|| bad(format!("no agent kind {:?}", at.agent)))?;
        kind.sessions()
            .ok_or_else(|| bad(format!("{} saves no conversations", at.agent)))
    }

    async fn session_exists(&self, r: SessionId) -> Result<ExistsRes, ErrorBody> {
        let (store, files) = (self.reader(&r.at)?, self.files());
        let (home, config) = (
            PathBuf::from(&r.at.home),
            r.at.config_dir.map(PathBuf::from),
        );
        let at = Where {
            config_dir: config.as_deref(),
            home: &home,
            files: &*files,
        };
        Ok(ExistsRes {
            exists: store.exists(at, &r.id).await,
        })
    }

    async fn session_list(&self, r: SessionAt) -> Result<ListRes, ErrorBody> {
        let (store, files) = (self.reader(&r.at)?, self.files());
        let (home, config) = (
            PathBuf::from(&r.at.home),
            r.at.config_dir.map(PathBuf::from),
        );
        let at = Where {
            config_dir: config.as_deref(),
            home: &home,
            files: &*files,
        };
        Ok(ListRes {
            sessions: store.list(at).await.iter().map(WireSession::from).collect(),
        })
    }

    async fn session_transcript(&self, r: TranscriptReq) -> Result<WireTranscript, ErrorBody> {
        let (store, files) = (self.reader(&r.at)?, self.files());
        let (home, config) = (
            PathBuf::from(&r.at.home),
            r.at.config_dir.map(PathBuf::from),
        );
        let at = Where {
            config_dir: config.as_deref(),
            home: &home,
            files: &*files,
        };
        let transcript = store
            .transcript(at, &r.id, r.window.into())
            .await
            .map_err(|e| ErrorBody::from(&e))?;
        Ok(WireTranscript::from(&transcript))
    }

    async fn session_stamp(&self, r: SessionId) -> Result<StampRes, ErrorBody> {
        let (store, files) = (self.reader(&r.at)?, self.files());
        let (home, config) = (
            PathBuf::from(&r.at.home),
            r.at.config_dir.map(PathBuf::from),
        );
        let at = Where {
            config_dir: config.as_deref(),
            home: &home,
            files: &*files,
        };
        Ok(StampRes {
            stamp: store
                .stamp(at, &r.id)
                .await
                .map(|(size, modified)| StampOf {
                    size,
                    modified: modified.into(),
                }),
        })
    }

    /// `current` and `resumable` read the hook log themselves: the runner's
    /// own log is the one that counts.
    async fn session_current(&self, r: CurrentReq, resumable: bool) -> Result<IdRes, ErrorBody> {
        let (store, files) = (self.reader(&r.at)?, self.files());
        let (home, config) = (
            PathBuf::from(&r.at.home),
            r.at.config_dir.map(PathBuf::from),
        );
        let log = match (store.hook_log(), &r.at.hook_log) {
            (Some(hook), Some(path)) => hook.read(&*files, Path::new(path)).await,
            _ => None,
        };
        let at = Where {
            config_dir: config.as_deref(),
            home: &home,
            files: &*files,
        };
        let id = if resumable {
            store
                .resumable(at, log.as_deref(), r.stored.as_deref())
                .await
        } else {
            store.current(at, log.as_deref(), r.stored.as_deref()).await
        };
        Ok(IdRes { id })
    }

    // files.*

    async fn realpath(&self, r: PathReq) -> Result<PathRes, ErrorBody> {
        let path = self
            .files()
            .realpath(Path::new(&r.path))
            .await
            .map_err(fil)?;
        Ok(PathRes {
            path: path.to_string_lossy().into_owned(),
        })
    }

    async fn stat(&self, r: PathReq) -> Result<zuis_runner_proto::body::WireStat, ErrorBody> {
        let stat = self.files().stat(Path::new(&r.path)).await.map_err(fil)?;
        Ok(stat.into())
    }

    async fn list(&self, r: PathReq) -> Result<EntriesRes, ErrorBody> {
        let entries = self.files().list(Path::new(&r.path)).await.map_err(fil)?;
        Ok(EntriesRes {
            entries: entries.iter().map(Into::into).collect(),
        })
    }

    async fn read(&self, r: ReadReq) -> Result<ReadRes, ErrorBody> {
        let data = self
            .files()
            .read(Path::new(&r.path), r.offset, r.max)
            .await
            .map_err(fil)?;
        Ok(ReadRes {
            data: encode_data(&data),
        })
    }

    async fn clear_hook_log(&self, r: PathReq) -> Result<Empty, ErrorBody> {
        self.files()
            .clear_hook_log(Path::new(&r.path))
            .await
            .map_err(fil)?;
        Ok(Empty {})
    }

    // bot.*

    /// Makes the home at the first start. The one place a home may be is the
    /// runner's own.
    async fn provision(&self, r: ProvisionReq) -> Result<ProvisionRes, ErrorBody> {
        let home = r
            .home
            .map_or_else(|| self.setup.home.clone(), PathBuf::from);
        if home != self.setup.home {
            return Err(ErrorBody::new(
                Code::FilesDenied,
                format!("the home of this bot is {}", self.setup.home.display()),
            ));
        }
        let (bot, file, at) = (self.setup.bot.clone(), r.instruction_file, home.clone());
        tokio::task::spawn_blocking(move || zuis_botfiles::make_home(&at, &bot, &file))
            .await
            .map_err(|e| ErrorBody::new(Code::Internal, e.to_string()))?
            .map_err(|e| match e.code {
                // The node sends this only until a first start worked, into a volume that
                // was new: what is there is left from a start that broke off.
                zuis_core::ErrorCode::HomeNotEmpty => ErrorBody::new(
                    Code::FilesDenied,
                    format!(
                        "{} exists and is not empty. An earlier first start of this bot may \
                         have broken off: remove the bot and create it again.",
                        home.display()
                    ),
                ),
                zuis_core::ErrorCode::InvalidRequest => ErrorBody::new(Code::BadRequest, e.message),
                _ => ErrorBody::new(Code::FilesIo, e.message),
            })?;
        Ok(ProvisionRes {
            home: home.to_string_lossy().into_owned(),
        })
    }

    /// Before the agent starts: lets the files reach its config directory, and
    /// seeds what asks to be seeded.
    async fn prepare(&self, r: PrepareReq) -> Result<PrepareRes, ErrorBody> {
        let config = r.config_dir.map(PathBuf::from);
        let roots = std::iter::once(self.setup.home.clone()).chain(config.clone());
        *self.files.lock().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(DiskFiles::new(roots, self.setup.hook_dir.clone()));
        if let Some(file) = r.seed_claude_onboarding {
            let file = PathBuf::from(file);
            tokio::task::spawn_blocking(move || prepare::seed_claude_onboarding(&file))
                .await
                .map_err(|e| ErrorBody::new(Code::Internal, e.to_string()))?
                .map_err(|e| ErrorBody::new(Code::FilesIo, e))?;
        }
        let mut trust_problem = None;
        if let Some(asked) = r.trust {
            let file = asked.file.clone();
            let trust = TrustFile {
                path: PathBuf::from(asked.file),
                format: match asked.format {
                    TrustFileFormat::Claude => TrustFormat::Claude,
                    TrustFileFormat::Grok => TrustFormat::Grok,
                },
            };
            let home = self.setup.home.clone();
            let written =
                tokio::task::spawn_blocking(move || zuis_botfiles::record_trust(&trust, &home));
            // The agent asks instead; the start goes on.
            if let Err(why) = written.await.unwrap_or_else(|e| Err(e.to_string())) {
                let line = format!("trust not recorded in {file}: {why}");
                eprintln!("zuis-runner: {line}");
                trust_problem = Some(line);
            }
        }
        Ok(PrepareRes { trust_problem })
    }

    async fn status(&self) -> Result<StatusRes, ErrorBody> {
        Ok(StatusRes {
            runner_version: self.setup.version.clone(),
            engine_answers: self.engine_answers().await,
        })
    }
}

/// Reads the request, makes the call and gives the answer or the error.
async fn answer<C, F>(frame: &Frame, call: impl FnOnce(C::Request) -> F) -> Frame
where
    C: Call,
    F: Future<Output = Result<C::Response, ErrorBody>>,
{
    let request = match frame.request_body::<C::Request>() {
        Ok(request) => request,
        Err(e) => return frame.fail(&bad(e)),
    };
    match call(request).await {
        Ok(response) => frame.ok::<C>(&response),
        Err(error) => frame.fail(&error),
    }
}
