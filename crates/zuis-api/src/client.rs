use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::pin::Pin;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response, Url};
use serde::de::DeserializeOwned;

use crate::types::*;

/// A start waits up to 30 s for the agent and a stop up to 20 s.
const TIMEOUT: Duration = Duration::from_secs(90);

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

/// A client for one zuisd (API-2).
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
        let http = reqwest::Client::builder()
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

    /// Each segment is escaped, so a name cannot change the route.
    fn request(&self, method: Method, segments: &[&str]) -> Result<RequestBuilder, ClientError> {
        // Building the URL would drop these and reach another route.
        if let Some(dots) = segments.iter().find(|s| matches!(**s, "." | "..")) {
            return Err(ClientError::Name((*dots).to_owned()));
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

    pub fn health(&self) -> Call<Health> {
        Call::new(self.request(Method::GET, &["v1", "health"]))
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
    pub async fn remove(&self, name: &str, force: bool) -> Result<(), ClientError> {
        let request = self.request(Method::DELETE, &["v1", "bots", name])?;
        Self::answer(request.query(&[("force", force)]))
            .await
            .map(drop)
    }

    pub fn send(&self, name: &str, text: &str) -> Call<SendResult> {
        let request = self.request(Method::POST, &["v1", "bots", name, "messages"]);
        let message = SendMessage { text: text.into() };
        Call::new(request.map(|r| r.json(&message)))
    }

    pub async fn resize(&self, name: &str, size: &ResizePane) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "resize"])?;
        Self::answer(request.json(size)).await.map(drop)
    }

    pub async fn keys(&self, name: &str, keys: &SendKeys) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "keys"])?;
        Self::answer(request.json(keys)).await.map(drop)
    }

    pub fn screen(&self, name: &str, lines: u16) -> Call<Screen> {
        let request = self.request(Method::GET, &["v1", "bots", name, "screen"]);
        Call::new(request.map(|r| r.query(&[("lines", lines)])))
    }
}
