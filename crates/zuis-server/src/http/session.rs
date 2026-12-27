//! The browser's side of auth (@ref SERVER-1, @ref SERVER-5, @ref SERVER-8): setup, login, logout,
//! the password, the setup code, the session and the audit log.

use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use zuis_api::{
    AuditList, AuditRow, AuthSession, ErrorEnvelope, LoginRequest, PasswordChange, SetupCode,
    SetupRequest,
};
use zuis_core::{Caller, CoreError, ErrorCode};

use super::App;
use super::audit::note_via;
use super::error::Failure;
use super::guard::own_origin;
use super::routes::{Body, Params};
use crate::auth::browser::{ABSOLUTE, NewSession, TryRefusal, VIA_PASSWORD, VIA_SETUP};
use crate::auth::{Identity, VIA_NONE};

fn must_be_on(app: &App) -> Result<(), Failure> {
    if app.auth.enabled() {
        Ok(())
    } else {
        Err(Failure::invalid(
            "auth is off: there is nothing to sign in to",
        ))
    }
}

/// The password and the setup code exist only while `ZUIS_AUTH_LOCAL` is on.
fn must_be_local(app: &App) -> Result<(), Failure> {
    must_be_on(app)?;
    if app.auth.local() {
        Ok(())
    } else {
        Err(Failure::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such route",
        ))
    }
}

/// A browser that sends an `Origin` sends zuisd's own. A page of another site
/// cannot make a request here that it could not make anyway (it cannot send
/// `application/json`), but a refusal costs nothing.
fn origin(app: &App, headers: &HeaderMap) -> Result<(), Failure> {
    if own_origin(headers, app.public_url.as_deref(), false) {
        Ok(())
    } else {
        Err(Failure::new(
            StatusCode::FORBIDDEN,
            "csrf_failed",
            "the Origin of this request is not zuisd's own",
        ))
    }
}

fn no_store(response: &mut Response) {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

/// The cookie of a new session. `Secure` and the `__Host-` prefix go together,
/// unless the user chose http.
fn set_cookie(app: &App, value: &str, max_age: i64) -> Option<HeaderValue> {
    let secure = if app.auth.insecure_http() {
        ""
    } else {
        "; Secure"
    };
    let text = format!(
        "{}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}",
        app.auth.session_cookie()
    );
    HeaderValue::from_str(&text).ok()
}

fn signed_in(app: &App, session: NewSession) -> Result<Response, Failure> {
    let cookie = set_cookie(app, &session.cookie, ABSOLUTE)
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "the cookie is not valid"))?;
    let info = AuthSession {
        via: VIA_PASSWORD.into(),
        actor: None,
        csrf: Some(session.csrf),
        password_set: Some(true),
    };
    let mut response = Json(info).into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    no_store(&mut response);
    Ok(response)
}

fn refused(refusal: TryRefusal) -> Failure {
    match refusal {
        TryRefusal::SetupNeeded => CoreError::new(
            ErrorCode::SetupNeeded,
            "no password is set: use the setup code",
        )
        .into(),
        TryRefusal::Wrong => {
            CoreError::new(ErrorCode::Unauthenticated, "the password is wrong").into()
        }
        TryRefusal::TooMany(wait) => {
            let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
            Failure::from(CoreError::new(
                ErrorCode::TooManyAttempts,
                format!("too many tries: wait {seconds} seconds"),
            ))
            .with_retry_after(seconds)
        }
        TryRefusal::Failed(error) => error.into(),
    }
}

#[utoipa::path(post, path = "/v1/auth/setup", request_body = SetupRequest, responses(
    (status = 200, body = AuthSession), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn setup(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Body(body): Body<SetupRequest>,
) -> Result<Response, Failure> {
    must_be_local(&app)?;
    origin(&app, &headers)?;
    note_via(VIA_SETUP);
    let session = app
        .auth
        .setup(&body.code, &body.password, Instant::now())
        .await?;
    signed_in(&app, session)
}

#[utoipa::path(post, path = "/v1/auth/login", request_body = LoginRequest, responses(
    (status = 200, body = AuthSession), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn login(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Body(body): Body<LoginRequest>,
) -> Result<Response, Failure> {
    must_be_local(&app)?;
    origin(&app, &headers)?;
    note_via(VIA_PASSWORD);
    let session = app
        .auth
        .login(&body.password, Instant::now())
        .await
        .map_err(refused)?;
    signed_in(&app, session)
}

fn ended(app: &App) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Some(cookie) = set_cookie(app, "", 0) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

#[utoipa::path(post, path = "/v1/auth/logout", responses(
    (status = 204, description = "The session ended"), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn logout(
    State(app): State<Arc<App>>,
    Extension(identity): Extension<Identity>,
) -> Result<Response, Failure> {
    if let Some(session) = identity.session {
        app.auth.end_session(&session.cookie).await?;
    }
    Ok(ended(&app))
}

#[utoipa::path(post, path = "/v1/auth/sign-out-all", responses(
    (status = 204, description = "Every session ended"),
    (status = "default", body = ErrorEnvelope)))]
pub(super) async fn sign_out_all(State(app): State<Arc<App>>) -> Result<Response, Failure> {
    must_be_on(&app)?;
    app.auth.end_all_sessions().await?;
    Ok(ended(&app))
}

#[utoipa::path(post, path = "/v1/auth/password", request_body = PasswordChange, responses(
    (status = 204, description = "The password was changed"),
    (status = "default", body = ErrorEnvelope)))]
pub(super) async fn change_password(
    State(app): State<Arc<App>>,
    Extension(identity): Extension<Identity>,
    Body(body): Body<PasswordChange>,
) -> Result<StatusCode, Failure> {
    must_be_local(&app)?;
    let keep = identity.session.as_ref().map(|s| s.cookie.as_str());
    if !app.auth.password_is_set().await? {
        // The first password: a signed-in browser may set it without a setup
        // code. A token has no session and has to ask for a code.
        let Some(keep) = keep else {
            return Err(Failure::invalid("no password is set: use a setup code"));
        };
        app.auth
            .set_first_password(&body.new, keep)
            .await
            .map_err(|refusal| match refusal {
                // Someone else set one a moment ago: the current one is needed now.
                TryRefusal::Wrong => {
                    Failure::invalid("the password is set: the current one is needed")
                }
                other => refused(other),
            })?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let Some(current) = body.current.as_deref() else {
        return Err(Failure::invalid("the current password is needed"));
    };
    app.auth
        .change_password(current, &body.new, keep, Instant::now())
        .await
        .map_err(|refusal| match refusal {
            // The caller is in; what is missing is a password to change.
            TryRefusal::SetupNeeded => Failure::invalid("no password is set: use a setup code"),
            // A wrong current password is not a lost session.
            TryRefusal::Wrong => Failure::invalid("the current password is wrong"),
            other => refused(other),
        })?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/v1/auth/setup-code", responses(
    (status = 200, body = SetupCode), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn setup_code(State(app): State<Arc<App>>) -> Result<Json<SetupCode>, Failure> {
    must_be_local(&app)?;
    let code = app.auth.new_setup_code(Instant::now())?;
    Ok(Json(SetupCode { code }))
}

#[utoipa::path(get, path = "/v1/auth/session", responses(
    (status = 200, body = AuthSession), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn get_session(
    State(app): State<Arc<App>>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<AuthSession>, Failure> {
    let password_set = if identity.session.is_some() && app.auth.local() {
        Some(app.auth.password_is_set().await?)
    } else {
        None
    };
    let (via, actor) = match identity.caller {
        Caller::Client { via, actor } => (via, actor),
        Caller::Local => (VIA_NONE.to_owned(), None),
    };
    Ok(Json(AuthSession {
        via,
        actor,
        csrf: identity.session.map(|s| s.csrf),
        password_set,
    }))
}

#[derive(serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct LogQuery {
    /// 1 to 1000; 50 by default.
    limit: Option<u32>,
}

#[utoipa::path(get, path = "/v1/auth/log", params(LogQuery), responses(
    (status = 200, body = AuditList), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn audit_log(
    State(app): State<Arc<App>>,
    Params(query): Params<LogQuery>,
) -> Result<Json<AuditList>, Failure> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=1000).contains(&limit) {
        return Err(Failure::invalid("limit is 1 to 1000"));
    }
    let internal = |e: String| CoreError::new(ErrorCode::Internal, e);
    let mut items = Vec::new();
    for row in app.auth.log(limit).await? {
        let at = OffsetDateTime::from_unix_timestamp(row.at)
            .map_err(|e| internal(e.to_string()))?
            .format(&Rfc3339)
            .map_err(|e| internal(e.to_string()))?;
        items.push(AuditRow {
            at,
            via: row.via,
            actor: row.actor,
            action: row.action,
            target: row.target,
            size: row.size.and_then(|s| u64::try_from(s).ok()),
            outcome: row.outcome,
        });
    }
    Ok(Json(AuditList { items }))
}
