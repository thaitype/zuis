//! The socket runners connect to: `<state>/runner/node.sock`.
//!
//! The folder is 0755 and the socket 0666, so that a runner under another user
//! can reach it; what keeps others out is the token, and the folder above
//! (`state`) being 0700. A request that is not a WebSocket upgrade of
//! [`paths::RUNNER_ROUTE`] with the token of a bot gets no answer at all: the
//! connection is closed.

use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use zuis_core::BotName;
use zuis_runner_proto::calls::{
    BotHello, BotInterrupt, BotSend, Empty, HelloReq, InterruptReq, SendReq,
};
use zuis_runner_proto::{Code, ErrorBody, Frame, Kind, MAX_FRAME, PROTOCOL_VERSION, Wanted, paths};

use super::hub::{RunnerHub, lock};
use crate::tokens::RunnerTokenStore;

/// The most a request head may be, and how long a client has to send it.
const MAX_HEAD: usize = 8 * 1024;
const HEAD_WAIT: Duration = Duration::from_secs(5);
/// How long a connection has to say hello.
const HELLO_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum ListenError {
    #[error("{0} is not private (0700) and zuisd cannot make it so")]
    StateNotPrivate(PathBuf),
    #[error("the socket of runners at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

pub struct RunnerListener {
    listener: UnixListener,
    path: PathBuf,
}

impl RunnerListener {
    /// Makes `state` 0700 if it is not and `owner` owns it; says so, once.
    /// A folder of another user, or one that cannot be changed, is an error.
    pub fn tighten(state: &Path, owner: u32) -> Result<Option<String>, ListenError> {
        let meta = std::fs::metadata(state).map_err(|source| ListenError::Io {
            path: state.to_owned(),
            source,
        })?;
        if meta.permissions().mode() & 0o077 == 0 {
            return Ok(None);
        }
        if meta.uid() != owner
            || std::fs::set_permissions(state, std::fs::Permissions::from_mode(0o700)).is_err()
        {
            return Err(ListenError::StateNotPrivate(state.to_owned()));
        }
        Ok(Some(format!(
            "{} was open to others: made it 0700, as the socket of runners needs",
            state.display()
        )))
    }

    /// Makes the folder and the socket under `state`, which must be 0700.
    pub fn bind(state: &Path) -> Result<Self, ListenError> {
        let io_error = |path: &Path| {
            let path = path.to_owned();
            move |source| ListenError::Io { path, source }
        };
        let meta = std::fs::metadata(state).map_err(io_error(state))?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err(ListenError::StateNotPrivate(state.to_owned()));
        }
        let folder = paths::node_folder(state);
        std::fs::create_dir_all(&folder).map_err(io_error(&folder))?;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755))
            .map_err(io_error(&folder))?;
        let path = paths::node_socket(state);
        // A socket left by an earlier run; nothing else is removed.
        if let Ok(old) = std::fs::symlink_metadata(&path)
            && old.file_type().is_socket()
            && old.uid() == meta.uid()
        {
            std::fs::remove_file(&path).map_err(io_error(&path))?;
        }
        let listener = UnixListener::bind(&path).map_err(io_error(&path))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666))
            .map_err(io_error(&path))?;
        Ok(Self { listener, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Accepts connections for as long as it runs. The connections end with it.
    pub async fn serve(self, hub: Arc<RunnerHub>, tokens: Arc<RunnerTokenStore>) {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            let Ok((stream, _)) = self.listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            // Those that ended are let go.
            while connections.try_join_next().is_some() {}
            let (hub, tokens) = (hub.clone(), tokens.clone());
            connections.spawn(async move { connection(stream, hub, tokens).await });
        }
    }
}

/// A stream that gives the bytes already read, then the rest.
struct Prefixed {
    head: std::io::Cursor<Vec<u8>>,
    stream: UnixStream,
}

impl AsyncRead for Prefixed {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let pos = self.head.position() as usize;
        let rest = &self.head.get_ref()[pos..];
        if !rest.is_empty() {
            let n = rest.len().min(buf.remaining());
            buf.put_slice(&rest[..n]);
            self.head.set_position((pos + n) as u64);
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Prefixed {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, data)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Reads up to the end of the request head.
async fn read_head(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        head.extend_from_slice(&chunk[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            return Some(head);
        }
        if head.len() > MAX_HEAD {
            return None;
        }
    }
}

/// The token of a request that asks for the runner route; anything else is
/// `None`.
fn token_of(head: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" || first.next()? != paths::RUNNER_ROUTE {
        return None;
    }
    let mut token = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("authorization") {
            if token.is_some() {
                return None;
            }
            token = Some(value.trim().strip_prefix("Bearer ")?.trim().to_owned());
        }
    }
    token.filter(|t| !t.is_empty())
}

async fn connection(mut stream: UnixStream, hub: Arc<RunnerHub>, tokens: Arc<RunnerTokenStore>) {
    let Ok(Some(head)) = tokio::time::timeout(HEAD_WAIT, read_head(&mut stream)).await else {
        return;
    };
    let Some(token) = token_of(&head) else {
        return;
    };
    let Some(bot) = tokens.bot_of(&token).await else {
        return;
    };
    let stream = Prefixed {
        head: std::io::Cursor::new(head),
        stream,
    };
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let Ok(socket) = tokio_tungstenite::accept_async_with_config(stream, Some(config)).await else {
        return;
    };
    serve_socket(socket, bot, hub).await;
}

fn close(reason: &str) -> Message {
    Message::Close(Some(CloseFrame {
        code: CloseCode::Policy,
        reason: reason.to_owned().into(),
    }))
}

async fn serve_socket(
    socket: tokio_tungstenite::WebSocketStream<Prefixed>,
    bot: BotName,
    hub: Arc<RunnerHub>,
) {
    let (mut sink, mut incoming) = socket.split();
    // The first message is the hello of this bot, or the connection ends.
    let first = tokio::time::timeout(HELLO_WAIT, incoming.next()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        return;
    };
    let Ok(frame) = Frame::from_text(&text) else {
        let _ = sink.send(close("not a frame")).await;
        return;
    };
    let hello = match hello_of(&frame, &bot) {
        Ok(hello) => hello,
        Err(refused) => {
            let (error, reason) = *refused;
            if let Some(wanted) = &error.wanted {
                hub.refuse(
                    &bot,
                    format!(
                        "the runner speaks another protocol than the node's {} ({}): {reason}",
                        wanted.protocol, wanted.runner_version
                    ),
                );
            }
            let _ = sink
                .send(Message::Text(frame.fail(&error).to_text().into()))
                .await;
            let _ = sink.send(close(&reason)).await;
            return;
        }
    };
    let (out, mut queue) = mpsc::channel::<String>(64);
    let pending = Arc::default();
    let id = hub.next_conn_id();
    let kicked = Arc::new(tokio::sync::Notify::new());
    let gap = hub.join(
        &bot,
        id,
        out.clone(),
        Arc::clone(&pending),
        kicked.clone(),
        hello.resume_from,
    );
    if sink
        .send(Message::Text(
            frame.ok::<BotHello>(&Empty {}).to_text().into(),
        ))
        .await
        .is_err()
    {
        hub.leave(&bot, id);
        return;
    }
    if gap {
        // Nothing of the runner is held here to re-read: every call asks it. The
        // answer is read by the loop below, so the question goes from a task.
        let (hub, bot) = (hub.clone(), bot.clone());
        tokio::spawn(async move {
            let _ = hub.status(&bot).await;
        });
    }
    loop {
        tokio::select! {
            message = incoming.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    let Ok(frame) = Frame::from_text(&text) else { continue };
                    if frame.is_answer() {
                        let waiting = frame.id.and_then(|id| lock(&pending).remove(&id));
                        if let Some(waiting) = waiting {
                            let _ = waiting.send(frame);
                        }
                    } else if frame.id.is_some() {
                        let (hub, out, bot) = (hub.clone(), out.clone(), bot.clone());
                        tokio::spawn(async move {
                            let answer = request(&hub, &bot, &frame).await;
                            let _ = out.send(answer.to_text()).await;
                        });
                    }
                }
                Some(Ok(Message::Ping(data))) => { let _ = sink.send(Message::Pong(data)).await; }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            () = kicked.notified() => {
                let _ = sink.send(close("replaced by a newer connection")).await;
                break;
            }
            Some(text) = queue.recv() => {
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    }
    hub.leave(&bot, id);
}

/// Checks a hello: the bot is the one the token names, and the version is the
/// node's.
fn hello_of(frame: &Frame, bot: &BotName) -> Result<HelloReq, Box<(ErrorBody, String)>> {
    let bad = |message: &str| {
        Box::new((
            ErrorBody::new(Code::BadRequest, message),
            message.to_owned(),
        ))
    };
    if frame.kind != Kind::BotHello || frame.id.is_none() {
        return Err(bad("the first message must be bot.hello"));
    }
    if frame.bot != bot.as_str() {
        return Err(Box::new((
            ErrorBody::unknown_bot(&frame.bot),
            "this token is of another bot".into(),
        )));
    }
    let hello: HelloReq = frame
        .request_body()
        .map_err(|e| bad(&format!("bot.hello: {e}")))?;
    if hello.bot != bot.as_str() {
        return Err(Box::new((
            ErrorBody::unknown_bot(&hello.bot),
            "this token is of another bot".into(),
        )));
    }
    if hello.protocol != PROTOCOL_VERSION || hello.runner_version != env!("CARGO_PKG_VERSION") {
        let mut error = ErrorBody::new(
            Code::UnsupportedVersion,
            format!(
                "the node speaks protocol {PROTOCOL_VERSION} and runner {}",
                env!("CARGO_PKG_VERSION")
            ),
        );
        error.wanted = Some(Wanted {
            protocol: PROTOCOL_VERSION,
            runner_version: env!("CARGO_PKG_VERSION").to_owned(),
        });
        let reason = format!(
            "protocol {} and runner {}, not protocol {PROTOCOL_VERSION} and runner {}",
            hello.protocol,
            hello.runner_version,
            env!("CARGO_PKG_VERSION")
        );
        return Err(Box::new((error, reason)));
    }
    Ok(hello)
}

/// What a runner asks of the node: `bot.send` and `bot.interrupt`, only for its
/// own bot.
async fn request(hub: &RunnerHub, bot: &BotName, frame: &Frame) -> Frame {
    if frame.bot != bot.as_str() {
        return frame.fail(&ErrorBody::unknown_bot(&frame.bot));
    }
    let refused =
        |e: &dyn std::fmt::Display| frame.fail(&ErrorBody::new(Code::BadRequest, e.to_string()));
    let Some(sender) = hub.sender() else {
        return frame.fail(&ErrorBody::new(Code::Internal, "the node is starting"));
    };
    match frame.kind {
        Kind::BotSend => match frame.request_body::<SendReq>() {
            Ok(request) => frame.ok::<BotSend>(&sender.send(bot, request).await),
            Err(e) => refused(&e),
        },
        Kind::BotInterrupt => match frame.request_body::<InterruptReq>() {
            Ok(request) => frame.ok::<BotInterrupt>(&sender.interrupt(bot, request).await),
            Err(e) => refused(&e),
        },
        _ => refused(&format!("the node does not take {}", frame.kind)),
    }
}
