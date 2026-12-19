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
    /// zuisd refused.
    #[error("{}: {}", error.code, error.message)]
    Api { status: u16, error: ApiError },
}

fn transport(error: reqwest::Error) -> ClientError {
    if error.is_connect() {
        ClientError::Unreachable(error.to_string())
    } else {
        ClientError::Lost(error.to_string())
    }
}

/// A client for one zuisd.
#[derive(Debug, Clone)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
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
        Ok(Self { base, http })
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
        let request = self.http.request(method.clone(), url);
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
        let envelope: ErrorEnvelope = response
            .json()
            .await
            .map_err(|e| ClientError::Lost(format!("status {status}: {e}")))?;
        Err(ClientError::Api {
            status: status.as_u16(),
            error: envelope.error,
        })
    }

    async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, ClientError> {
        Self::answer(request).await?.json().await.map_err(transport)
    }

    pub async fn health(&self) -> Result<Health, ClientError> {
        Self::json(self.request(Method::GET, &["v1", "health"])?).await
    }

    pub async fn profiles(&self) -> Result<ProfileList, ClientError> {
        Self::json(self.request(Method::GET, &["v1", "profiles"])?).await
    }

    pub async fn bots(
        &self,
        query: Option<&str>,
        after: Option<&str>,
        limit: Option<u32>,
    ) -> Result<BotList, ClientError> {
        let mut request = self.request(Method::GET, &["v1", "bots"])?;
        let limit = limit.map(|l| l.to_string());
        for (key, value) in [("q", query), ("after", after), ("limit", limit.as_deref())] {
            if let Some(value) = value {
                request = request.query(&[(key, value)]);
            }
        }
        Self::json(request).await
    }

    pub async fn bot(&self, name: &str) -> Result<BotInfo, ClientError> {
        Self::json(self.request(Method::GET, &["v1", "bots", name])?).await
    }

    pub async fn create(&self, bot: &CreateBot) -> Result<BotInfo, ClientError> {
        Self::json(self.request(Method::POST, &["v1", "bots"])?.json(bot)).await
    }

    pub async fn start(&self, name: &str, resume: bool) -> Result<BotInfo, ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "start"])?;
        Self::json(request.json(&StartBot { resume })).await
    }

    pub async fn stop(&self, name: &str) -> Result<BotInfo, ClientError> {
        Self::json(self.request(Method::POST, &["v1", "bots", name, "stop"])?).await
    }

    /// The home of the bot is kept.
    pub async fn remove(&self, name: &str, force: bool) -> Result<(), ClientError> {
        let request = self
            .request(Method::DELETE, &["v1", "bots", name])?
            .query(&[("force", force)]);
        Self::answer(request).await.map(drop)
    }

    pub async fn send(&self, name: &str, text: &str) -> Result<SendResult, ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "messages"])?;
        let message = SendMessage { text: text.into() };
        Self::json(request.json(&message)).await
    }

    pub async fn keys(&self, name: &str, keys: &SendKeys) -> Result<(), ClientError> {
        let request = self.request(Method::POST, &["v1", "bots", name, "keys"])?;
        Self::answer(request.json(keys)).await.map(drop)
    }

    pub async fn screen(&self, name: &str, lines: u16) -> Result<Screen, ClientError> {
        let request = self
            .request(Method::GET, &["v1", "bots", name, "screen"])?
            .query(&[("lines", lines)]);
        Self::json(request).await
    }
}
