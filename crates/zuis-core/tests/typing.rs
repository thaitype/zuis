//! Where text is typed into a pane and where a screen is read (@ref CORE-4, @ref PRN-2):
//! one place for each, found by looking at the source.

use std::fs;
use std::path::{Path, PathBuf};

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// The names of the files of `src` whose code (comments left out) has `needle`.
fn files_with(needle: &str) -> Vec<String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    sources(&src, &mut all);
    let mut named: Vec<_> = all
        .iter()
        .filter(|path| {
            let text = fs::read_to_string(path).expect("source");
            text.lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .any(|l| l.contains(needle))
        })
        .map(|p| {
            p.strip_prefix(&src)
                .expect("under src")
                .display()
                .to_string()
        })
        .collect();
    named.sort();
    named
}

#[test]
fn text_is_submitted_to_an_engine_in_typing_and_nowhere_else() {
    assert_eq!(files_with(".submit("), ["terminal/typing.rs"]);
}

#[test]
fn a_screen_is_read_in_state_and_nowhere_else() {
    assert_eq!(files_with("engine.peek("), ["terminal/state.rs"]);
}

// @proves bot-bot.tag-only-from-bot
#[test]
fn the_sender_tag_is_written_in_typing_and_nowhere_else() {
    // Its definition is in `sendlog`.
    let callers: Vec<_> = files_with("sender_text(")
        .into_iter()
        .filter(|f| f != "sendlog.rs")
        .collect();
    assert_eq!(callers, ["terminal/typing.rs"]);
    let typing =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/terminal/typing.rs"))
            .expect("typing");
    // Of the two ways to type, the message is the one that tags.
    let (message, command) = typing
        .split_once("pub(super) async fn command")
        .expect("both");
    assert!(message.contains("sender_text("));
    assert!(!command.contains("sender_text("));
}

/// Every way a message gets to an agent is `deliver`, which is where the
/// message is recorded and the bot's time is touched.
#[test]
fn every_message_to_an_agent_goes_through_deliver() {
    let core = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core.rs"))
        .expect("core");
    let calls = |needle: &str| core.matches(needle).count();
    assert_eq!(
        calls(".send(binding, text, from_bot)"),
        1,
        "one place hands text to a provider"
    );
    let deliver = core.find("async fn deliver(").expect("deliver");
    let at = core.find(".send(binding, text, from_bot)").expect("send");
    let end = core[deliver..].find("\n    }\n").expect("end") + deliver;
    assert!(deliver < at && at < end, "and it is inside deliver");
    // The providers' send is called by nothing else in the core, and the typing
    // under it only by the two ways of a queue: `queued.rs`.
    assert_eq!(
        files_with(".send(")
            .iter()
            .filter(|f| f.as_str() != "core.rs")
            .count(),
        0
    );
    assert_eq!(files_with(".type_in("), ["core/queued.rs", "provider.rs"]);
    assert!(calls("self.deliver(") >= 2, "the callers of deliver");
}
