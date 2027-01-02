use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::pin::Pin;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response, Url};
use serde::de::DeserializeOwned;

use crate::Interrupt;
use crate::types::*;

/// A start waits up to 30 s for the agent and a stop up to 20 s.
const TIMEOUT: Duration = Duration::from_secs(90);

const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);

/// `application/x-www-form-urlencoded` escaping of one value.
fn form_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'*' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("invalid server URL: {0}")]
    Url(String),
    /// Nothing was sent: `.` and `..` mean something else in a URL.
    #[error("invalid bot name: {0:?}")]
    Name(String),
    /// Nothing was sent.
    #[error("cannot reach zuisd: {0}")]
    Unreachable(String),
    /// The request may have been carried out.
    #[error("no usable answer from zuisd: {0}")]
    Lost(String),
    /// The identity provider of a client could not be used (@ref CLI-3).
    #[error("the identity provider: {0}")]
    Issuer(String),
    #[error("{}: {}", error.code, error.message)]
    Api {
        status: u16,
        error: ApiError,
        /// The answer as it came.
        body: String,
    },
}

fn transport(error: reqwest::Error) -> ClientError {
    if error.is_connect() {
        ClientError::Unreachable(error.to_string())
    } else {
        ClientError::Lost(error.to_string())
    }
}

/// A request that has an answer. Await it for the value, or take [`Call::body`]
/// for the answer as zuisd wrote it, with whatever this version does not know.
#[must_use]
pub struct Call<T> {
    request: Result<RequestBuilder, ClientError>,
    answer: PhantomData<fn() -> T>,
}

impl<T> Call<T> {
    fn new(request: Result<RequestBuilder, ClientError>) -> Self {
        Self {
            request,
            answer: PhantomData,
        }
    }
}

impl<T: DeserializeOwned> Call<T> {
    pub async fn body(self) -> Result<String, ClientError> {
        Client::answer(self.request?)
            .await?
            .text()
            .await
            .map_err(transport)
    }

    pub fn parse(body: &str) -> Result<T, ClientError> {
        serde_json::from_str(body).map_err(|e| ClientError::Lost(e.to_string()))
    }
}

impl<T: DeserializeOwned + 'static> IntoFuture for Call<T> {
    type Output = Result<T, ClientError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move { Self::parse(&self.body().await?) })
    }
}

/// A client for one zuisd (@ref API-2).
#[derive(Debug, Clone)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
    bearer: Option<String>,
}

impl Client {
    /// `base` is something like `http://127.0.0.1:7420`.
    pub fn new(base: &str) -> Result<Self, ClientError> {
        let base = Url::parse(base).map_err(|e| ClientError::Url(e.to_string()))?;
        if base.scheme() != "http" || base.host_str().is_none() {
            return Err(ClientError::Url("expected http://host:port".into()));
        }
        let http = crate::tls::builder()
            // A proxy from the environment must not see local requests.
            .no_proxy()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| ClientError::Url(e.to_string()))?;
        Ok(Self {
            base,
            http,
            bearer: None,
        })
    }

    /// Sends `token` as `Authorization: Bearer` with every request.
    pub fn with_bearer(mut self, token: impl Into<String>) -> Self {
        self.bearer = Some(token.into());
        self
    }

    /// Building the URL would drop `.` and `..` and reach another route. Say so
    /// before anything is sent.
    pub fn check_name(name: &str) -> Result<(), ClientError> {
        if matches!(name, "." | "..") {
            return Err(ClientError::Name(name.to_owned()));
        }
        Ok(())
    }

    /// Each segment is escaped, so a name cannot change the route.
    fn request(&self, method: Method, segments: &[&str]) -> Result<RequestBuilder, ClientError> {
        for segment in segments {
            Self::check_name(segment)?;
        }
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        let mut request = self.http.request(method.clone(), url);
        if let Some(token) = &self.bearer {
            request = request.bearer_auth(token);
        }
        // zuisd asks this of every POST, with or without a body.
        if method == Method::POST {
            Ok(request.header(reqwest::header::CONTENT_TYPE, "application/json"))
        } else {
            Ok(request)
        }
    }

    /// The OAuth client credentials grant at `token_url`: a token for the
    /// client `name`. The secret goes in HTTP Basic auth. Nothing is kept.
    pub async fn fetch_token(
        token_url: &str,
        name: &str,
        secret: &str,
    ) -> Result<String, ClientError> {
        Self::fetch_token_for(token_url, name, secret, None).await
    }

    /// The same at the token URL of an identity provider, which wants the
    /// `audience` that zuis is. Its failures are the provider's, not zuisd's.
    pub async fn fetch_token_for(
        token_url: &str,
        name: &str,
        secret: &str,
        audience: Option<&str>,
    ) -> Result<String, ClientError> {
        let url = Url::parse(token_url).map_err(|e| ClientError::Url(e.to_string()))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(ClientError::Url(format!(
                "{token_url}: must be an http or https address"
            )));
        }
        let http = crate::tls::builder()
            .no_proxy()
            .timeout(TOKEN_TIMEOUT)
            .build()
            .map_err(|e| ClientError::Url(e.to_string()))?;
        // RFC 6749 2.3.1: both are form-encoded before they are joined.
        let request = http
            .post(url)
            .basic_auth(form_encode(name), Some(form_encode(secret)))
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(match audience {
                Some(audience) => {
                    format!(
                        "grant_type=client_credentials&audience={}",
                        form_encode(audience)
                    )
                }
                None => "grant_type=client_credentials".to_owned(),
            });
        if audience.is_some() {
            return Self::provider_token(request).await;
        }
        let body = Self::answer(request)
            .await?
            .text()
            .await
            .map_err(transport)?;
        let token: TokenResponse =
            serde_json::from_str(&body).map_err(|e| ClientError::Lost(e.to_string()))?;
        Ok(token.access_token)
    }

    /// The answer of an identity provider to the client credentials grant: a
    /// token, or the OAuth error it gives (RFC 6749 5.2).
    async fn provider_token(request: RequestBuilder) -> Result<String, ClientError> {
        let down = |e: reqwest::Error| {
            let why = if e.is_timeout() {
                "it did not answer in time"
            } else if e.is_connect() {
                "cannot connect"
            } else {
                "the request failed"
            };
            ClientError::Issuer(why.into())
        };
        let response = request.send().await.map_err(down)?;
        let status = response.status();
        let body = response.text().await.map_err(down)?;
        if status.is_success() {
            // Only the token is needed: a provider may leave out the rest.
            return serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("access_token")?.as_str().map(str::to_owned))
                .ok_or_else(|| ClientError::Issuer("its answer holds no token".into()));
        }
        let said: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let text = |name: &str| said.get(name).and_then(|v| v.as_str()).map(str::to_owned);
        if !(400..500).contains(&status.as_u16()) {
            return Err(ClientError::Issuer(format!("it answered {status}")));
        }
        Err(ClientError::Api {
            status: status.as_u16(),
            error: ApiError {
                code: text("error").unwrap_or_else(|| "invalid_client".into()),
                message: text("error_description")
                    .unwrap_or_else(|| "the identity provider refused the client".into()),
                retry_safe: false,
                detail: None,
            },
            body,
        })
    }

    async fn answer(request: RequestBuilder) -> Result<Response, ClientError> {
        let response = request.send().await.map_err(transport)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let lost = |e: String| ClientError::Lost(format!("status {status}: {e}"));
        let body = response.text().await.map_err(|e| lost(e.to_string()))?;
        let envelope: ErrorEnvelope =
            serde_json::from_str(&body).map_err(|e| lost(e.to_string()))?;
        Err(ClientError::Api {
            status: status.as_u16(),
            error: envelope.error,
            body,
        })
    }

    /// `limit` and `offset` count from the newest turn; `since` is an index.
    pub fn transcript(
        &self,
        name: &str,
        limit: Option<usize>,
        offset: usize,
        since: Option<usize>,
    ) -> Call<Transcript> {
        let mut query = vec![("offset", offset.to_string())];
        query.extend(limit.map(|limit| ("limit", limit.to_string())));
        query.extend(since.map(|since| ("since", since.to_string())));
        let request = self.request(Method::GET, &["v1", "bots", name, "transcript"]);
        Call::new(request.map(|r| r.query(&query)))
    }

    pub fn sessions(&self, name: &str) -> Call<SessionList> {
        Call::new(self.request(Method::GET, &["v1", "bots", name, "sessions"]))
    }

    pub fn teams(&self) -> Call<TeamsDoc> {
        Call::new(self.request(Method::GET, &["v1", "teams"]))
    }

    /// `teams` is a document as read, with the changes: its `rev` says which.
    pub fn put_teams(&self, teams: &TeamsDoc) -> Call<TeamsDoc> {
        let request = self.request(Method::PUT, &["v1", "teams"]);
        Call::new(request.map(|r| r.json(teams)))
    }

    /// How to authenticate: whether auth is on, and where to get a token.
    pub fn auth_status(&self) -> Call<AuthStatus> {
        Call::new(self.request(Method::GET, &["v1", "auth", "status"]))
    }

    /// A new setup code. It sets a new password through `POST /v1/auth/setup`.
    pub fn setup_code(&self) -> Call<SetupCode> {
        Call::new(self.request(Method::POST, &["v1", "auth", "setup-code"]))
    }

    /// Changes the instance password. Every session ends, as the caller has none.
    pub async fn change_password(&self, change: &PasswordChange) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "auth", "password"])?;
        Self::answer(request.json(change)).await.map(drop)
    }

    pub async fn sign_out_all(&self) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "auth", "sign-out-all"])?;
        Self::answer(request).await.map(drop)
    }

    /// The newest `limit` rows of the audit log, newest first.
    pub fn audit_log(&self, limit: Option<u32>) -> Call<AuditList> {
        let request = self.request(Method::GET, &["v1", "auth", "log"]);
        Call::new(request.map(|r| match limit {
            Some(limit) => r.query(&[("limit", limit)]),
            None => r,
        }))
    }

    pub fn clients(&self) -> Call<ClientList> {
        Call::new(self.request(Method::GET, &["v1", "auth", "clients"]))
    }

    /// Makes a client. Its secret is in the answer and nowhere else, once.
    pub fn add_client(&self, client: &CreateClient) -> Call<ClientWithSecret> {
        let request = self.request(Method::POST, &["v1", "auth", "clients"]);
        Call::new(request.map(|r| r.json(client)))
    }

    pub fn disable_client(&self, name: &str) -> Call<ClientInfo> {
        Call::new(self.request(Method::POST, &["v1", "auth", "clients", name, "disable"]))
    }

    pub fn enable_client(&self, name: &str) -> Call<ClientInfo> {
        Call::new(self.request(Method::POST, &["v1", "auth", "clients", name, "enable"]))
    }

    /// A new secret, shown once; the client's old tokens end.
    pub fn rotate_client(&self, name: &str) -> Call<ClientWithSecret> {
        Call::new(self.request(Method::POST, &["v1", "auth", "clients", name, "rotate"]))
    }

    /// `GET /v1/health`: needs no credential.
    pub fn alive(&self) -> Call<Alive> {
        Call::new(self.request(Method::GET, &["v1", "health"]))
    }

    /// `GET /v1/health/engines`: the version and each engine.
    pub fn health(&self) -> Call<Health> {
        Call::new(self.request(Method::GET, &["v1", "health", "engines"]))
    }

    pub fn profiles(&self) -> Call<ProfileList> {
        Call::new(self.request(Method::GET, &["v1", "profiles"]))
    }

    pub fn create_profile(&self, profile: &CreateProfile) -> Call<ProfileInfo> {
        let request = self.request(Method::POST, &["v1", "profiles"]);
        Call::new(request.map(|r| r.json(profile)))
    }

    pub async fn remove_profile(&self, name: &str) -> Result<(), ClientError> {
        let request = self.request(Method::DELETE, &["v1", "profiles", name])?;
        Self::answer(request).await.map(drop)
    }

    pub fn bots(
        &self,
        query: Option<&str>,
        after: Option<&str>,
        limit: Option<u32>,
    ) -> Call<BotList> {
        let limit = limit.map(|l| l.to_string());
        let pairs = [("q", query), ("after", after), ("limit", limit.as_deref())];
        let request = self
            .request(Method::GET, &["v1", "bots"])
            .map(|mut request| {
                for (key, value) in pairs {
                    if let Some(value) = value {
                        request = request.query(&[(key, value)]);
                    }
                }
                request
            });
        Call::new(request)
    }

    pub fn bot(&self, name: &str) -> Call<BotInfo> {
        Call::new(self.request(Method::GET, &["v1", "bots", name]))
    }

    pub fn create(&self, bot: &CreateBot) -> Call<BotInfo> {
        let request = self.request(Method::POST, &["v1", "bots"]);
        Call::new(request.map(|r| r.json(bot)))
    }

    pub fn start(&self, name: &str, how: &StartBot) -> Call<BotInfo> {
        let request = self.request(Method::POST, &["v1", "bots", name, "start"]);
        Call::new(request.map(|r| r.json(how)))
    }

    pub fn stop(&self, name: &str) -> Call<BotInfo> {
        Call::new(self.request(Method::POST, &["v1", "bots", name, "stop"]))
    }

    /// The home of the bot is kept.
    /// What the remove left behind, if it left something (a kept volume): the answer, and the
    /// body as zuisd sent it.
    pub async fn remove(
        &self,
        name: &str,
        force: bool,
    ) -> Result<Option<(BotRemoved, String)>, ClientError> {
        let request = self.request(Method::DELETE, &["v1", "bots", name])?;
        let response = Self::answer(request.query(&[("force", force)])).await?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let body = response.text().await.map_err(transport)?;
        serde_json::from_str::<BotRemoved>(&body)
            .map(|removed| Some((removed, body)))
            .map_err(|e| ClientError::Lost(e.to_string()))
    }

    pub fn runtimes(&self) -> Call<RuntimeList> {
        Call::new(self.request(Method::GET, &["v1", "runtimes"]))
    }

    pub fn send(&self, name: &str, text: &str) -> Call<SendResult> {
        self.send_from(name, text, None)
    }

    /// A send that says which bot it is from (@ref SERVER-6).
    pub fn send_from(&self, name: &str, text: &str, from_bot: Option<&str>) -> Call<SendResult> {
        self.send_as(name, text, from_bot, None)
    }

    /// A send in a mode: `queue`, `steer` or `now`, and the bot's default with
    /// none (@ref CORE-14).
    pub fn send_as(
        &self,
        name: &str,
        text: &str,
        from_bot: Option<&str>,
        mode: Option<&str>,
    ) -> Call<SendResult> {
        let request = self.request(Method::POST, &["v1", "bots", name, "messages"]);
        let message = SendMessage {
            text: text.into(),
            from_bot: from_bot.map(str::to_owned),
            mode: mode.map(str::to_owned),
        };
        Call::new(request.map(|r| r.json(&message)))
    }

    /// `GET /v1/bots/{name}/queue`: what waits, in order.
    pub fn queue(&self, name: &str) -> Call<Queue> {
        Call::new(self.request(Method::GET, &["v1", "bots", name, "queue"]))
    }

    /// `DELETE /v1/bots/{name}/queue[/{id}]`: one waiting message, or every one.
    pub async fn delete_queued(&self, name: &str, id: Option<i64>) -> Result<(), ClientError> {
        let id = id.map(|id| id.to_string());
        let mut path = vec!["v1", "bots", name, "queue"];
        path.extend(id.as_deref());
        let request = self.request(Method::DELETE, &path)?;
        Self::answer(request).await.map(drop)
    }

    /// `POST /v1/bots/{name}/queue/{id}/move`.
    pub fn move_queued(&self, name: &str, id: i64, before: Option<i64>) -> Call<Queue> {
        let id = id.to_string();
        let request = self.request(Method::POST, &["v1", "bots", name, "queue", &id, "move"]);
        Call::new(request.map(|r| r.json(&QueueMove { before })))
    }

    /// `GET /v1/logs`: a page of the send log.
    pub fn logs(&self, query: &LogsQuery) -> Call<LogPage> {
        let request = self.request(Method::GET, &["v1", "logs"]);
        Call::new(request.map(|r| r.query(query)))
    }

    pub async fn resize(&self, name: &str, size: &ResizePane) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "resize"])?;
        Self::answer(request.json(size)).await.map(drop)
    }

    pub async fn keys(&self, name: &str, keys: &SendKeys) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "keys"])?;
        Self::answer(request.json(keys)).await.map(drop)
    }

    /// Ends the turn under way; `from_bot` is the bot that asks.
    pub async fn interrupt(&self, name: &str, from_bot: Option<&str>) -> Result<(), ClientError> {
        let body = Interrupt {
            from_bot: from_bot.map(str::to_owned),
        };
        let request = self.request(Method::POST, &["v1", "bots", name, "interrupt"])?;
        Self::answer(request.json(&body)).await.map(drop)
    }

    pub fn screen(&self, name: &str, lines: u16) -> Call<Screen> {
        let request = self.request(Method::GET, &["v1", "bots", name, "screen"]);
        Call::new(request.map(|r| r.query(&[("lines", lines)])))
    }
}

#[cfg(test)]
#[path = "../tests/unit/client.rs"]
mod tests;
