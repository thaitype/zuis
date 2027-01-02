/// Stable error codes. Callers match on these, not on messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorCode {
    InvalidRequest,
    InvalidKey,
    /// A key that this kind of agent must not get.
    KeyNotAllowed,
    BotNotFound,
    BotExists,
    HomeNotEmpty,
    BotRunning,
    BotNotStarted,
    StaleEpoch,
    StaleRev,
    BotMissing,
    BotAmbiguous,
    BotNotRunning,
    BotBlocked,
    MessageTooLarge,
    ProfileUnknown,
    ProfileUnknownKind,
    ProfileExists,
    ProfileNotFound,
    ProfileReadOnly,
    ProfileInUse,
    /// A profile that a runtime cannot run, such as a host path in a profile of a docker bot.
    ProfileNotForRuntime,
    Unsupported,
    TranscriptUnreadable,
    BotBusy,
    /// The message is being typed, or has left the queue.
    QueueItemGone,
    EngineFailed,
    EngineUnavailable,
    NoSession,
    SessionNotFound,
    BotNotReady,
    BotWorking,
    StartFailed,
    ContinueFailed,
    StartTimeout,
    /// The place a bot ran in was removed outside zuis (@ref CORE-11).
    RuntimeGone,
    /// The runtime cannot be used now, such as Docker that does not answer.
    RuntimeUnavailable,
    /// No runtime of that name.
    RuntimeUnknown,
    /// No credential, or one that does not hold (@ref SERVER-5).
    Unauthenticated,
    /// The client name or secret of a token request is wrong, or the client is off.
    InvalidClient,
    /// A browser that has no session, while no password is set (@ref SERVER-5).
    SetupNeeded,
    /// A write made with the session cookie that lacks the CSRF value or an
    /// `Origin` of zuisd's own.
    CsrfFailed,
    /// The setup code is not the live one: wrong, used, expired or void.
    SetupCodeInvalid,
    /// There is no setup code in play, and a password is set.
    SetupDone,
    /// The identity provider refused or sent something that does not check.
    OidcFailed,
    /// The identity provider does not answer (@ref SERVER-7).
    IdpUnavailable,
    /// Too many tries of a secret (@ref SERVER-8).
    TooManyAttempts,
    /// A client of that name is there already.
    ClientExists,
    ClientNotFound,
    /// The client is the last one that lets anyone in.
    ClientInUse,
    /// The home of a bot would hold, or lie inside, what zuisd keeps secret.
    HomeNotAllowed,
    /// The reader holds the id of another send log (@ref SERVER-6).
    LogsReset,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidKey => "invalid_key",
            Self::KeyNotAllowed => "key_not_allowed",
            Self::BotNotFound => "bot_not_found",
            Self::BotExists => "bot_exists",
            Self::HomeNotEmpty => "home_not_empty",
            Self::BotRunning => "bot_running",
            Self::BotNotStarted => "bot_not_started",
            Self::StaleEpoch => "stale_epoch",
            Self::StaleRev => "stale_rev",
            Self::BotMissing => "bot_missing",
            Self::BotAmbiguous => "bot_ambiguous",
            Self::BotNotRunning => "bot_not_running",
            Self::BotBlocked => "bot_blocked",
            Self::MessageTooLarge => "message_too_large",
            Self::ProfileUnknown => "profile_unknown",
            Self::ProfileUnknownKind => "profile_unknown_kind",
            Self::ProfileExists => "profile_exists",
            Self::ProfileNotFound => "profile_not_found",
            Self::ProfileReadOnly => "profile_read_only",
            Self::ProfileInUse => "profile_in_use",
            Self::ProfileNotForRuntime => "profile_not_for_runtime",
            Self::Unsupported => "unsupported",
            Self::TranscriptUnreadable => "transcript_unreadable",
            Self::BotBusy => "bot_busy",
            Self::QueueItemGone => "queue_item_gone",
            Self::EngineFailed => "engine_failed",
            Self::EngineUnavailable => "engine_unavailable",
            Self::NoSession => "no_session",
            Self::SessionNotFound => "session_not_found",
            Self::BotNotReady => "bot_not_ready",
            Self::BotWorking => "bot_working",
            Self::StartFailed => "start_failed",
            Self::ContinueFailed => "continue_failed",
            Self::StartTimeout => "start_timeout",
            Self::RuntimeGone => "runtime_gone",
            Self::RuntimeUnavailable => "runtime_unavailable",
            Self::RuntimeUnknown => "runtime_unknown",
            Self::Unauthenticated => "unauthenticated",
            Self::InvalidClient => "invalid_client",
            Self::SetupNeeded => "setup_needed",
            Self::CsrfFailed => "csrf_failed",
            Self::SetupCodeInvalid => "setup_code_invalid",
            Self::SetupDone => "setup_done",
            Self::OidcFailed => "oidc_failed",
            Self::IdpUnavailable => "idp_unavailable",
            Self::TooManyAttempts => "too_many_attempts",
            Self::HomeNotAllowed => "home_not_allowed",
            Self::ClientExists => "client_exists",
            Self::ClientNotFound => "client_not_found",
            Self::ClientInUse => "client_in_use",
            Self::LogsReset => "logs_reset",
            Self::Internal => "internal",
        }
    }

    /// Whether the same request can be sent again without doing harm (@ref CORE-7).
    pub fn retry_safe(self) -> bool {
        matches!(
            self,
            Self::BotNotFound
                | Self::ProfileNotFound
                | Self::BotNotStarted
                | Self::BotMissing
                | Self::BotNotRunning
                | Self::BotBlocked
                | Self::BotBusy
                | Self::QueueItemGone
                | Self::EngineFailed
                | Self::EngineUnavailable
                | Self::RuntimeUnavailable
                | Self::IdpUnavailable
                | Self::BotNotReady
                | Self::BotWorking
                | Self::TranscriptUnreadable
                | Self::TooManyAttempts
        )
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
#[error("{}: {message}", code.as_str())]
pub struct CoreError {
    pub code: ErrorCode,
    pub message: String,
    /// Longer context, such as the last screen of a failed start.
    pub detail: Option<String>,
    pub retry_safe: bool,
}

impl CoreError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
            retry_safe: code.retry_safe(),
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}
