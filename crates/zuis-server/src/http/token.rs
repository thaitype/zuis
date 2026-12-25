//! `GET /v1/auth/status` and `POST /v1/auth/token` (SERVER-1, SERVER-5).

use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use zuis_api::{AuthStatus, ErrorEnvelope, OidcStatus, TokenRequest, TokenResponse};
use zuis_core::{CoreError, ErrorCode};

use super::App;
use super::audit::note_actor;
use super::error::Failure;
use crate::auth::TokenRefusal;
use crate::auth::crypto::unbase64;

/// A token request is a few short fields.
const MAX_FORM: usize = 8 * 1024;
const MAX_ID: usize = 256;

#[utoipa::path(get, path = "/v1/auth/status", responses((status = 200, body = AuthStatus)))]
pub(super) async fn status(State(app): State<Arc<App>>, headers: HeaderMap) -> Json<AuthStatus> {
    let enabled = app.auth.enabled();
    let token_url = enabled
        .then(|| match &app.public_url {
            Some(url) => Some(format!("{url}/v1/auth/token")),
            // No TLS here: a host that is not the public one is plain http.
            None => headers
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .map(|host| format!("http://{host}/v1/auth/token")),
        })
        .flatten();
    Json(AuthStatus {
        auth: enabled,
        ways: app.auth.ways().into_iter().map(Into::into).collect(),
        token_url: token_url.filter(|_| app.auth.local()),
        oidc: app
            .auth
            .oidc_status()
            .map(|(token_url, audience)| OidcStatus {
                token_url,
                audience,
            }),
    })
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let pair = text.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(pair, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// `application/x-www-form-urlencoded` as a list. `None` for a bad escape or a
/// name given twice.
fn form(body: &str) -> Option<Vec<(String, String)>> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for pair in body.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (name, value) = (percent_decode(name)?, percent_decode(value)?);
        if fields.iter().any(|(n, _)| *n == name) {
            return None;
        }
        fields.push((name, value));
    }
    Some(fields)
}

/// The id and secret of HTTP Basic auth, if the request has that header.
fn basic(headers: &HeaderMap) -> Result<Option<(String, String)>, ()> {
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return Ok(None);
    };
    let Some((scheme, rest)) = value.split_once(' ') else {
        return Ok(None);
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return Ok(None);
    }
    let decoded = unbase64(rest.trim())
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or(())?;
    let (id, secret) = decoded.split_once(':').ok_or(())?;
    // RFC 6749 2.3.1: both are form-encoded before they are joined.
    Ok(Some((
        percent_decode(id).ok_or(())?,
        percent_decode(secret).ok_or(())?,
    )))
}

fn invalid(message: &str) -> Failure {
    Failure::invalid(message)
}

fn invalid_client(message: &str) -> Failure {
    CoreError::new(ErrorCode::InvalidClient, message).into()
}

/// The client credentials of the request, from Basic auth or from the form.
fn credentials(
    headers: &HeaderMap,
    fields: &[(String, String)],
) -> Result<(String, String), Failure> {
    let field = |name: &str| {
        fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let basic = basic(headers).map_err(|()| invalid("the Basic credentials are not valid"))?;
    match (basic, field("client_id"), field("client_secret")) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            Err(invalid("send the client credentials one way, not two"))
        }
        (Some(pair), None, None) => Ok(pair),
        (None, Some(id), Some(secret)) => Ok((id, secret)),
        (None, _, _) => Err(invalid_client("client_id and client_secret are needed")),
    }
}

#[utoipa::path(post, path = "/v1/auth/token",
    request_body(content = TokenRequest, content_type = "application/x-www-form-urlencoded"),
    responses((status = 200, body = TokenResponse), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn token(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Failure> {
    if !app.auth.enabled() {
        return Err(invalid_client("auth is off: no token is needed"));
    }
    if !app.auth.local() {
        return Err(Failure::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such route",
        ));
    }
    if body.len() > MAX_FORM {
        return Err(invalid("the request is too large"));
    }
    let text = std::str::from_utf8(&body).map_err(|_| invalid("the body is not UTF-8"))?;
    let fields = form(text).ok_or_else(|| invalid("the body is not valid form data"))?;
    if fields
        .iter()
        .find(|(n, _)| n == "grant_type")
        .map(|(_, v)| v.as_str())
        != Some("client_credentials")
    {
        return Err(invalid("grant_type must be client_credentials"));
    }
    let (id, secret) = credentials(&headers, &fields)?;
    note_actor(&id);
    if id.is_empty() || id.len() > MAX_ID {
        return Err(invalid_client("the client name or secret is wrong"));
    }
    match app.auth.token(&id, &secret, Instant::now()).await {
        Ok(token) => {
            let answer = TokenResponse {
                access_token: token.value,
                token_type: "Bearer".into(),
                expires_in: u64::try_from(token.expires_in).unwrap_or(0),
            };
            let mut response = (StatusCode::OK, Json(answer)).into_response();
            let no_store = HeaderValue::from_static("no-store");
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, no_store);
            response
                .headers_mut()
                .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
            Ok(response)
        }
        Err(TokenRefusal::InvalidClient) => {
            let mut response =
                invalid_client("the client name or secret is wrong, or the client is off")
                    .into_response();
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Basic"));
            Ok(response)
        }
        Err(TokenRefusal::TooMany(wait)) => {
            let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
            let mut response = Failure::from(CoreError::new(
                ErrorCode::TooManyAttempts,
                format!("too many tries: wait {seconds} seconds"),
            ))
            .into_response();
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            Ok(response)
        }
        Err(TokenRefusal::Failed(error)) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_decoded_and_a_double_name_or_bad_escape_is_not() {
        let fields =
            form("grant_type=client_credentials&client_id=a%20b&client_secret=x%2By+z").unwrap();
        assert_eq!(fields[1].1, "a b");
        assert_eq!(fields[2].1, "x+y z");
        assert!(form("a=1&a=2").is_none());
        assert!(form("a=%zz").is_none());
        assert!(form("a=%4").is_none());
        assert!(form("a=%ff").is_none(), "not UTF-8");
        assert_eq!(form("").unwrap().len(), 0);
    }

    #[test]
    fn basic_credentials_are_form_decoded_after_base64() {
        let mut headers = HeaderMap::new();
        // local:s%3Acret  (a colon in the secret, escaped)
        headers.insert(
            header::AUTHORIZATION,
            "Basic bG9jYWw6cyUzQWNyZXQ=".parse().unwrap(),
        );
        assert_eq!(basic(&headers), Ok(Some(("local".into(), "s:cret".into()))));
        headers.insert(header::AUTHORIZATION, "Basic !!".parse().unwrap());
        assert_eq!(basic(&headers), Err(()));
        headers.insert(header::AUTHORIZATION, "Bearer abc".parse().unwrap());
        assert_eq!(basic(&headers), Ok(None));
    }
}
