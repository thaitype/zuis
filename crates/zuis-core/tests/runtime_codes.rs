//! The codes and the reason that a runtime adds (@ref CORE-6, @ref CORE-11): `runtime_gone`,
//! `runtime_unavailable`, `runtime_unknown`, and the reason `gone`.

use zuis_core::{Availability, BotStatus, ErrorCode, StatusReason};

#[test]
fn the_codes_have_their_words_and_retry_flags() {
    assert_eq!(ErrorCode::RuntimeGone.as_str(), "runtime_gone");
    assert_eq!(
        ErrorCode::RuntimeUnavailable.as_str(),
        "runtime_unavailable"
    );
    assert_eq!(ErrorCode::RuntimeUnknown.as_str(), "runtime_unknown");
    assert!(ErrorCode::RuntimeUnavailable.retry_safe());
    assert!(!ErrorCode::RuntimeGone.retry_safe());
    assert!(!ErrorCode::RuntimeUnknown.retry_safe());
}

#[test]
fn gone_is_a_stopped_bot() {
    assert_eq!(StatusReason::Gone.status(), BotStatus::Stopped);
    assert_eq!(StatusReason::Gone.as_str(), "gone");
}

#[test]
fn availability_says_why_not() {
    assert_eq!(
        Availability::Unavailable("x".into()),
        Availability::Unavailable("x".into())
    );
    assert_ne!(
        Availability::Available,
        Availability::Unavailable(String::new())
    );
}
