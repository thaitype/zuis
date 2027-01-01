//! What a bot's terminal says of it. The only place that reads the screen of a
//! pane: what is on it decides whether a message may be typed (@ref PRN-2, @ref PRN-3),
//! so there is one reading, not several.

use std::sync::Arc;

use super::{AgentKind, EngineError, Found, Screen, SessionRef, StateHint, TerminalEngine};
use crate::command::{ScreenRequest, ScreenText};
use crate::status::{Observed, StatusReason};

/// Screen lines kept with a failed start.
pub(super) const FAILURE_LINES: u16 = 200;
/// Screen lines searched for the answer to a kind's own question.
pub(super) const ANSWER_LINES: u16 = 100;

/// Whether the process the bot's agent runs as is in the foreground of the pane.
pub(super) fn runs(found: &Found, process: &str) -> bool {
    found.foreground.iter().any(|p| p == process)
}

/// The text on the screen of a pane.
pub(super) async fn screen(
    engine: &Arc<dyn TerminalEngine>,
    session: &SessionRef,
    request: &ScreenRequest,
) -> Result<ScreenText, EngineError> {
    engine.peek(session, request).await
}

/// The visible screen with its styles: the one read of a look.
pub(super) async fn visible(
    engine: &Arc<dyn TerminalEngine>,
    session: &SessionRef,
) -> Result<Screen, EngineError> {
    let request = ScreenRequest {
        lines: 0,
        visible: true,
        ansi: true,
        size: false,
    };
    let read = engine.peek(session, &request).await?;
    Ok(Screen::parse(&read.text))
}

/// One look. Ready needs the process, the engine's agent name and an idle hint:
/// a hint alone can stay "idle" after the agent has exited. A screen the kind
/// knows wins over the hint (@ref CORE-15).
pub(super) async fn bot_state(
    engine: &Arc<dyn TerminalEngine>,
    kind: Option<&Arc<dyn AgentKind>>,
    expect_process: &str,
    found: &Found,
) -> Observed {
    if !runs(found, expect_process) {
        return StatusReason::NotRunning.into();
    }
    let Some(kind) = kind else {
        return StatusReason::Unknown.into();
    };
    if kind.reads_screen(found.hint) {
        // A screen that cannot be read says nothing about being ready.
        let Ok(screen) = visible(engine, &found.session).await else {
            return StatusReason::Unknown.into();
        };
        match kind.screen_reason(&screen) {
            // The engine saw a question that the screen does not show.
            Some(seen)
                if seen.reason == StatusReason::Unknown && found.hint == StateHint::Blocked =>
            {
                return StatusReason::Blocked.into();
            }
            Some(seen) => return seen,
            None => {}
        }
    }
    let expected = kind.engine_agent();
    if expected.is_none() || found.agent.as_deref() != expected {
        return StatusReason::Unknown.into();
    }
    match found.hint {
        StateHint::Idle => StatusReason::Ready,
        StateHint::Working => StatusReason::Working,
        StateHint::Blocked => StatusReason::Blocked,
        StateHint::Unknown => StatusReason::Unknown,
    }
    .into()
}
