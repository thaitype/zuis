//! What a bot's terminal says of it. The only place that reads the screen of a
//! pane: what is on it decides whether a message may be typed (@ref PRN-2, @ref PRN-3),
//! so there is one reading, not several.

use std::sync::Arc;

use super::{AgentKind, EngineError, Found, SessionRef, StateHint, TerminalEngine};
use crate::command::{ScreenRequest, ScreenText};
use crate::status::StatusReason;

/// Screen lines a kind that reads the screen is given.
pub(super) const STATUS_LINES: u16 = 100;
/// Screen lines kept with a failed start.
pub(super) const FAILURE_LINES: u16 = 200;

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

/// Ready needs the process, the engine's agent name and an idle hint. A
/// hint alone can stay "idle" after the agent has exited.
pub(super) async fn bot_state(
    engine: &Arc<dyn TerminalEngine>,
    kind: Option<&Arc<dyn AgentKind>>,
    expect_process: &str,
    found: &Found,
) -> StatusReason {
    if !runs(found, expect_process) {
        return StatusReason::NotRunning;
    }
    let Some(kind) = kind else {
        return StatusReason::Unknown;
    };
    if kind.reads_screen() {
        let request = ScreenRequest::text(STATUS_LINES);
        // A screen that cannot be read says nothing about being ready.
        let Ok(screen) = engine.peek(&found.session, &request).await else {
            return StatusReason::Unknown;
        };
        match kind.screen_reason(&screen.text) {
            // The engine saw a question that the screen does not show.
            Some(StatusReason::Unknown) if found.hint == StateHint::Blocked => {
                return StatusReason::Blocked;
            }
            Some(reason) => return reason,
            None => {}
        }
    }
    let expected = kind.engine_agent();
    if expected.is_none() || found.agent.as_deref() != expected {
        return StatusReason::Unknown;
    }
    match found.hint {
        StateHint::Idle => StatusReason::Ready,
        StateHint::Working => StatusReason::Working,
        StateHint::Blocked => StatusReason::Blocked,
        StateHint::Unknown => StatusReason::Unknown,
    }
}
