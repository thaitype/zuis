use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use zuis_api::{ApiError, ErrorEnvelope};
use zuis_core::{CoreError, ErrorCode};

pub fn status_of(code: ErrorCode) -> StatusCode {
    use ErrorCode as C;
    match code {
        C::InvalidRequest | C::InvalidKey | C::SetupCodeInvalid => StatusCode::BAD_REQUEST,
        C::CsrfFailed => StatusCode::FORBIDDEN,
        C::BotNotFound | C::ProfileNotFound | C::ClientNotFound => StatusCode::NOT_FOUND,
        C::BotExists
        | C::ProfileExists
        | C::ProfileReadOnly
        | C::ProfileInUse
        | C::HomeNotEmpty
        | C::HomeNotAllowed
        | C::ClientExists
        | C::ClientInUse
        | C::SetupDone
        | C::BotRunning
        | C::BotNotStarted
        | C::StaleEpoch
        | C::StaleRev
        | C::KeyNotAllowed
        | C::BotMissing
        | C::BotAmbiguous
        | C::BotNotRunning
        | C::BotBlocked
        | C::NoSession
        | C::SessionNotFound
        | C::BotNotReady
        | C::LogsReset
        | C::RuntimeGone
        | C::BotWorking
        | C::QueueItemGone => StatusCode::CONFLICT,
        C::MessageTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        C::ProfileUnknown
        | C::ProfileUnknownKind
        | C::ProfileNotForRuntime
        | C::RuntimeUnknown
        | C::Unsupported
        | C::TranscriptUnreadable => StatusCode::UNPROCESSABLE_ENTITY,
        C::BotBusy | C::TooManyAttempts => StatusCode::TOO_MANY_REQUESTS,
        C::Unauthenticated | C::InvalidClient | C::SetupNeeded => StatusCode::UNAUTHORIZED,
        C::EngineFailed | C::StartFailed | C::ContinueFailed | C::OidcFailed => {
            StatusCode::BAD_GATEWAY
        }
        C::EngineUnavailable | C::IdpUnavailable | C::RuntimeUnavailable => {
            StatusCode::SERVICE_UNAVAILABLE
        }
        C::StartTimeout => StatusCode::GATEWAY_TIMEOUT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[derive(Debug)]
pub(crate) struct Failure(StatusCode, ApiError, Option<u64>);

impl Failure {
    /// For what only HTTP can get wrong.
    pub(crate) fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self(
            status,
            ApiError {
                code: code.into(),
                message: message.into(),
                retry_safe: false,
                detail: None,
            },
            None,
        )
    }

    /// Says how many seconds to wait, in `Retry-After`.
    pub(crate) fn with_retry_after(mut self, seconds: u64) -> Self {
        self.2 = Some(seconds);
        self
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        CoreError::new(ErrorCode::InvalidRequest, message).into()
    }
}

impl Failure {
    pub(crate) fn into_parts(self) -> (StatusCode, ApiError) {
        (self.0, self.1)
    }

    pub(crate) fn into_error(self) -> ApiError {
        self.1
    }
}

impl From<CoreError> for Failure {
    fn from(error: CoreError) -> Self {
        Self(
            status_of(error.code),
            ApiError {
                code: error.code.as_str().into(),
                message: error.message,
                retry_safe: error.retry_safe,
                detail: error.detail,
            },
            None,
        )
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = (self.0, Json(ErrorEnvelope { error: self.1 })).into_response();
        if let Some(seconds) = self.2
            && let Ok(value) = axum::http::HeaderValue::from_str(&seconds.to_string())
        {
            response
                .headers_mut()
                .insert(axum::http::header::RETRY_AFTER, value);
        }
        response
    }
}
