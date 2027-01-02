//! The audit log (@ref SERVER-5): every `POST`, `PUT` and `DELETE` that reaches a
//! handler adds a row, also when it fails. A row holds the way, the actor, the
//! action, the bot and the size of a message or keys, never their text.

use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{MatchedPath, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use zuis_core::Caller;
use zuis_store::auth::Audit;

use super::App;
use crate::auth::{VIA_LOCAL, VIA_NONE, unix_now};

/// What a handler tells the log beyond the request line.
#[derive(Default)]
pub(super) struct Note {
    /// Bytes of the message or keys.
    size: Option<i64>,
    /// The mode of a send, if it is not `queue`.
    mode: Option<&'static str>,
    /// The bot that asked for an interrupt, which has no row in the send log.
    from: Option<String>,
    /// Who made a request that has no caller yet: the client name of a token
    /// request.
    actor: Option<String>,
    /// The way of a request that has no caller yet: a login or a setup.
    via: Option<String>,
}

tokio::task_local! {
    static NOTE: Arc<Mutex<Note>>;
}

fn note(change: impl FnOnce(&mut Note)) {
    let _ = NOTE.try_with(|n| change(&mut n.lock().unwrap_or_else(PoisonError::into_inner)));
}

/// The size of the message or keys of this request.
pub(super) fn note_size(bytes: usize) {
    note(|n| n.size = i64::try_from(bytes).ok());
}

/// The mode a send asked for, and then the one it took.
pub(super) fn note_mode(mode: zuis_core::Mode) {
    note(|n| n.mode = (mode != zuis_core::Mode::Queue).then(|| mode.as_str()));
}

/// The bot that asked, as it named itself.
pub(super) fn note_from(bot: &str) {
    note(|n| n.from = Some(bot.to_owned()));
}

/// The way a request that makes a session came in by.
pub(super) fn note_via(via: &str) {
    note(|n| n.via = Some(via.to_owned()));
}

/// The client that a token request named.
pub(super) fn note_actor(client: &str) {
    note(|n| n.actor = Some(client.to_owned()));
}

/// The bot, profile or client a route names: `/v1/bots/<x>/...`,
/// `/v1/profiles/<x>` and `/v1/auth/clients/<x>/...`.
fn target(path: &str) -> Option<String> {
    let mut parts = path.trim_start_matches('/').split('/');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("v1"), Some("bots" | "profiles"), Some(name), _)
        | (Some("v1"), Some("auth"), Some("clients"), Some(name)) => Some(name.to_owned()),
        _ => None,
    }
}

pub(super) async fn audit(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    // The end of an OIDC login is a `GET`, and it makes a session.
    let writes = matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::DELETE
    ) || request.uri().path() == "/v1/auth/oidc/callback";
    if !writes {
        return next.run(request).await;
    }
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let matched = request
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_owned());
    let caller = request.extensions().get::<Caller>().cloned();
    let shared = Arc::new(Mutex::new(Note::default()));
    let response = NOTE.scope(Arc::clone(&shared), next.run(request)).await;
    // A route nobody took, or a method it does not take, reached no handler.
    let Some(matched) = matched else {
        return response;
    };
    if response.status() == axum::http::StatusCode::METHOD_NOT_ALLOWED {
        return response;
    }
    let entry = {
        let note = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let (via, actor) = match caller {
            Some(Caller::Client { via, actor }) => (via, actor),
            // Auth is off: nobody proved anything.
            _ if !app.auth.enabled() => (VIA_NONE.to_owned(), None),
            _ => (
                note.via.clone().unwrap_or_else(|| VIA_LOCAL.to_owned()),
                note.actor.clone(),
            ),
        };
        let outcome = if response.status().is_success() || response.status().is_redirection() {
            "ok".to_owned()
        } else {
            format!("failed:{}", response.status().as_u16())
        };
        let mode = note
            .mode
            .map_or_else(String::new, |mode| format!(" ({mode})"));
        let from = note
            .from
            .as_ref()
            .map_or_else(String::new, |bot| format!(" (from {bot})"));
        Audit {
            at: unix_now(),
            via,
            actor,
            action: format!("{method} {matched}{mode}{from}"),
            target: target(&path),
            size: note.size,
            outcome,
        }
    };
    app.auth.audit(&entry).await;
    response
}

#[cfg(test)]
#[path = "../../tests/unit/http_audit.rs"]
mod tests;
