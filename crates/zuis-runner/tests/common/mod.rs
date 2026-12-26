#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use zuis_core::terminal::{
    BotLabel, EngineError, EngineInfo, EngineKind, Found, SessionRef, SessionSpec, StateHint,
    TerminalEngine,
};
use zuis_core::{Input, PaneSize, ScreenRequest, ScreenText};
use zuis_runner::{Dispatcher, Setup};

/// An engine that writes down what it is asked and answers from a list.
#[derive(Default)]
pub struct FakeEngine {
    pub calls: Mutex<Vec<String>>,
    pub fail: Mutex<Option<EngineError>>,
}

impl FakeEngine {
    fn note(&self, call: String) -> Result<(), EngineError> {
        self.calls.lock().unwrap().push(call);
        match self.fail.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

fn found() -> Found {
    Found {
        session: SessionRef("p1".into()),
        foreground: vec!["claude".into()],
        agent: Some("claude".into()),
        hint: StateHint::Idle,
    }
}

#[async_trait]
impl TerminalEngine for FakeEngine {
    fn kind(&self) -> EngineKind {
        EngineKind("fake")
    }
    async fn check(&self) -> Result<EngineInfo, EngineError> {
        self.note("check".into())?;
        Ok(EngineInfo {
            version: "9.9".into(),
        })
    }
    async fn ensure_running(&self) -> Result<(), EngineError> {
        self.note("ensure_running".into())
    }
    async fn find(&self, label: &BotLabel) -> Result<Vec<Found>, EngineError> {
        self.note(format!("find {}", label.0))?;
        Ok(vec![found()])
    }
    async fn start_session(&self, spec: &SessionSpec) -> Result<Found, EngineError> {
        self.note(format!("start {} {:?}", spec.label.0, spec.argv))?;
        Ok(found())
    }
    async fn stop_session(&self, session: &SessionRef) -> Result<(), EngineError> {
        self.note(format!("stop {}", session.0))
    }
    async fn submit(&self, session: &SessionRef, text: &str) -> Result<(), EngineError> {
        self.note(format!("submit {} {text}", session.0))
    }
    async fn send_keys(&self, session: &SessionRef, keys: &[Input]) -> Result<(), EngineError> {
        self.note(format!("keys {} {keys:?}", session.0))
    }
    async fn resize(&self, session: &SessionRef, size: PaneSize) -> Result<(), EngineError> {
        self.note(format!("resize {} {}x{}", session.0, size.cols, size.rows))
    }
    async fn peek(
        &self,
        session: &SessionRef,
        request: &ScreenRequest,
    ) -> Result<ScreenText, EngineError> {
        self.note(format!("peek {} {}", session.0, request.lines))?;
        Ok(ScreenText {
            text: "screen".into(),
            size: Some(PaneSize { cols: 80, rows: 24 }),
        })
    }
}

pub struct Place {
    pub dir: tempfile::TempDir,
    pub home: PathBuf,
    pub hooks: PathBuf,
    pub config: PathBuf,
    pub engine: Arc<FakeEngine>,
    pub dispatcher: Arc<Dispatcher>,
}

/// A runner for the bot `bot-a`, with a home that is not there yet.
pub fn place() -> Place {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, hooks, config) = (root.join("home"), root.join("hooks"), root.join("claude"));
    std::fs::create_dir_all(&hooks).unwrap();
    let engine = Arc::new(FakeEngine::default());
    let dispatcher = Arc::new(Dispatcher::new(
        Setup {
            bot: "bot-a".into(),
            home: home.clone(),
            hook_dir: hooks.clone(),
            user_home: Some(root.join("user")),
            version: "0.0.0-test".into(),
        },
        engine.clone(),
        zuis_runner::kinds(),
    ));
    Place {
        dir,
        home,
        hooks,
        config,
        engine,
        dispatcher,
    }
}

pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

use futures_util::{SinkExt, StreamExt};
use tokio::net::{UnixListener, UnixStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use zuis_runner_proto::Frame;

/// The node's end of a runner's connection.
pub struct Node {
    pub listener: UnixListener,
    pub path: PathBuf,
}

pub struct Conn {
    pub ws: WebSocketStream<UnixStream>,
    pub auth: Option<String>,
    pub route: String,
}

impl Node {
    pub fn at(path: PathBuf) -> Self {
        Self {
            listener: UnixListener::bind(&path).unwrap(),
            path,
        }
    }

    pub async fn accept(&self) -> Conn {
        let (stream, _) =
            tokio::time::timeout(std::time::Duration::from_secs(10), self.listener.accept())
                .await
                .expect("the runner connects")
                .unwrap();
        let (mut auth, mut route) = (None, String::new());
        let ws = tokio_tungstenite::accept_hdr_async(stream, |req: &Request, resp: Response| {
            auth = req
                .headers()
                .get("authorization")
                .map(|v| v.to_str().unwrap().to_owned());
            route = req.uri().path().to_owned();
            Ok(resp)
        })
        .await
        .unwrap();
        Conn { ws, auth, route }
    }
}

impl Conn {
    pub async fn next(&mut self) -> Frame {
        loop {
            let message = tokio::time::timeout(std::time::Duration::from_secs(10), self.ws.next())
                .await
                .expect("a message comes")
                .expect("the connection is open")
                .unwrap();
            if let Message::Text(text) = message {
                return Frame::from_text(&text).unwrap();
            }
        }
    }

    pub async fn send(&mut self, frame: &Frame) {
        self.ws
            .send(Message::Text(frame.to_text().into()))
            .await
            .unwrap();
    }

    /// The hello, answered well.
    pub async fn welcome(&mut self) -> Frame {
        let hello = self.next().await;
        assert_eq!(hello.kind, zuis_runner_proto::Kind::BotHello);
        let answer =
            hello.ok::<zuis_runner_proto::calls::BotHello>(&zuis_runner_proto::calls::Empty {});
        self.send(&answer).await;
        hello
    }
}
