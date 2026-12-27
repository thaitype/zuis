//! Reading a transcript, and taking a window of it.

use zuis_claude::parse_transcript;
use zuis_core::{Transcript, TurnRole, Window};

const RAW: &str = include_str!("fixtures/transcript.jsonl");

fn shape(transcript: &Transcript) -> Vec<(TurnRole, &str)> {
    let turns = transcript.turns.iter();
    turns
        .map(|t| (t.role, t.text.as_deref().unwrap_or("")))
        .collect()
}

#[test]
fn a_transcript_becomes_turns() {
    use TurnRole::{Agent, CompactSummary, Event, Human};
    let read = parse_transcript(RAW);
    assert_eq!(
        read.session_id.as_deref(),
        Some("00000000-0000-4000-8000-000000000001")
    );
    assert_eq!(
        shape(&read),
        [
            (Human, "/clear"),
            (Human, "Read the pasted words please"),
            (Agent, ""),
            (Agent, ""),
            (Human, "while you work"),
            (Event, "Build finished"),
            (Event, "Build finished"),
            (Agent, "Done.\n\nAll of it."),
            (CompactSummary, "The talk so far, shortened."),
            (Human, "/model opus"),
            (Agent, "Set the model"),
        ]
    );
    assert_eq!(read.total, read.turns.len());

    let first = &read.turns[2];
    assert_eq!(first.thinking.as_deref(), Some("I will read it."));
    assert_eq!(first.tools[0].name, "Read");
    assert_eq!(first.tools[0].input["file_path"], "src/a.rs");
    assert_eq!(first.tools[0].result.as_deref(), Some("fn a() {}"));
    assert!(!first.tools[0].is_error);

    let tools = &read.turns[3].tools;
    assert!(tools[0].is_task && tools[0].is_error);
    assert_eq!(tools[0].result.as_deref(), Some("no such agent"));
    // The finished task replaces what the call first answered.
    assert_eq!(tools[1].result.as_deref(), Some("all built"));

    assert!(read.turns[4].mid_work);
    assert_eq!(read.turns[4].origin.as_deref(), Some("human"));
    let event = &read.turns[5];
    assert_eq!(event.kind.as_deref(), Some("task_notification"));
    assert_eq!(event.tool_use_id.as_deref(), Some("t3"));

    let last = &read.turns[7];
    let usage = last.usage.expect("usage");
    assert_eq!(
        (usage.input_tokens, usage.output_tokens),
        (Some(3), Some(5))
    );
    // What Claude Code added by itself is a tool of the turn before it.
    assert_eq!(last.tools[0].name, "Context");
    assert_eq!(last.tools[0].result.as_deref(), Some("A skill body"));
}

#[test]
fn a_window_is_counted_from_the_end_or_starts_at_an_index() {
    let whole = parse_transcript(RAW);
    let texts = |limit, offset, since| {
        let window = Window {
            limit,
            offset,
            since,
        };
        let cut = whole.clone().window(window);
        assert_eq!(cut.total, 11);
        cut.turns
    };
    let all = &whole.turns;
    assert_eq!(texts(None, 0, None), all[..]);
    assert_eq!(texts(Some(3), 0, None), all[8..]);
    assert_eq!(texts(Some(3), 2, None), all[6..9]);
    assert_eq!(texts(Some(50), 9, None), all[..2]);
    assert_eq!(texts(Some(3), 50, None), []);
    assert_eq!(texts(Some(3), 2, Some(9)), all[9..]);
    assert_eq!(texts(None, 0, Some(11)), []);
    // Past the end, as after `/clear`: the window of the other two.
    assert_eq!(texts(Some(2), 0, Some(12)), all[9..]);
}

#[test]
fn the_start_text_a_hook_gives_is_no_turn() {
    // How Claude Code 2.1.358 records what a SessionStart hook added (@ref CLI-4).
    let raw = concat!(
        r#"{"type":"attachment","attachment":{"type":"hook_additional_context","content":["You are the bot a."],"hookName":"SessionStart:startup","hookEvent":"SessionStart"},"timestamp":"2026-01-01T00:00:00.000Z","sessionId":"00000000-0000-4000-8000-000000000001"}"#,
        "\n",
        r#"{"type":"user","message":{"role":"user","content":"hi"},"timestamp":"2026-01-01T00:00:01.000Z","sessionId":"00000000-0000-4000-8000-000000000001"}"#,
        "\n",
    );
    let read = parse_transcript(raw);
    assert_eq!(shape(&read), [(TurnRole::Human, "hi")]);
}
