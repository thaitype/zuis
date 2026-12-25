use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use zuis_api::{ApiError, ErrorEnvelope};
use zuis_core::{CoreError, ErrorCode};

pub fn status_of(code: ErrorCode) -> StatusCode {
    use ErrorCode as C;
    match code {
        C::InvalidRequest | C::InvalidKey => StatusCode::BAD_REQUEST,
        C::BotNotFound | C::ProfileNotFound | C::ClientNotFound => StatusCode::NOT_FOUND,
        C::BotExists
        | C::ProfileExists
        | C::ProfileReadOnly
        | C::ProfileInUse
        | C::HomeNotEmpty
        | C::HomeNotAllowed
        | C::ClientExists
        | C::ClientInUse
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
        | C::BotWorking => StatusCode::CONFLICT,
        C::MessageTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        C::ProfileUnknown | C::ProfileUnknownKind | C::Unsupported | C::TranscriptUnreadable => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        C::BotBusy | C::TooManyAttempts => StatusCode::TOO_MANY_REQUESTS,
        C::Unauthenticated | C::InvalidClient => StatusCode::UNAUTHORIZED,
        C::EngineFailed | C::StartFailed | C::ContinueFailed => StatusCode::BAD_GATEWAY,
        C::EngineUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        C::StartTimeout => StatusCode::GATEWAY_TIMEOUT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[derive(Debug)]
pub(crate) struct Failure(StatusCode, ApiError);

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
        )
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        CoreError::new(ErrorCode::InvalidRequest, message).into()
    }
}

impl Failure {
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
        )
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorEnvelope { error: self.1 })).into_response()
    }
}
