use std::str::FromStr;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::json;
use zuis_core::terminal::{
    BotLabel, EngineError, EngineKind, Found, SessionRef, SessionSpec, StateHint,
};
use zuis_core::{Entry, FileType, FilesError, Input, Key, Stat, Window};
use zuis_runner_proto::body::*;
use zuis_runner_proto::calls::*;
use zuis_runner_proto::{
    Call, Code, ErrorBody, Frame, Kind, MAX_FRAME, MAX_READ, PROTOCOL_VERSION, ProtoError,
    WireInput, WireKey, decode_data, encode_data, paths,
};

fn round<C: Call>(request: &C::Request) -> Frame
where
    C::Request: PartialEq + std::fmt::Debug,
{
    let frame = Frame::request::<C>("bot-a", 7, request);
    let text = frame.to_text();
    let back = Frame::from_text(&text).unwrap();
    assert_eq!(back, frame, "{text}");
    assert_eq!(&back.request_body::<C::Request>().unwrap(), request);
    assert_eq!(back.kind, C::KIND);
    back
}

fn answered<C: Call>(request: &C::Request, response: &C::Response)
where
    C::Response: PartialEq + std::fmt::Debug,
{
    let asked = Frame::request::<C>("bot-a", 9, request);
    assert!(!asked.is_answer());
    let good = asked.ok::<C>(response);
    let back = Frame::from_text(&good.to_text()).unwrap();
    assert!(back.is_answer());
    assert_eq!(back.id, Some(9));
    assert_eq!(&back.answer::<C>().unwrap().unwrap(), response);
    let bad = asked.fail(&ErrorBody::unknown_bot("bot-a"));
    let back = Frame::from_text(&bad.to_text()).unwrap();
    assert!(back.is_answer());
    assert_eq!(
        back.answer::<C>().unwrap().unwrap_err().code,
        Code::UnknownBot
    );
}

fn at() -> WireWhere {
    WireWhere {
        agent: "claude".into(),
        home: "/h".into(),
        config_dir: Some("/c".into()),
        hook_log: Some("/l".into()),
    }
}

fn stat() -> WireStat {
    WireStat {
        size: 5,
        modified: WireTime { secs: 10, nanos: 7 },
        kind: WireFileType::File,
    }
}

fn found() -> WireFound {
    WireFound {
        session: "p1".into(),
        foreground: vec!["claude".into()],
        agent: Some("claude".into()),
        hint: WireHint::Working,
    }
}

#[test]
fn every_kind_has_a_request_and_a_good_answer_that_round_trip() {
    let size = WireSize { cols: 80, rows: 24 };
    round::<TermFind>(&FindReq { label: "l".into() });
    answered::<TermFind>(
        &FindReq { label: "l".into() },
        &FindRes {
            found: vec![found()],
        },
    );
    round::<TermCheck>(&Empty {});
    answered::<TermCheck>(
        &Empty {},
        &CheckRes {
            version: "0.9".into(),
        },
    );
    round::<TermEnsureRunning>(&Empty {});
    answered::<TermEnsureRunning>(&Empty {}, &Empty {});
    let spec = WireSpec {
        label: "l".into(),
        cwd: "/h".into(),
        env: vec![("A".into(), "b".into())],
        env_from_file: vec![("T".into(), "/run/secrets/t".into())],
        argv: vec!["claude".into(), "--x".into()],
    };
    round::<TermStartSession>(&StartSessionReq { spec: spec.clone() });
    answered::<TermStartSession>(&StartSessionReq { spec }, &found());
    let session = SessionReq {
        session: "p1".into(),
    };
    round::<TermStopSession>(&session);
    answered::<TermStopSession>(&session, &Empty {});
    let submit = SubmitReq {
        session: "p1".into(),
        text: "hi\nthere".into(),
    };
    round::<TermSubmit>(&submit);
    answered::<TermSubmit>(&submit, &Empty {});
    let keys = SendKeysReq {
        session: "p1".into(),
        keys: vec![WireInput::Key(WireKey::Enter), WireInput::Text("x".into())],
    };
    round::<TermSendKeys>(&keys);
    answered::<TermSendKeys>(&keys, &Empty {});
    let resize = ResizeReq {
        session: "p1".into(),
        size,
    };
    round::<TermResize>(&resize);
    answered::<TermResize>(&resize, &Empty {});
    let peek = PeekReq {
        session: "p1".into(),
        request: WireScreenRequest {
            lines: 20,
            visible: false,
            ansi: true,
            size: true,
        },
    };
    round::<TermPeek>(&peek);
    answered::<TermPeek>(
        &peek,
        &WireScreen {
            text: "t".into(),
            size: Some(size),
        },
    );
    round::<TermChanged>(&Empty {});

    let id = SessionId {
        at: at(),
        id: "s1".into(),
    };
    round::<SessionExists>(&id);
    answered::<SessionExists>(&id, &ExistsRes { exists: true });
    let list = SessionAt { at: at() };
    round::<SessionList>(&list);
    answered::<SessionList>(
        &list,
        &ListRes {
            sessions: vec![WireSession {
                id: "s1".into(),
                name: "n".into(),
                last_activity: "2026-01-02T03:04:05Z".into(),
                is_active: false,
            }],
        },
    );
    let transcript = TranscriptReq {
        at: at(),
        id: "s1".into(),
        window: WireWindow {
            limit: Some(2),
            offset: 1,
            since: None,
        },
    };
    round::<SessionTranscript>(&transcript);
    answered::<SessionTranscript>(
        &transcript,
        &WireTranscript {
            session_id: Some("s1".into()),
            turns: vec![],
            total: 0,
        },
    );
    round::<SessionStamp>(&id);
    answered::<SessionStamp>(
        &id,
        &StampRes {
            stamp: Some(StampOf {
                size: 3,
                modified: WireTime { secs: 1, nanos: 2 },
            }),
        },
    );
    let current = CurrentReq {
        at: at(),
        stored: Some("s0".into()),
    };
    round::<SessionCurrent>(&current);
    answered::<SessionCurrent>(&current, &IdRes { id: None });
    round::<SessionResumable>(&current);
    answered::<SessionResumable>(
        &current,
        &IdRes {
            id: Some("s1".into()),
        },
    );

    let path = PathReq {
        path: "/h/x".into(),
    };
    round::<FilesRealpath>(&path);
    answered::<FilesRealpath>(
        &path,
        &PathRes {
            path: "/h/y".into(),
        },
    );
    round::<FilesStat>(&path);
    answered::<FilesStat>(&path, &stat());
    round::<FilesList>(&path);
    answered::<FilesList>(
        &path,
        &EntriesRes {
            entries: vec![WireEntry {
                name: "a".into(),
                stat: stat(),
            }],
        },
    );
    let read = ReadReq {
        path: "/h/x".into(),
        offset: 4,
        max: MAX_READ,
    };
    round::<FilesRead>(&read);
    answered::<FilesRead>(
        &read,
        &ReadRes {
            data: encode_data(b"abc"),
        },
    );
    round::<FilesClearHookLog>(&path);
    answered::<FilesClearHookLog>(&path, &Empty {});

    let hello = HelloReq {
        protocol: PROTOCOL_VERSION,
        runner_version: "0.7.0".into(),
        bot: "bot-a".into(),
        uid: 1000,
        resume_from: 1,
    };
    round::<BotHello>(&hello);
    answered::<BotHello>(&hello, &Empty {});
    let provision = ProvisionReq {
        home: None,
        instruction_file: "CLAUDE.md".into(),
    };
    round::<BotProvision>(&provision);
    answered::<BotProvision>(&provision, &ProvisionRes { home: "/h".into() });
    let prepare = PrepareReq {
        config_dir: Some("/c".into()),
        seed_claude_onboarding: Some("/c/.claude.json".into()),
        trust: None,
    };
    round::<BotPrepare>(&prepare);
    answered::<BotPrepare>(&prepare, &PrepareRes::default());
    round::<BotStatus>(&Empty {});
    answered::<BotStatus>(
        &Empty {},
        &StatusRes {
            runner_version: "0.7.0".into(),
            engine_answers: true,
        },
    );
    let send = SendReq {
        to: "bot-b".into(),
        text: "hello".into(),
        mode: None,
    };
    round::<BotSend>(&send);
    answered::<BotSend>(
        &send,
        &SendRes {
            status: 200,
            body: json!({"delivery": "delivered"}),
        },
    );
}

#[test]
fn the_calls_cover_every_kind_exactly_once() {
    // The kinds a call type stands for, listed by hand next to `Kind::ALL`.
    let used = [
        TermFind::KIND,
        TermCheck::KIND,
        TermEnsureRunning::KIND,
        TermStartSession::KIND,
        TermStopSession::KIND,
        TermSubmit::KIND,
        TermSendKeys::KIND,
        TermResize::KIND,
        TermPeek::KIND,
        TermChanged::KIND,
        SessionExists::KIND,
        SessionList::KIND,
        SessionTranscript::KIND,
        SessionStamp::KIND,
        SessionCurrent::KIND,
        SessionResumable::KIND,
        FilesRealpath::KIND,
        FilesStat::KIND,
        FilesList::KIND,
        FilesRead::KIND,
        FilesClearHookLog::KIND,
        BotHello::KIND,
        BotProvision::KIND,
        BotPrepare::KIND,
        BotStatus::KIND,
        BotSend::KIND,
        BotInterrupt::KIND,
    ];
    assert_eq!(used.len(), Kind::ALL.len());
    for kind in Kind::ALL {
        assert_eq!(used.iter().filter(|k| *k == kind).count(), 1, "{kind}");
        let named = serde_json::to_string(kind).unwrap();
        assert_eq!(named, format!("\"{}\"", kind.as_str()));
        assert_eq!(serde_json::from_str::<Kind>(&named).unwrap(), *kind);
        assert!(["term", "session", "files", "bot"].contains(&kind.group()));
    }
}

/// The spike's trap: a stat has a field `kind`, and so has the frame.
#[test]
fn a_body_field_named_kind_survives() {
    let asked = Frame::request::<FilesStat>(
        "bot-a",
        3,
        &PathReq {
            path: "/h/f".into(),
        },
    );
    let answer = asked.ok::<FilesStat>(&stat());
    let text = answer.to_text();
    let back = Frame::from_text(&text).unwrap();
    assert_eq!(back.kind, Kind::FilesStat, "{text}");
    let got = back.answer::<FilesStat>().unwrap().unwrap();
    assert_eq!(got.kind, WireFileType::File, "{text}");
    // On the wire, the file's kind sits in the body and the frame's beside it.
    let raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(raw["kind"], "files.stat");
    assert_eq!(raw["body"]["ok"]["kind"], "file");
    // An event turn has one too.
    let turn = WireTurn {
        role: WireRole::Event,
        timestamp: None,
        text: None,
        thinking: None,
        tools: vec![],
        usage: None,
        mid_work: false,
        origin: None,
        kind: Some("task_done".into()),
        tool_use_id: None,
    };
    let t = WireTranscript {
        session_id: None,
        turns: vec![turn.clone()],
        total: 1,
    };
    let req = TranscriptReq {
        at: at(),
        id: "s".into(),
        window: WireWindow::default(),
    };
    let f = Frame::request::<SessionTranscript>("bot-a", 1, &req).ok::<SessionTranscript>(&t);
    let back = Frame::from_text(&f.to_text()).unwrap();
    assert_eq!(back.kind, Kind::SessionTranscript);
    assert_eq!(
        back.answer::<SessionTranscript>().unwrap().unwrap().turns[0],
        turn
    );
}

#[test]
fn a_frame_has_no_field_beside_the_body() {
    let ok = r#"{"bot":"a","kind":"term.check","id":1,"body":{}}"#;
    assert!(Frame::from_text(ok).is_ok());
    // A flat body: the fields of the call sit beside the frame's.
    let flat = r#"{"bot":"a","kind":"files.stat","id":1,"size":5,"body":{}}"#;
    assert!(Frame::from_text(flat).is_err());
    // No body at all.
    assert!(Frame::from_text(r#"{"bot":"a","kind":"term.check","id":1}"#).is_err());
}

#[test]
fn an_unknown_kind_or_a_bad_frame_is_an_error_and_not_a_panic() {
    for text in [
        r#"{"bot":"a","kind":"term.explode","id":1,"body":{}}"#,
        r#"{"bot":"a","kind":"","body":{}}"#,
        r#"{"bot":"a","kind":7,"body":{}}"#,
        r#"{"kind":"term.check","body":{}}"#,
        r#"[]"#,
        r#"null"#,
        "",
        "{",
        "\u{0}",
    ] {
        assert!(Frame::from_text(text).is_err(), "{text:?}");
    }
    // A body that does not fit its kind is an error when read, not a panic.
    let wrong =
        Frame::from_text(r#"{"bot":"a","kind":"files.read","id":1,"body":{"path":3}}"#).unwrap();
    assert!(wrong.request_body::<ReadReq>().is_err());
    let not_answer = Frame::from_text(
        r#"{"bot":"a","kind":"files.read","id":1,"body":{"path":"p","offset":0,"max":1}}"#,
    )
    .unwrap();
    assert!(!not_answer.is_answer());
    assert!(not_answer.answer::<FilesRead>().is_err());
}

#[test]
fn an_unasked_message_carries_a_seq_and_no_id() {
    let f = Frame::unasked::<TermChanged>("bot-a", 41, &Empty {});
    let back = Frame::from_text(&f.to_text()).unwrap();
    assert_eq!((back.id, back.seq), (None, Some(41)));
    assert!(!back.is_answer());
}

#[test]
fn a_whole_read_fits_in_a_frame_and_a_larger_one_does_not() {
    let data = vec![0xAB_u8; MAX_READ as usize];
    let asked = Frame::request::<FilesRead>(
        "bot-a",
        1,
        &ReadReq {
            path: "/h/f".into(),
            offset: 0,
            max: MAX_READ,
        },
    );
    let text = asked
        .ok::<FilesRead>(&ReadRes {
            data: encode_data(&data),
        })
        .to_text();
    assert!(text.len() <= MAX_FRAME, "{} > {MAX_FRAME}", text.len());
    let back = Frame::from_text(&text).unwrap();
    let res = back.answer::<FilesRead>().unwrap().unwrap();
    assert_eq!(decode_data(&res.data).unwrap(), data);
    assert!(decode_data("not base64!").is_err());
}

/// A valid frame of exactly `len` bytes.
fn frame_of(len: usize) -> String {
    let bare = r#"{"bot":"a","kind":"term.check","id":1,"body":{"pad":""}}"#;
    format!(
        r#"{{"bot":"a","kind":"term.check","id":1,"body":{{"pad":"{}"}}}}"#,
        "x".repeat(len - bare.len())
    )
}

#[test]
fn a_frame_one_byte_over_the_limit_is_refused_and_one_at_the_limit_is_not() {
    let at_limit = frame_of(MAX_FRAME);
    assert_eq!(at_limit.len(), MAX_FRAME);
    assert!(Frame::from_text(&at_limit).is_ok());
    let over = frame_of(MAX_FRAME + 1);
    assert_eq!(over.len(), MAX_FRAME + 1);
    assert_eq!(
        Frame::from_text(&over).unwrap_err(),
        ProtoError::TooLarge(MAX_FRAME + 1)
    );
}

#[test]
fn every_key_has_a_wire_name_that_round_trips_and_agrees_with_from_str() {
    let mut keys = vec![
        Key::Enter,
        Key::Escape,
        Key::Tab,
        Key::BackTab,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Backspace,
        Key::Delete,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Insert,
        Key::AltEnter,
        Key::AltBackspace,
        Key::AltUp,
        Key::AltDown,
        Key::AltLeft,
        Key::AltRight,
        Key::Char('x'),
        Key::Char('é'),
        Key::Char('F'),
        Key::Char('-'),
        Key::Alt('x'),
        Key::Alt('1'),
    ];
    keys.extend((1..=12).map(Key::F));
    keys.extend(('a'..='z').map(Key::Ctrl));
    // Each arm of the enum is here: a new `Key` stops this match compiling.
    for key in &keys {
        match key {
            Key::Enter
            | Key::Escape
            | Key::Tab
            | Key::BackTab
            | Key::Up
            | Key::Down
            | Key::Left
            | Key::Right
            | Key::Backspace
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::Insert
            | Key::F(_)
            | Key::Ctrl(_)
            | Key::Alt(_)
            | Key::AltEnter
            | Key::AltBackspace
            | Key::AltUp
            | Key::AltDown
            | Key::AltLeft
            | Key::AltRight
            | Key::Char(_) => {}
        }
    }
    for key in keys {
        let wire = WireKey::from(key);
        let name = wire.name();
        assert_eq!(zuis_core::Key::from(wire), key, "{name}");
        assert_eq!(WireKey::from_str(&name).unwrap(), wire, "{name}");
        // The name is the one the rest of zuis reads.
        assert_eq!(Key::from_str(&name).unwrap(), key, "{name}");
        let json = serde_json::to_string(&wire).unwrap();
        assert_eq!(json, serde_json::to_string(&name).unwrap());
        assert_eq!(serde_json::from_str::<WireKey>(&json).unwrap(), wire);
    }
    for bad in [
        "", "enter", "F0", "F13", "F05", "C-A", "C-1", "M-", "ab", "\n", "C-", "Ctrl-a",
    ] {
        assert!(WireKey::from_str(bad).is_err(), "{bad:?}");
        assert!(Key::from_str(bad).is_err(), "{bad:?}");
    }
    let input = Input::Text("a b".into());
    assert_eq!(Input::from(WireInput::from(&input)), input);
}

#[test]
fn the_engine_is_named_from_a_closed_list() {
    for name in [EngineKindName::Herdr, EngineKindName::Fake] {
        assert_eq!(EngineKindName::from_core(name.to_core()), Some(name));
        let text = serde_json::to_string(&name).unwrap();
        assert_eq!(serde_json::from_str::<EngineKindName>(&text).unwrap(), name);
    }
    assert_eq!(EngineKindName::from_core(EngineKind("tmux")), None);
    assert!(serde_json::from_str::<EngineKindName>("\"tmux\"").is_err());
}

#[test]
fn engine_and_files_errors_cross_as_they_are() {
    for error in [
        EngineError::Unavailable("u".into()),
        EngineError::NoServer("n".into()),
        EngineError::NotFound,
        EngineError::Rejected {
            code: "bad".into(),
            message: "m".into(),
        },
        EngineError::Timeout,
        EngineError::Lost,
    ] {
        let body = ErrorBody::from(&error);
        let text = serde_json::to_string(&body).unwrap();
        let back: ErrorBody = serde_json::from_str(&text).unwrap();
        let got = back.into_engine_error();
        match (&error, &got) {
            (EngineError::Unavailable(a), EngineError::Unavailable(b)) => assert_eq!(a, b),
            (EngineError::NoServer(a), EngineError::NoServer(b)) => assert_eq!(a, b),
            _ => assert_eq!(got, error),
        }
    }
    // A code that is not an engine's is a runner the node cannot use, not a panic.
    assert!(matches!(
        ErrorBody::unknown_bot("x").into_engine_error(),
        EngineError::Unavailable(_)
    ));
    for error in [
        FilesError::NotFound,
        FilesError::Denied("d".into()),
        FilesError::TooLarge { asked: 20, cap: 16 },
        FilesError::Io("i".into()),
        FilesError::Unavailable("u".into()),
    ] {
        let text = serde_json::to_string(&ErrorBody::from(&error)).unwrap();
        let back: ErrorBody = serde_json::from_str(&text).unwrap();
        assert_eq!(back.into_files_error(), error);
    }
    let wanted = Wanted {
        protocol: 1,
        runner_version: "0.7.0".into(),
    };
    let mut body = ErrorBody::new(Code::UnsupportedVersion, "use 0.7.0");
    body.wanted = Some(wanted.clone());
    let back: ErrorBody = serde_json::from_str(&serde_json::to_string(&body).unwrap()).unwrap();
    assert_eq!(back.wanted, Some(wanted));
    assert_eq!(
        serde_json::to_string(&Code::UnknownBot).unwrap(),
        "\"unknown_bot\""
    );
    assert_eq!(
        serde_json::to_string(&Code::UnsupportedVersion).unwrap(),
        "\"unsupported_version\""
    );
}

use zuis_runner_proto::Wanted;

#[test]
fn the_types_of_core_cross_and_come_back_equal() {
    let found = Found {
        session: SessionRef("p".into()),
        foreground: vec!["bash".into()],
        agent: None,
        hint: StateHint::Blocked,
    };
    assert_eq!(Found::from(WireFound::from(&found)), found);
    let spec = SessionSpec {
        label: BotLabel("l".into()),
        cwd: "/h".into(),
        env: vec![("K".into(), "v".into())],
        env_from_file: vec![("T".into(), "/run/secrets/t".into())],
        argv: vec!["a".into()],
    };
    assert_eq!(SessionSpec::from(WireSpec::from(&spec)), spec);
    let stat = Stat {
        size: 9,
        modified: UNIX_EPOCH + Duration::new(100, 5),
        kind: FileType::Link,
    };
    assert_eq!(Stat::from(WireStat::from(stat)), stat);
    let entry = Entry {
        name: "n".into(),
        stat,
    };
    assert_eq!(Entry::from(WireEntry::from(&entry)), entry);
    let window = Window {
        limit: Some(3),
        offset: 2,
        since: Some(1),
    };
    assert_eq!(Window::from(WireWindow::from(window)), window);
}

#[test]
fn the_paths_and_the_node_url() {
    let state = std::path::Path::new("/n/state");
    assert_eq!(
        paths::node_socket(state),
        std::path::PathBuf::from("/n/state/runner/node.sock")
    );
    assert_eq!(
        paths::node_folder(state),
        std::path::PathBuf::from("/n/state/runner")
    );
    assert_eq!(
        paths::node_url_in_runtime(),
        "unix:/run/zuis/node/node.sock"
    );
    assert_eq!(paths::RUNNER_SOCKET, "/run/zuis/runner.sock");
    assert_eq!(
        paths::NodeUrl::parse("unix:/run/zuis/node/node.sock").unwrap(),
        paths::NodeUrl::Unix("/run/zuis/node/node.sock".into())
    );
    let wss = paths::NodeUrl::parse("wss://node.example").unwrap();
    assert_eq!(
        wss.refuse_unserved().unwrap_err(),
        "unsupported ZUIS_NODE_URL scheme wss: 0.7 serves only unix:<path>"
    );
    for bad in ["", "unix:", "wss://", "http://x", "/run/x.sock"] {
        assert!(paths::NodeUrl::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_protocol_version_is_one() {
    assert_eq!(PROTOCOL_VERSION, 1);
}
