//! `GET /v1/bots/{name}/events`: a WebSocket that says what changed, and
//! nothing of what it holds. The page then reads it over HTTP, as it does
//! without the socket.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use tokio::time::{MissedTickBehavior, interval};
use zuis_api::{Event, EventChannel};
use zuis_core::{BotName, Caller, Command, CommandOutput, ScreenRequest};

use super::App;
use super::error::Failure;
use super::routes::Name;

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

/// Which conversation the bot is in, and the size and time of change of its file.
async fn transcript_sample(app: &App, bot: &BotName) -> Option<u64> {
    let command = Command::StampTranscript { bot: bot.clone() };
    match app.execute(command).await {
        Ok(CommandOutput::TranscriptStamp(stamp)) => Some(hashed(stamp)),
        _ => None,
    }
}

/// A browser sends the origin of the page with every WebSocket, and lets any
/// page open one to any address. Programs that are not browsers send none.
fn own_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let authority = origin.to_str().ok().and_then(|o| {
        o.strip_prefix("http://")
            .or_else(|| o.strip_prefix("https://"))
    });
    matches!((authority, host), (Some(a), Some(h)) if a.eq_ignore_ascii_case(h))
}

#[utoipa::path(get, path = "/v1/bots/{name}/events", params(("name" = String, Path)),
    responses((status = 101, description = "A WebSocket that sends `Event` messages", body = Event),
        (status = "default", body = zuis_api::ErrorEnvelope)))]
pub(super) async fn events(
    State(app): State<Arc<App>>,
    Name(bot): Name,
    headers: HeaderMap,
    Extension(caller): Extension<Caller>,
    socket: WebSocketUpgrade,
) -> Result<Response, Failure> {
    if !own_origin(&headers) {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "the events of a bot are for this server's own pages",
        ));
    }
    app.execute(Command::GetBot { bot: bot.clone() }).await?;
    // The page has nothing to say on this socket.
    Ok(socket
        .max_message_size(1024)
        .on_upgrade(move |socket| super::CALLER.scope(caller, watch(app, bot, headers, socket))))
}

/// Samples one bot for as long as its socket is open.
/// It ends when its token does (SERVER-5): each look asks again whether the
/// credential the socket was opened with still holds.
async fn watch(app: Arc<App>, bot: BotName, headers: HeaderMap, mut socket: WebSocket) {
    let mut closing = app.closing.subscribe();
    let mut tick = interval(EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut terminal = Watched::default();
    let mut transcript = Watched::default();
    while !*closing.borrow() {
        tokio::select! {
            _ = tick.tick() => {
                if app.auth.authenticate(&headers).await.is_err() {
                    return;
                }
                let samples = [
                    (EventChannel::Terminal, terminal.changed(terminal_sample(&app, &bot).await)),
                    (EventChannel::Transcript, transcript.changed(transcript_sample(&app, &bot).await)),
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
mod tests {
    use super::*;

    fn told(samples: &[Option<u64>]) -> Vec<bool> {
        let mut watched = Watched::default();
        samples.iter().map(|s| watched.changed(*s)).collect()
    }

    #[test]
    fn a_change_is_told_once() {
        assert_eq!(
            told(&[Some(1), Some(1), Some(2), Some(2), Some(1)]),
            [false, false, true, false, true]
        );
    }

    #[test]
    fn a_failed_read_keeps_what_was_seen() {
        assert_eq!(
            told(&[Some(1), None, Some(1), None, Some(2)]),
            [false, false, false, false, true]
        );
    }

    #[test]
    fn the_first_good_look_after_a_failed_start_is_told() {
        assert_eq!(
            told(&[None, None, Some(1), Some(1)]),
            [false, false, true, false]
        );
    }

    #[test]
    fn only_the_servers_own_origin_may_listen() {
        let with = |origin: Option<&str>| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, "127.0.0.1:7420".parse().expect("host"));
            if let Some(origin) = origin {
                headers.insert(header::ORIGIN, origin.parse().expect("origin"));
            }
            own_origin(&headers)
        };
        assert!(with(None));
        assert!(with(Some("http://127.0.0.1:7420")));
        for other in [
            "http://evil.example",
            "http://127.0.0.1:7421",
            "null",
            "127.0.0.1:7420",
        ] {
            assert!(!with(Some(other)), "{other}");
        }
    }
}
