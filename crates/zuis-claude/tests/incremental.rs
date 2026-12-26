//! A transcript and a hook log that grow are read in parts, and the bytes that
//! were read are not read again (large-files rules 1, 4, 7), and a file that
//! changes under the reader is never mistaken for the old one.

mod common;

use common::*;
use zuis_claude::parse_transcript;
use zuis_core::Window;

const FIXTURE: &str = include_str!("fixtures/transcript.jsonl");

/// What every window of `raw` must be, from a whole parse.
fn expected(raw: &str, window: Window) -> (usize, Vec<String>) {
    let whole = parse_transcript(raw).window(window);
    (
        whole.total,
        whole.turns.iter().map(|t| format!("{t:?}")).collect(),
    )
}

fn windows(total: usize) -> Vec<Window> {
    let mut all = vec![Window::default()];
    for limit in 0..=total + 1 {
        for offset in 0..=total + 1 {
            all.push(Window {
                limit: Some(limit),
                offset,
                since: None,
            });
        }
    }
    for since in 0..=total + 2 {
        all.push(Window {
            limit: None,
            offset: 0,
            since: Some(since),
        });
        all.push(Window {
            limit: Some(2),
            offset: 1,
            since: Some(since),
        });
    }
    all
}

#[tokio::test]
async fn every_window_is_what_a_whole_parse_gives() {
    // The fixture has notifications, events, a compaction and tool results; the
    // second one adds a notification for a call that is not in the file, one for
    // a call made before the window, and a context record after a turn the
    // window leaves out.
    let orphan = r#"{"type":"user","message":{"content":"<task-notification><tool-use-id>nope</tool-use-id><status>completed</status><summary>S</summary><result>R</result></task-notification>"}}"#;
    let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"T1","name":"Task","input":{}}]}}"#;
    let late = r#"{"type":"user","message":{"content":"<task-notification><tool-use-id>T1</tool-use-id><status>completed</status><summary>Done</summary><result>OK</result></task-notification>"}}"#;
    let meta = r#"{"type":"user","isMeta":true,"message":{"content":"reminder"}}"#;
    let said = |t: &str| format!(r#"{{"type":"user","message":{{"content":"{t}"}}}}"#);
    let tail = [
        said("one"),
        call.to_owned(),
        said("two"),
        orphan.to_owned(),
        said("three"),
        late.to_owned(),
        meta.to_owned(),
        said("four"),
        meta.to_owned(),
    ]
    .join("\n");
    for raw in [
        FIXTURE.to_owned(),
        format!("{tail}\n"),
        format!("{FIXTURE}\n{tail}\n"),
    ] {
        let t = Transcripts::new();
        t.write(&raw);
        let total = parse_transcript(&raw).total;
        for window in windows(total) {
            let got = t.read(window).await.expect("read");
            let got = (
                got.total,
                got.turns.iter().map(|t| format!("{t:?}")).collect(),
            );
            assert_eq!(got, expected(&raw, window), "{window:?}");
        }
    }
}

#[tokio::test]
async fn a_second_request_reads_nothing_and_a_longer_file_reads_only_what_is_new() {
    let t = Transcripts::new();
    let mut raw = String::new();
    for n in 0..3000 {
        raw.push_str(&user(&format!("turn {n} {}", "x".repeat(40))));
    }
    t.write(&raw);
    let newest = Window {
        limit: Some(3),
        offset: 0,
        since: None,
    };
    let first = t.read(newest).await.expect("read");
    assert_eq!((first.total, first.turns.len()), (3000, 3));
    assert!(
        t.counts().bytes >= raw.len() as u64,
        "the first pass reads the file once"
    );
    assert!(t.counts().largest <= CHUNK, "{}", t.counts().largest);

    t.reset();
    let again = t.read(newest).await.expect("read");
    assert_eq!(again.total, 3000);
    assert_eq!(t.counts().reads, 0, "an unchanged file is not read again");

    // Nothing to see since the end.
    let since = Window {
        limit: None,
        offset: 0,
        since: Some(3000),
    };
    assert!(t.read(since).await.expect("read").turns.is_empty());
    assert_eq!(t.counts().reads, 0);

    let more = user("a new turn");
    t.append(&more);
    t.reset();
    let grown = t.read(newest).await.expect("read");
    assert_eq!(grown.total, 3001);
    assert_eq!(grown.turns[2].text.as_deref(), Some("a new turn"));
    let read = t.counts().bytes;
    // The new bytes, the 64 that tell it is the same file, and the three turns
    // of the window: not the 3000 before them.
    assert!(
        read < (more.len() + 64 + 3 * 80) as u64 + 200,
        "read {read} bytes of {}",
        raw.len()
    );
}

#[tokio::test]
async fn a_file_over_the_cap_is_read_in_chunks_and_its_newest_turns_are_right() {
    let t = Transcripts::new();
    // Over 16 MiB: the most one read of a file may ask.
    let line = user(&"y".repeat(8000));
    let lines = 17 * 1024 * 1024 / line.len() + 1;
    let mut raw = String::with_capacity(lines * line.len() + 100);
    for _ in 0..lines {
        raw.push_str(&line);
    }
    raw.push_str(&user("the last words"));
    t.write(&raw);
    assert!(raw.len() > 16 * 1024 * 1024);
    let newest = Window {
        limit: Some(2),
        offset: 0,
        since: None,
    };
    let read = t.read(newest).await.expect("read");
    assert_eq!(read.total, lines + 1);
    assert_eq!(read.turns[1].text.as_deref(), Some("the last words"));
    assert!(t.counts().largest <= CHUNK);
    t.reset();
    t.read(newest).await.expect("read");
    assert_eq!(t.counts().reads, 0);
}

#[tokio::test]
async fn a_record_cut_in_the_middle_of_a_line_or_a_character_appears_once_it_is_whole() {
    let t = Transcripts::new();
    let whole = user("before");
    let record = r#"{"type":"user","message":{"content":"caf"#;
    // 'é' is 0xC3 0xA9: the writer has written the first byte only.
    let mut bytes = whole.clone().into_bytes();
    bytes.extend_from_slice(record.as_bytes());
    bytes.push(0xC3);
    t.write_bytes(&bytes);
    let read = t.read(Window::default()).await.expect("read");
    assert_eq!(read.total, 1, "a half-written record is not a turn yet");

    t.append_bytes(&[0xA9]);
    assert_eq!(t.read(Window::default()).await.expect("read").total, 1);

    t.append_bytes(b"\"}}\n");
    let read = t.read(Window::default()).await.expect("read");
    assert_eq!(read.total, 2);
    assert_eq!(read.turns[1].text.as_deref(), Some("café"));
}

#[tokio::test]
async fn a_character_across_the_end_of_a_chunk_is_not_cut() {
    let t = Transcripts::new();
    let prefix = r#"{"type":"user","message":{"content":""#;
    // The two bytes of 'é' start at the last byte of the first chunk.
    let filler = "x".repeat(CHUNK - 1 - prefix.len());
    let raw = format!("{prefix}{filler}é and the rest\"}}}}\n");
    assert_eq!(raw.as_bytes()[CHUNK - 1], 0xC3);
    t.write(&raw);
    let read = t.read(Window::default()).await.expect("read");
    let text = read.turns[0].text.as_deref().expect("text");
    assert!(
        text.ends_with("é and the rest"),
        "{}",
        &text[text.len() - 20..]
    );
    assert!(!text.contains('\u{FFFD}'));
}

#[tokio::test]
async fn a_file_that_grows_while_it_is_read_loses_and_doubles_nothing() {
    let t = Transcripts::new();
    let mut raw = String::new();
    for n in 0..50 {
        raw.push_str(&user(&format!("turn {n}")));
    }
    t.write(&raw);
    // The writer adds three turns and half of a fourth after the size was read.
    let late = format!("{}{}{}", user("late 1"), user("late 2"), user("late 3"));
    let half = user("late 4");
    let half = &half[..half.len() / 2];
    t.grow_on_next_read(format!("{late}{half}").into_bytes());
    let first = t.read(Window::default()).await.expect("read");
    assert_eq!(first.total, 50, "only what the size said was read");

    let second = t.read(Window::default()).await.expect("read");
    assert_eq!(
        second.total, 53,
        "the three whole records are there, the half is not"
    );
    let rest = &user("late 4")[half.len()..];
    t.append(rest);
    let third = t.read(Window::default()).await.expect("read");
    let texts: Vec<_> = third.turns.iter().filter_map(|t| t.text.clone()).collect();
    assert_eq!(third.total, 54);
    assert_eq!(texts.iter().filter(|t| t.starts_with("late")).count(), 4);
    assert_eq!(texts.last().map(String::as_str), Some("late 4"));
}

#[tokio::test]
async fn a_file_replaced_between_two_reads_is_read_again_from_the_start() {
    let t = Transcripts::new();
    let mut old = String::new();
    for n in 0..40 {
        old.push_str(&user(&format!("old {n}")));
    }
    t.write(&old);
    assert_eq!(t.read(Window::default()).await.expect("read").total, 40);

    // Larger. The last three records of the old one are one longer record here,
    // so that the old end falls inside it: a reader that trusted its offset
    // would go on from the middle of a record and count what follows.
    let mut start = old.len();
    for _ in 0..3 {
        start = old[..start - 1].rfind('\n').map_or(0, |at| at + 1);
    }
    let mut larger = old[..start].to_owned();
    let filler = "b".repeat(old.len() - start + 100);
    larger.push_str(&user(&format!("changed ending {filler}")));
    for n in 0..30 {
        larger.push_str(&user(&format!("new {n}")));
    }
    t.replace(&larger);
    let read = t.read(Window::default()).await.expect("read");
    assert_eq!(read.total, parse_transcript(&larger).total);
    assert_eq!(read.total, 37 + 1 + 30);
    assert!(read.turns.iter().any(|t| {
        t.text
            .as_deref()
            .is_some_and(|t| t.starts_with("changed ending"))
    }));

    // Smaller than what was read.
    let smaller = user("only this");
    t.replace(&smaller);
    let read = t.read(Window::default()).await.expect("read");
    assert_eq!(read.total, 1);
    assert_eq!(read.turns[0].text.as_deref(), Some("only this"));
}

#[tokio::test]
async fn a_record_over_the_limit_is_left_out_and_the_rest_is_read() {
    let t = Transcripts::new();
    let mut raw = user("one");
    // One record of 17 MiB, in chunks of a megabyte.
    raw.push_str(&user(&"z".repeat(17 * 1024 * 1024)));
    raw.push_str(&user("three"));
    t.write(&raw);
    let read = t.read(Window::default()).await.expect("read");
    let texts: Vec<_> = read
        .turns
        .iter()
        .filter_map(|t| t.text.as_deref())
        .collect();
    assert_eq!(texts, ["one", "three"]);
    assert!(t.counts().largest <= CHUNK);
}

#[tokio::test]
async fn the_hook_log_is_read_by_what_was_added() {
    let t = Transcripts::new();
    let record = |n: usize| format!("{{\"session_id\":\"00000000-0000-4000-8000-{n:012}\"}}\n");
    t.clear_log().await;
    t.log_append(&record(1));
    let text = t.hook_text().await.expect("log");
    assert_eq!(text, record(1));

    t.reset();
    assert_eq!(t.hook_text().await.expect("log"), record(1));
    assert_eq!(
        t.counts().log_reads,
        0,
        "an unchanged log is not read again"
    );

    // A log of some length first, so that reading it whole is more than the
    // bytes that were added.
    let mut all = record(1);
    for n in 2..60 {
        t.log_append(&record(n));
        all.push_str(&record(n));
    }
    assert_eq!(t.hook_text().await.expect("log"), all);
    t.log_append(&record(60));
    all.push_str(&record(60));
    t.reset();
    assert_eq!(t.hook_text().await.expect("log"), all);
    let read = t.counts().log_bytes;
    assert!(read <= (record(60).len() + 64) as u64, "{read}");

    // A record the hook has not finished writing is there, as it was.
    t.log_append("{\"session_id\":\"00000000-0000-4000-8000-0000000000");
    assert!(t.hook_text().await.expect("log").ends_with("-0000000000"));
    t.log_append("03\"}\n");
    let text = t.hook_text().await.expect("log");
    assert!(text.ends_with(&record(3)), "{text}");

    // A start empties it.
    t.clear_log().await;
    assert_eq!(t.hook_text().await.expect("log"), "");
    t.log_append(&record(4));
    assert_eq!(t.hook_text().await.expect("log"), record(4));
}

#[tokio::test]
async fn a_hook_log_over_64_kib_gives_its_newest_lines_from_the_start_of_a_line() {
    let t = Transcripts::new();
    t.clear_log().await;
    let line = format!("{{\"session_id\":\"{}\"}}\n", "a".repeat(100));
    let lines = 2000;
    t.log_append(&line.repeat(lines));
    let text = t.hook_text().await.expect("log");
    assert!(
        text.len() <= 64 * 1024 && text.len() > 60 * 1024,
        "{}",
        text.len()
    );
    assert!(text.starts_with('{') && text.ends_with('\n'));
    assert_eq!(text.len() % line.len(), 0);
    assert!(t.counts().log_bytes <= 64 * 1024);
    t.log_append(&line.repeat(1000));
    let again = t.hook_text().await.expect("log");
    assert_eq!(again.len() % line.len(), 0);
    assert!(again.len() <= 64 * 1024);
}

#[tokio::test]
async fn a_hook_log_that_is_replaced_by_another_is_read_from_the_start() {
    let t = Transcripts::new();
    t.clear_log().await;
    t.log_append("{\"session_id\":\"old\"}\n{\"session_id\":\"older\"}\n");
    t.hook_text().await.expect("log");
    t.replace_log("{\"session_id\":\"new\"}\n{\"session_id\":\"newer\"}\n");
    assert_eq!(
        t.hook_text().await.expect("log"),
        "{\"session_id\":\"new\"}\n{\"session_id\":\"newer\"}\n"
    );
}

#[tokio::test]
async fn a_transcript_the_files_do_not_reach_is_unreadable_and_not_an_empty_one() {
    use zuis_botfiles::DiskFiles;
    use zuis_claude::ClaudeCode;
    use zuis_core::ErrorCode;
    use zuis_core::terminal::{AgentKind, Where};
    let t = Transcripts::new();
    t.write(&user("hello"));
    assert_eq!(t.read(Window::default()).await.expect("read").total, 1);
    // Files that reach the home only: the config directory is out of reach.
    let narrow = DiskFiles::new([t.home().to_owned()], t.dir().join("logs"));
    let at = Where {
        config_dir: Some(t.config()),
        home: t.home(),
        files: &narrow,
    };
    let kind = ClaudeCode::new(t.dir().join("logs"));
    let refused = kind
        .sessions()
        .expect("sessions")
        .transcript(at, common::ID, Window::default())
        .await
        .expect_err("outside");
    assert_eq!(refused.code, ErrorCode::TranscriptUnreadable);
}
