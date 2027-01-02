//! `GET /v1/bots/{name}/events`: a WebSocket that says what changed, and
//! nothing of what it holds. The page then reads it over HTTP, as it does
//! without the socket.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use tokio::time::{MissedTickBehavior, interval};
use zuis_api::{Event, EventChannel};
use zuis_core::{BotName, Command, CommandOutput, ScreenRequest};

use super::App;
use super::error::Failure;
use super::guard::own_origin;
use super::routes::Name;
use crate::auth::Identity;

/// Each open socket reads its bot this often.
const EVERY: Duration = Duration::from_millis(250);

/// One thing that is watched, by the last sample of it.
#[derive(Default)]
struct Watched {
    looked: bool,
    last: Option<u64>,
}

impl Watched {
    /// Takes a sample, `None` when reading failed, and says whether to tell.
    /// The first look only sets what later ones compare with. A failed read
    /// keeps it. When the first look failed, the first good one is told: the
    /// page may have read an older state by then.
    fn changed(&mut self, sample: Option<u64>) -> bool {
        let first = !std::mem::replace(&mut self.looked, true);
        let Some(now) = sample else {
            return false;
        };
        let before = self.last.replace(now);
        !first && before != Some(now)
    }
}

fn hashed(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

async fn terminal_sample(app: &App, bot: &BotName) -> Option<u64> {
    let screen = ScreenRequest {
        lines: 1,
        visible: true,
        ansi: true,
        size: false,
    };
    let command = Command::PeekBot {
        bot: bot.clone(),
        screen,
    };
    match app.execute(command).await {
        Ok(CommandOutput::Screen { text, epoch, .. }) => Some(hashed((text, epoch))),
        _ => None,
    }
}

/// Which messages are in the queue; the agent is not asked for this.
async fn queue_sample(app: &App, bot: &BotName) -> Option<u64> {
    let command = Command::StampQueue { bot: bot.clone() };
    match app.execute(command).await {
        Ok(CommandOutput::QueueStamp(stamp)) => Some(hashed(stamp.places)),
        _ => None,
    }
}

/// Which conversation the bot is in, and the size and time of change of its file.
async fn transcript_sample(app: &App, bot: &BotName) -> Option<u64> {
    let command = Command::StampTranscript { bot: bot.clone() };
    match app.execute(command).await {
        Ok(CommandOutput::TranscriptStamp(stamp)) => Some(hashed(stamp)),
        _ => None,
    }
}

#[utoipa::path(get, path = "/v1/bots/{name}/events", params(("name" = String, Path)),
    responses((status = 101, description = "A WebSocket that sends `Event` messages", body = Event),
        (status = "default", body = zuis_api::ErrorEnvelope)))]
pub(super) async fn events(
    State(app): State<Arc<App>>,
    Name(bot): Name,
    headers: HeaderMap,
    Extension(identity): Extension<Identity>,
    socket: WebSocketUpgrade,
) -> Result<Response, Failure> {
    // A browser sends the origin of the page with every WebSocket, and lets any
    // page open one to any address. A program that is not a browser sends none,
    // which is fine with a token, but not with the cookie of a browser.
    let by_cookie = identity.session.is_some();
    if !own_origin(&headers, app.public_url.as_deref(), by_cookie) {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "the events of a bot are for this server's own pages",
        ));
    }
    app.execute(Command::GetBot { bot: bot.clone() }).await?;
    // The page has nothing to say on this socket.
    Ok(socket.max_message_size(1024).on_upgrade(move |socket| {
        super::CALLER.scope(identity.caller, watch(app, bot, headers, socket))
    }))
}

/// Samples one bot for as long as its socket is open.
/// It ends when its token does (@ref SERVER-8): each look asks again whether the
/// credential the socket was opened with still holds.
async fn watch(app: Arc<App>, bot: BotName, headers: HeaderMap, mut socket: WebSocket) {
    let mut closing = app.closing.subscribe();
    let mut tick = interval(EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut terminal = Watched::default();
    let mut transcript = Watched::default();
    let mut queue = Watched::default();
    while !*closing.borrow() {
        tokio::select! {
            _ = tick.tick() => {
                // A socket does not keep a session alive: the page reads over HTTP,
                // which does.
                if app.auth.authenticate(&headers, false).await.is_err() {
                    return;
                }
                let samples = [
                    (EventChannel::Terminal, terminal.changed(terminal_sample(&app, &bot).await)),
                    (EventChannel::Transcript, transcript.changed(transcript_sample(&app, &bot).await)),
                    (EventChannel::Queue, queue.changed(queue_sample(&app, &bot).await)),
                ];
                for (channel, changed) in samples {
                    if !changed {
                        continue;
                    }
                    let Ok(text) = serde_json::to_string(&Event { channel }) else {
                        return;
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            received = socket.recv() => {
                if matches!(received, None | Some(Err(_)) | Some(Ok(Message::Close(_)))) {
                    return;
                }
            }
            changed = closing.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/http_events.rs"]
mod tests;
