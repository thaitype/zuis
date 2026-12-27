//! The machine clients, by name (@ref SERVER-1, @ref SERVER-5). Every caller that gets
//! this far has the same rights (@ref PRN-11).

use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use zuis_api::{ClientInfo, ClientList, ClientWithSecret, CreateClient, ErrorEnvelope};
use zuis_core::{CoreError, ErrorCode};
use zuis_store::auth::Client;

use super::App;
use super::error::Failure;
use super::routes::Body;

type Answer<T> = Result<Json<T>, Failure>;

fn info(client: Client) -> Result<ClientInfo, Failure> {
    let internal = |e: String| CoreError::new(ErrorCode::Internal, e);
    let at = OffsetDateTime::from_unix_timestamp(client.created_at)
        .map_err(|e| internal(e.to_string()))?;
    Ok(ClientInfo {
        name: client.name,
        generation: u32::try_from(client.generation).map_err(|e| internal(e.to_string()))?,
        disabled: client.disabled,
        created_at: at.format(&Rfc3339).map_err(|e| internal(e.to_string()))?,
    })
}

fn with_secret(client: Client, secret: String) -> Result<ClientWithSecret, Failure> {
    Ok(ClientWithSecret {
        client: info(client)?,
        secret,
    })
}

/// The `{name}` of a client route.
pub(super) struct ClientName(String);

impl<S: Send + Sync> FromRequestParts<S> for ClientName {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let Path(name) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|e| Failure::invalid(e.body_text()))?;
        Ok(ClientName(name))
    }
}

#[utoipa::path(get, path = "/v1/auth/clients", responses(
    (status = 200, body = ClientList), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn list_clients(State(app): State<Arc<App>>) -> Answer<ClientList> {
    let items = app.auth.clients().await?;
    let items = items.into_iter().map(info).collect::<Result<_, _>>()?;
    Ok(Json(ClientList { items }))
}

#[utoipa::path(post, path = "/v1/auth/clients", request_body = CreateClient, responses(
    (status = 201, body = ClientWithSecret), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn add_client(
    State(app): State<Arc<App>>,
    Body(body): Body<CreateClient>,
) -> Result<(StatusCode, Json<ClientWithSecret>), Failure> {
    let (client, secret) = app.auth.add_client(&body.name).await?;
    Ok((StatusCode::CREATED, Json(with_secret(client, secret)?)))
}

#[utoipa::path(post, path = "/v1/auth/clients/{name}/disable", params(("name" = String, Path)),
    responses((status = 200, body = ClientInfo), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn disable_client(
    State(app): State<Arc<App>>,
    ClientName(name): ClientName,
) -> Answer<ClientInfo> {
    Ok(Json(info(app.auth.disable_client(&name).await?)?))
}

#[utoipa::path(post, path = "/v1/auth/clients/{name}/enable", params(("name" = String, Path)),
    responses((status = 200, body = ClientInfo), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn enable_client(
    State(app): State<Arc<App>>,
    ClientName(name): ClientName,
) -> Answer<ClientInfo> {
    Ok(Json(info(app.auth.enable_client(&name).await?)?))
}

#[utoipa::path(post, path = "/v1/auth/clients/{name}/rotate", params(("name" = String, Path)),
    responses((status = 200, body = ClientWithSecret), (status = "default", body = ErrorEnvelope)))]
pub(super) async fn rotate_client(
    State(app): State<Arc<App>>,
    ClientName(name): ClientName,
) -> Answer<ClientWithSecret> {
    let (client, secret) = app.auth.rotate_client(&name).await?;
    Ok(Json(with_secret(client, secret)?))
}
