//! The two routes of the OIDC login (@ref SERVER-7): the browser is sent to the
//! identity provider, and comes back with a code.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use utoipa::IntoParams;
use zuis_api::ErrorEnvelope;
use zuis_core::{CoreError, ErrorCode};

use super::App;
use super::audit::{note_actor, note_via};
use super::error::Failure;
use crate::auth::browser::{ABSOLUTE, cookie};
use crate::auth::oidc::VIA_OIDC;

const LOGIN_LIFE: i64 = 10 * 60;

fn cookie_name(insecure: bool) -> &'static str {
    if insecure {
        "zuis_oidc"
    } else {
        "__Host-zuis_oidc"
    }
}

fn set(app: &App, name: &str, value: &str, max_age: i64) -> Option<HeaderValue> {
    let secure = if app.auth.insecure_http() {
        ""
    } else {
        "; Secure"
    };
    HeaderValue::from_str(&format!(
        "{name}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}"
    ))
    .ok()
}

fn redirect(location: &str, cookies: Vec<HeaderValue>) -> Result<Response, Failure> {
    let location = HeaderValue::from_str(location)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "the address is not valid"))?;
    let mut response = StatusCode::FOUND.into_response();
    let headers = response.headers_mut();
    headers.insert(header::LOCATION, location);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for c in cookies {
        headers.append(header::SET_COOKIE, c);
    }
    Ok(response)
}

fn must_be_on(app: &App) -> Result<(), Failure> {
    if app.auth.oidc().is_some() {
        Ok(())
    } else {
        Err(Failure::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such route",
        ))
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct StartQuery {
    /// A path of this site to return to after the login.
    r#return: Option<String>,
}

#[utoipa::path(get, path = "/v1/auth/oidc/start", params(StartQuery), responses(
    (status = 302, description = "To the identity provider"),
    (status = "default", body = ErrorEnvelope)))]
pub(super) async fn oidc_start(
    State(app): State<Arc<App>>,
    Query(query): Query<StartQuery>,
) -> Result<Response, Failure> {
    must_be_on(&app)?;
    let started = app.auth.oidc_start(query.r#return.as_deref())?;
    let cookie = set(
        &app,
        cookie_name(app.auth.insecure_http()),
        &started.cookie,
        LOGIN_LIFE,
    );
    redirect(&started.location, cookie.into_iter().collect())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    /// What the identity provider says when it refuses; never shown.
    error: Option<String>,
}

#[utoipa::path(get, path = "/v1/auth/oidc/callback", params(CallbackQuery), responses(
    (status = 302, description = "To the page the login began on"),
    (status = "default", body = ErrorEnvelope)))]
pub(super) async fn oidc_callback(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Result<Response, Failure> {
    must_be_on(&app)?;
    note_via(VIA_OIDC);
    let name = cookie_name(app.auth.insecure_http());
    // The login is over, whatever comes of it: its cookie goes.
    let clear = set(&app, name, "", 0);
    let result = async {
        if query.error.is_some() {
            return Err(CoreError::new(
                ErrorCode::OidcFailed,
                "the identity provider refused the login",
            ));
        }
        let (Some(code), Some(state)) = (&query.code, &query.state) else {
            return Err(CoreError::new(
                ErrorCode::OidcFailed,
                "the answer has no code or no state",
            ));
        };
        let held = cookie(&headers, name);
        app.auth.oidc_callback(code, state, held.as_deref()).await
    }
    .await;
    let done = match result {
        Ok(done) => done,
        Err(error) => {
            let mut response = Failure::from(error).into_response();
            if let Some(clear) = clear {
                response.headers_mut().append(header::SET_COOKIE, clear);
            }
            return Ok(response);
        }
    };
    note_actor(&done.subject);
    let session = set(
        &app,
        app.auth.session_cookie(),
        &done.session.cookie,
        ABSOLUTE,
    )
    .ok_or_else(|| CoreError::new(ErrorCode::Internal, "the cookie is not valid"))?;
    redirect(
        &done.return_to,
        clear.into_iter().chain([session]).collect(),
    )
}
