//! The connection to the node: one WebSocket, opened from here, kept open, and
//! opened again after a break (@ref RUNNER-1).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::{Message, protocol::CloseFrame};
use zuis_runner_proto::calls::{
    BotHello, BotInterrupt, BotSend, HelloReq, InterruptReq, SendReq, SendRes,
};
use zuis_runner_proto::{Call, ErrorBody, Frame, PROTOCOL_VERSION, paths};

use crate::dispatcher::Dispatcher;

/// How long to wait before trying again: the start, then twice as long each
/// time, up to the most.
#[derive(Debug, Clone)]
pub struct Backoff {
    start: Duration,
    most: Duration,
    next: Duration,
}

impl Backoff {
    pub fn new(start: Duration, most: Duration) -> Self {
        Self {
            start,
            most,
            next: start,
        }
    }

    /// 1 second, then 2, 4, 8, 16, 30, 30 and so on.
    pub fn standard() -> Self {
        Self::new(Duration::from_secs(1), Duration::from_secs(30))
    }

    pub fn wait(&mut self) -> Duration {
        let now = self.next;
        self.next = (self.next * 2).min(self.most);
        now
    }

    /// A connection that was made: the next break starts again from the start.
    pub fn reset(&mut self) {
        self.next = self.start;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// No connection to the node now: nothing was sent.
    NotConnected,
    /// The connection broke or the node did not answer in time: the node may
    /// have taken the send.
    Lost,
    /// The node answered with an error.
    Node(ErrorBody),
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Frame>>>>;

struct Live {
    out: mpsc::Sender<String>,
    pending: Pending,
}

/// What the runner asks of the node on its own (`bot.send`, `bot.interrupt`).
#[derive(Default)]
pub struct Outbox {
    live: Mutex<Option<Live>>,
    ids: AtomicU64,
}

impl Outbox {
    fn id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Option<Live>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Passes a send of the bot to the node and waits for its answer, on the
    /// wall clock.
    pub async fn send(
        &self,
        bot: &str,
        request: SendReq,
        wait: Duration,
    ) -> Result<SendRes, SendError> {
        self.ask::<BotSend>(bot, &request, wait).await
    }

    /// The same for an interrupt the bot asks for.
    pub async fn interrupt(
        &self,
        bot: &str,
        request: InterruptReq,
        wait: Duration,
    ) -> Result<SendRes, SendError> {
        self.ask::<BotInterrupt>(bot, &request, wait).await
    }

    async fn ask<C: Call<Response = SendRes>>(
        &self,
        bot: &str,
        request: &C::Request,
        wait: Duration,
    ) -> Result<SendRes, SendError> {
        let (out, pending) = match &*self.live() {
            Some(live) => (live.out.clone(), live.pending.clone()),
            None => return Err(SendError::NotConnected),
        };
        let id = self.id();
        let (tx, rx) = oneshot::channel();
        pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        let frame = Frame::request::<C>(bot, id, request);
        if out.send(frame.to_text()).await.is_err() {
            pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            return Err(SendError::NotConnected);
        }
        let answer = tokio::time::timeout(wait, rx).await;
        pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        match answer {
            Ok(Ok(frame)) => match frame.answer::<C>() {
                Ok(Ok(response)) => Ok(response),
                Ok(Err(error)) => Err(SendError::Node(error)),
                Err(_) => Err(SendError::Lost),
            },
            _ => Err(SendError::Lost),
        }
    }
}

/// What the link needs to know.
#[derive(Debug, Clone)]
pub struct LinkConfig {
    pub socket: PathBuf,
    pub token_file: PathBuf,
    pub uid: u32,
    pub backoff: Backoff,
}

fn log(text: impl std::fmt::Display) {
    eprintln!("zuis-runner: {text}");
}

/// The token, read from its file each time a connection is made, so that a new
/// one is found after a start.
fn token(file: &std::path::Path) -> Result<String, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read the token file {}: {e}", file.display()))?;
    let token = text.trim();
    if token.is_empty() || token.chars().any(char::is_control) {
        return Err(format!("the token file {} holds no token", file.display()));
    }
    Ok(token.to_owned())
}

/// Connects, serves, and connects again, for as long as it runs.
pub async fn run(mut config: LinkConfig, dispatcher: Arc<Dispatcher>, outbox: Arc<Outbox>) {
    let next_seq = Arc::new(AtomicU64::new(1));
    loop {
        match connect_and_serve(&config, &dispatcher, &outbox, &next_seq).await {
            Ok(served) => {
                if served {
                    config.backoff.reset();
                }
            }
            Err(why) => log(why),
        }
        let wait = config.backoff.wait();
        tokio::time::sleep(wait).await;
    }
}

/// `Ok(true)` if the node took the hello, so that the break was of a working
/// connection.
async fn connect_and_serve(
    config: &LinkConfig,
    dispatcher: &Arc<Dispatcher>,
    outbox: &Arc<Outbox>,
    next_seq: &Arc<AtomicU64>,
) -> Result<bool, String> {
    let token = token(&config.token_file)?;
    let stream = UnixStream::connect(&config.socket)
        .await
        .map_err(|e| format!("cannot reach the node at {}: {e}", config.socket.display()))?;
    let mut request = format!("ws://localhost{}", paths::RUNNER_ROUTE)
        .into_client_request()
        .map_err(|e| e.to_string())?;
    request.headers_mut().insert(
        AUTHORIZATION,
        format!("Bearer {token}")
            .parse()
            .map_err(|_| "the token cannot be a header".to_owned())?,
    );
    let (socket, _) = tokio_tungstenite::client_async(request, stream)
        .await
        .map_err(|e| format!("the node refused the connection: {e}"))?;
    let (mut sink, mut incoming) = socket.split();

    let (out, mut queue) = mpsc::channel::<String>(64);
    let pending: Pending = Arc::default();
    *outbox.live() = Some(Live {
        out: out.clone(),
        pending: pending.clone(),
    });

    let bot = dispatcher.bot().to_owned();
    let hello_id = outbox.id();
    let hello = Frame::request::<BotHello>(
        &bot,
        hello_id,
        &HelloReq {
            protocol: PROTOCOL_VERSION,
            runner_version: dispatcher.version().to_owned(),
            bot: bot.clone(),
            uid: config.uid,
            resume_from: next_seq.load(Ordering::Relaxed),
        },
    );
    let (hello_tx, mut hello_rx) = oneshot::channel();
    pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(hello_id, hello_tx);
    let mut hello_done = false;
    let mut taken = false;
    let _ = out.send(hello.to_text()).await;

    let outcome: Result<(), String> = loop {
        tokio::select! {
            message = incoming.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    let frame = match Frame::from_text(&text) {
                        Ok(frame) => frame,
                        Err(e) => { log(format!("a message was dropped: {e}")); continue; }
                    };
                    if frame.is_answer() {
                        let waiting = frame.id.and_then(|id| {
                            pending.lock().unwrap_or_else(PoisonError::into_inner).remove(&id)
                        });
                        if let Some(waiting) = waiting {
                            let _ = waiting.send(frame);
                        }
                    } else if frame.id.is_some() {
                        let (dispatcher, out) = (dispatcher.clone(), out.clone());
                        tokio::spawn(async move {
                            let answer = dispatcher.handle(&frame).await;
                            let _ = out.send(answer.to_text()).await;
                        });
                    }
                }
                Some(Ok(Message::Close(frame))) => break Err(closed(frame)),
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(format!("the connection broke: {e}")),
                None => break Err("the node closed the connection".to_owned()),
            },
            Some(text) = queue.recv() => {
                if let Err(e) = sink.send(Message::Text(text.into())).await {
                    break Err(format!("the connection broke: {e}"));
                }
            }
            answer = &mut hello_rx, if !hello_done => {
                hello_done = true;
                if let Ok(frame) = answer {
                    match frame.answer::<BotHello>() {
                        Ok(Ok(_)) => taken = true,
                        Ok(Err(error)) => break Err(format!("the node refused the hello: {error}")),
                        Err(e) => break Err(format!("the node's answer to the hello: {e}")),
                    }
                }
            }
        }
    };
    *outbox.live() = None;
    pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    match outcome {
        Err(why) if taken => {
            log(why);
            Ok(true)
        }
        Err(why) => Err(why),
        Ok(()) => Ok(taken),
    }
}

fn closed(frame: Option<CloseFrame>) -> String {
    match frame {
        Some(frame) if !frame.reason.is_empty() => {
            format!("the node closed the connection: {}", frame.reason)
        }
        _ => "the node closed the connection".to_owned(),
    }
}
