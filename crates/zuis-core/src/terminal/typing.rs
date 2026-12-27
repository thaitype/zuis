//! Everything typed into a pane. The only place that submits text to an engine,
//! so that a message is never typed without the checks that come before it, and
//! the only place that writes the sender tag (@ref CORE-4).

use std::sync::Arc;

use super::{EngineError, SessionRef, TerminalEngine};

/// A message for the agent. `text` is cleaned; the tag of the bot it is from is
/// put in front of it here and nowhere else, after the cleaning and not counted
/// in the size.
pub(super) async fn message(
    engine: &Arc<dyn TerminalEngine>,
    session: &SessionRef,
    text: &str,
    from_bot: Option<&str>,
) -> Result<(), EngineError> {
    let typed = crate::sender_text(text, from_bot);
    engine.submit(session, &typed).await
}

/// A command of the kind itself (its way to exit, its question about the
/// conversation), which is not a message and has no tag.
pub(super) async fn command(
    engine: &Arc<dyn TerminalEngine>,
    session: &SessionRef,
    text: &str,
) -> Result<(), EngineError> {
    engine.submit(session, text).await
}
