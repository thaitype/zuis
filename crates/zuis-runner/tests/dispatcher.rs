mod common;

use common::{place, text};
use serde_json::json;
use zuis_core::terminal::EngineError;
use zuis_runner_proto::body::*;
use zuis_runner_proto::calls::*;
use zuis_runner_proto::{Call, Code, ErrorBody, Frame, Kind, WireInput, WireKey, decode_data};

async fn ask<C: Call>(p: &common::Place, request: &C::Request) -> Result<C::Response, ErrorBody> {
    let frame = Frame::request::<C>("bot-a", 5, request);
    let answer = p.dispatcher.handle(&frame).await;
    assert_eq!((answer.id, answer.kind), (Some(5), C::KIND));
    answer.answer::<C>().unwrap()
}

fn at(p: &common::Place) -> WireWhere {
    WireWhere {
        agent: "claude-code".into(),
        home: text(&p.home),
        config_dir: Some(text(&p.config)),
        hook_log: Some(text(&p.hooks.join("bot-a.jsonl"))),
    }
}

#[tokio::test]
async fn every_terminal_call_reaches_the_engine() {
    let p = place();
    let session = "p1".to_string();
    ask::<TermCheck>(&p, &Empty {}).await.unwrap();
    ask::<TermEnsureRunning>(&p, &Empty {}).await.unwrap();
    let found = ask::<TermFind>(&p, &FindReq { label: "l".into() })
        .await
        .unwrap();
    assert_eq!(found.found[0].session, "p1");
    let spec = WireSpec {
        label: "l".into(),
        cwd: "/h".into(),
        env: vec![],
        env_from_file: vec![],
        argv: vec!["claude".into()],
    };
    ask::<TermStartSession>(&p, &StartSessionReq { spec })
        .await
        .unwrap();
    ask::<TermSubmit>(
        &p,
        &SubmitReq {
            session: session.clone(),
            text: "hi".into(),
        },
    )
    .await
    .unwrap();
    ask::<TermSendKeys>(
        &p,
        &SendKeysReq {
            session: session.clone(),
            keys: vec![WireInput::Key(WireKey::Enter)],
        },
    )
    .await
    .unwrap();
    ask::<TermResize>(
        &p,
        &ResizeReq {
            session: session.clone(),
            size: WireSize {
                cols: 100,
                rows: 30,
            },
        },
    )
    .await
    .unwrap();
    let screen = ask::<TermPeek>(
        &p,
        &PeekReq {
            session: session.clone(),
            request: WireScreenRequest {
                lines: 7,
                visible: false,
                ansi: false,
                size: true,
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(screen.text, "screen");
    ask::<TermStopSession>(&p, &SessionReq { session })
        .await
        .unwrap();
    assert_eq!(
        p.engine.calls(),
        [
            "check",
            "ensure_running",
            "find l",
            "start l [\"claude\"]",
            "submit p1 hi",
            "keys p1 [Key(Enter)]",
            "resize p1 100x30",
            "peek p1 7",
            "stop p1",
        ]
    );
}

#[tokio::test]
async fn an_engine_error_crosses_as_the_error_it_is() {
    let p = place();
    *p.engine.fail.lock().unwrap() = Some(EngineError::Timeout);
    let error = ask::<TermSubmit>(
        &p,
        &SubmitReq {
            session: "p1".into(),
            text: "x".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, Code::EngineTimeout);
    *p.engine.fail.lock().unwrap() = Some(EngineError::Rejected {
        code: "no_pane".into(),
        message: "gone".into(),
    });
    let error = ask::<TermPeek>(
        &p,
        &PeekReq {
            session: "p9".into(),
            request: WireScreenRequest {
                lines: 1,
                visible: true,
                ansi: false,
                size: false,
            },
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        error.into_engine_error(),
        EngineError::Rejected {
            code: "no_pane".into(),
            message: "gone".into(),
        }
    );
}

/// A call for another bot is one error, `unknown_bot`, in every group, and
/// nothing is done.
#[tokio::test]
async fn a_call_for_another_bot_is_unknown_bot_in_every_kind() {
    let p = place();
    for kind in Kind::ALL {
        let frame = Frame {
            bot: "bot-b".into(),
            kind: *kind,
            id: Some(1),
            seq: None,
            body: json!({}),
        };
        let answer = p.dispatcher.handle(&frame).await;
        let error = answer.answer::<Hello>().unwrap().unwrap_err();
        assert_eq!(error.code, Code::UnknownBot, "{kind}");
    }
    assert!(p.engine.calls().is_empty());
    assert!(!p.home.exists());
}

/// Any call, to read a body of any shape as an answer.
struct Hello;
impl Call for Hello {
    const KIND: Kind = Kind::BotHello;
    type Request = Empty;
    type Response = serde_json::Value;
}

#[tokio::test]
async fn a_body_that_does_not_fit_is_bad_request_and_the_runner_goes_on() {
    let p = place();
    let frame = Frame {
        bot: "bot-a".into(),
        kind: Kind::TermSubmit,
        id: Some(2),
        seq: None,
        body: json!({"session": 4}),
    };
    let error = p
        .dispatcher
        .handle(&frame)
        .await
        .answer::<TermSubmit>()
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, Code::BadRequest);
    for kind in [Kind::BotHello, Kind::BotSend, Kind::TermChanged] {
        let frame = Frame {
            bot: "bot-a".into(),
            kind,
            id: Some(3),
            seq: None,
            body: json!({}),
        };
        let error = p
            .dispatcher
            .handle(&frame)
            .await
            .answer::<Hello>()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, Code::BadRequest, "{kind}");
    }
    assert!(p.engine.calls().is_empty());
    ask::<TermCheck>(&p, &Empty {}).await.unwrap();
}

/// The node names the home it wants: the one the runner derives, and the runner
/// makes it, as it does when no path is named.
#[tokio::test]
async fn bot_provision_makes_the_derived_home_when_the_node_names_it() {
    let p = place();
    let req = ProvisionReq {
        home: Some(text(&p.home)),
        instruction_file: "CLAUDE.md".into(),
    };
    let made = ask::<BotProvision>(&p, &req).await.unwrap();
    assert_eq!(made.home, text(&p.home));
    assert!(p.home.join(".git").is_dir());
    assert!(p.home.join("CLAUDE.md").is_file());
}

#[tokio::test]
async fn bot_provision_makes_the_home_once_and_refuses_a_home_with_files() {
    let p = place();
    let req = ProvisionReq {
        home: None,
        instruction_file: "CLAUDE.md".into(),
    };
    let made = ask::<BotProvision>(&p, &req).await.unwrap();
    assert_eq!(made.home, text(&p.home));
    assert!(p.home.join(".git").is_dir());
    assert!(p.home.join("CLAUDE.md").is_file());
    assert_eq!(
        std::fs::read_to_string(p.home.join(".gitignore")).unwrap(),
        ".env\n*.log\n"
    );
    // A second time: the home has files now (@ref PRN-10), and they are left alone.
    std::fs::write(p.home.join("work.txt"), "mine").unwrap();
    let error = ask::<BotProvision>(&p, &req).await.unwrap_err();
    assert_eq!(error.code, Code::FilesDenied);
    // Here the advice for a local bot would be wrong: the volume is the bot's own.
    let said = format!(
        "{} exists and is not empty. An earlier first start of this bot may have broken off: \
         remove the bot and create it again.",
        text(&p.home)
    );
    assert_eq!(error.message, said);
    assert_eq!(
        std::fs::read_to_string(p.home.join("work.txt")).unwrap(),
        "mine"
    );
    // The one home is its own: a runner makes no other.
    let other = ProvisionReq {
        home: Some(text(&p.dir.path().join("elsewhere"))),
        ..req
    };
    assert_eq!(
        ask::<BotProvision>(&p, &other).await.unwrap_err().code,
        Code::FilesDenied
    );
    assert!(!p.dir.path().join("elsewhere").exists());
}

#[tokio::test]
async fn files_reach_the_home_and_nothing_outside_it() {
    let p = place();
    ask::<BotProvision>(
        &p,
        &ProvisionReq {
            home: None,
            instruction_file: "CLAUDE.md".into(),
        },
    )
    .await
    .unwrap();
    std::fs::write(p.home.join("a.txt"), "hello world").unwrap();
    let path = |name: &str| PathReq {
        path: text(&p.home.join(name)),
    };
    let stat = ask::<FilesStat>(&p, &path("a.txt")).await.unwrap();
    assert_eq!((stat.size, stat.kind), (11, WireFileType::File));
    let list = ask::<FilesList>(
        &p,
        &PathReq {
            path: text(&p.home),
        },
    )
    .await
    .unwrap();
    assert!(list.entries.iter().any(|e| e.name == "a.txt"));
    let read = ask::<FilesRead>(
        &p,
        &ReadReq {
            path: text(&p.home.join("a.txt")),
            offset: 6,
            max: 100,
        },
    )
    .await
    .unwrap();
    assert_eq!(decode_data(&read.data).unwrap(), b"world");
    let real = ask::<FilesRealpath>(&p, &path("a.txt")).await.unwrap();
    assert_eq!(real.path, text(&p.home.join("a.txt")));
    // Outside: refused, and the same for a link out of the home.
    let secret = p.dir.path().join("secret.txt");
    std::fs::write(&secret, "no").unwrap();
    let outside = PathReq {
        path: text(&secret),
    };
    assert_eq!(
        ask::<FilesRead>(
            &p,
            &ReadReq {
                path: outside.path.clone(),
                offset: 0,
                max: 5
            }
        )
        .await
        .unwrap_err()
        .code,
        Code::FilesDenied
    );
    std::os::unix::fs::symlink(&secret, p.home.join("link")).unwrap();
    assert_eq!(
        ask::<FilesRead>(
            &p,
            &ReadReq {
                path: text(&p.home.join("link")),
                offset: 0,
                max: 5
            }
        )
        .await
        .unwrap_err()
        .code,
        Code::FilesDenied
    );
    assert_eq!(
        ask::<FilesList>(
            &p,
            &PathReq {
                path: "/etc".into()
            }
        )
        .await
        .unwrap_err()
        .code,
        Code::FilesDenied
    );
    let big = ask::<FilesRead>(
        &p,
        &ReadReq {
            path: text(&p.home.join("a.txt")),
            offset: 0,
            max: u64::MAX,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(big.code, Code::FilesTooLarge);
    assert_eq!(
        ask::<FilesStat>(&p, &path("nope")).await.unwrap_err().code,
        Code::FilesNotFound
    );
}

#[tokio::test]
async fn the_hook_log_is_emptied_in_its_folder_only() {
    let p = place();
    let log = p.hooks.join("bot-a.jsonl");
    std::fs::write(&log, "old\n").unwrap();
    ask::<FilesClearHookLog>(&p, &PathReq { path: text(&log) })
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "");
    let elsewhere = p.dir.path().join("x.jsonl");
    std::fs::write(&elsewhere, "keep\n").unwrap();
    assert_eq!(
        ask::<FilesClearHookLog>(
            &p,
            &PathReq {
                path: text(&elsewhere)
            }
        )
        .await
        .unwrap_err()
        .code,
        Code::FilesDenied
    );
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep\n");
}

#[tokio::test]
async fn bot_prepare_seeds_the_onboarding_and_keeps_every_other_key() {
    let p = place();
    std::fs::create_dir_all(&p.config).unwrap();
    let file = p.config.join(".claude.json");
    std::fs::write(
        &file,
        r#"{"theme":"dark","projects":{"/x":{"hasTrustDialogAccepted":false}}}"#,
    )
    .unwrap();
    let req = PrepareReq {
        config_dir: Some(text(&p.config)),
        seed_claude_onboarding: Some(text(&file)),
        trust: None,
    };
    ask::<BotPrepare>(&p, &req).await.unwrap();
    let now: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(now["hasCompletedOnboarding"], true);
    assert_eq!(now["theme"], "dark");
    assert_eq!(now["projects"]["/x"]["hasTrustDialogAccepted"], false);
    // No folder is trusted by it.
    assert!(now["lastOnboardingVersion"].is_string());
    assert_eq!(now.as_object().unwrap().len(), 4);
    // One the agent wrote itself is kept.
    std::fs::write(
        &file,
        r#"{"hasCompletedOnboarding":true,"lastOnboardingVersion":"2.0.0"}"#,
    )
    .unwrap();
    ask::<BotPrepare>(&p, &req).await.unwrap();
    let kept: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(kept["lastOnboardingVersion"], "2.0.0");
    std::fs::write(&file, serde_json::to_string(&now).unwrap()).unwrap();
    // Again: the same.
    ask::<BotPrepare>(&p, &req).await.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&file).unwrap())
            .unwrap(),
        now
    );
    // A file that is not there is made; one that is not an object is left alone.
    let fresh = p.dir.path().join("fresh");
    let req = PrepareReq {
        config_dir: Some(text(&fresh)),
        seed_claude_onboarding: Some(text(&fresh.join(".claude.json"))),
        trust: None,
    };
    ask::<BotPrepare>(&p, &req).await.unwrap();
    assert!(
        std::fs::read_to_string(fresh.join(".claude.json"))
            .unwrap()
            .contains("\"hasCompletedOnboarding\": true")
    );
    let broken = p.dir.path().join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join(".claude.json"), "[1,2]").unwrap();
    let req = PrepareReq {
        config_dir: Some(text(&broken)),
        seed_claude_onboarding: Some(text(&broken.join(".claude.json"))),
        trust: None,
    };
    assert_eq!(
        ask::<BotPrepare>(&p, &req).await.unwrap_err().code,
        Code::FilesIo
    );
    assert_eq!(
        std::fs::read_to_string(broken.join(".claude.json")).unwrap(),
        "[1,2]"
    );
    // Without the flag, nothing is written.
    let quiet = p.dir.path().join("quiet");
    let req = PrepareReq {
        config_dir: Some(text(&quiet)),
        seed_claude_onboarding: None,
        trust: None,
    };
    ask::<BotPrepare>(&p, &req).await.unwrap();
    assert!(!quiet.join(".claude.json").exists());
}

#[tokio::test]
async fn the_seed_goes_to_the_file_it_is_given_and_the_config_folder_stays_a_files_root() {
    // The default layout: the agent's config folder is `.claude`, and its `.claude.json` is
    // beside the folder, not in it.
    let p = place();
    let (folder, beside) = (
        p.dir.path().join(".claude"),
        p.dir.path().join(".claude.json"),
    );
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("note"), "x").unwrap();
    let req = PrepareReq {
        config_dir: Some(text(&folder)),
        seed_claude_onboarding: Some(text(&beside)),
        trust: None,
    };
    ask::<BotPrepare>(&p, &req).await.unwrap();
    assert!(
        std::fs::read_to_string(&beside)
            .unwrap()
            .contains("\"hasCompletedOnboarding\": true")
    );
    assert!(!folder.join(".claude.json").exists(), "not in the folder");
    let read = ReadReq {
        path: text(&folder.join("note")),
        offset: 0,
        max: 5,
    };
    assert_eq!(
        decode_data(&ask::<FilesRead>(&p, &read).await.unwrap().data).unwrap(),
        b"x"
    );
}

#[tokio::test]
async fn prepare_lets_the_files_reach_the_config_directory() {
    let p = place();
    std::fs::create_dir_all(&p.config).unwrap();
    std::fs::write(p.config.join("note"), "x").unwrap();
    let read = ReadReq {
        path: text(&p.config.join("note")),
        offset: 0,
        max: 5,
    };
    assert_eq!(
        ask::<FilesRead>(&p, &read).await.unwrap_err().code,
        Code::FilesDenied
    );
    ask::<BotPrepare>(
        &p,
        &PrepareReq {
            config_dir: Some(text(&p.config)),
            seed_claude_onboarding: None,
            trust: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        decode_data(&ask::<FilesRead>(&p, &read).await.unwrap().data).unwrap(),
        b"x"
    );
}

#[tokio::test]
async fn bot_status_says_the_version_and_whether_the_engine_answers() {
    let p = place();
    let status = ask::<BotStatus>(&p, &Empty {}).await.unwrap();
    assert_eq!(
        (status.runner_version.as_str(), status.engine_answers),
        ("0.0.0-test", true)
    );
    *p.engine.fail.lock().unwrap() = Some(EngineError::NoServer("down".into()));
    assert!(
        !ask::<BotStatus>(&p, &Empty {})
            .await
            .unwrap()
            .engine_answers
    );
}

#[tokio::test]
async fn session_calls_use_the_reader_of_the_agent_and_read_its_own_hook_log() {
    let p = place();
    ask::<BotProvision>(
        &p,
        &ProvisionReq {
            home: None,
            instruction_file: "CLAUDE.md".into(),
        },
    )
    .await
    .unwrap();
    ask::<BotPrepare>(
        &p,
        &PrepareReq {
            config_dir: Some(text(&p.config)),
            seed_claude_onboarding: None,
            trust: None,
        },
    )
    .await
    .unwrap();
    let list = ask::<SessionList>(&p, &SessionAt { at: at(&p) })
        .await
        .unwrap();
    assert!(list.sessions.is_empty());
    let id = SessionId {
        at: at(&p),
        id: "nope".into(),
    };
    assert!(!ask::<SessionExists>(&p, &id).await.unwrap().exists);
    assert_eq!(ask::<SessionStamp>(&p, &id).await.unwrap().stamp, None);
    // The id the agent is in comes from the hook log, which only the runner reads.
    let log = p.hooks.join("bot-a.jsonl");
    std::fs::write(
        &log,
        "{\"session_id\":\"0b1c2d3e-4f50-4162-8374-95a6b7c8d9e0\",\"hook_event_name\":\"SessionStart\"}\n",
    )
    .unwrap();
    let current = ask::<SessionCurrent>(
        &p,
        &CurrentReq {
            at: at(&p),
            stored: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        current.id.as_deref(),
        Some("0b1c2d3e-4f50-4162-8374-95a6b7c8d9e0")
    );
    let mut other = at(&p);
    other.hook_log = Some(text(&p.dir.path().join("x.jsonl")));
    std::fs::write(
        p.dir.path().join("x.jsonl"),
        "{\"session_id\":\"1a1a1a1a-2b2b-4c3c-8d4d-5e5e5e5e5e5e\"}\n",
    )
    .unwrap();
    let current = ask::<SessionCurrent>(
        &p,
        &CurrentReq {
            at: other,
            stored: None,
        },
    )
    .await
    .unwrap();
    assert_ne!(
        current.id.as_deref(),
        Some("1a1a1a1a-2b2b-4c3c-8d4d-5e5e5e5e5e5e")
    );
    let mut unknown = at(&p);
    unknown.agent = "gemini".into();
    assert_eq!(
        ask::<SessionList>(&p, &SessionAt { at: unknown })
            .await
            .unwrap_err()
            .code,
        Code::BadRequest
    );
}

// @ref SERVER-11, Auto trust.
#[tokio::test]
async fn bot_prepare_records_the_trust_of_the_runners_own_home() {
    let p = place();
    std::fs::create_dir_all(&p.config).unwrap();
    std::fs::create_dir_all(&p.home).unwrap();
    let file = p.config.join(".claude.json");
    let req = PrepareReq {
        config_dir: Some(text(&p.config)),
        seed_claude_onboarding: None,
        trust: Some(TrustReq {
            file: text(&file),
            format: TrustFileFormat::Claude,
        }),
    };
    let done = ask::<BotPrepare>(&p, &req).await.unwrap();
    assert_eq!(done.trust_problem, None);
    let now: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let projects = now["projects"].as_object().unwrap();
    assert_eq!(projects.len(), 1, "{now}");
    let (home, entry) = projects.iter().next().unwrap();
    assert_eq!(entry["hasTrustDialogAccepted"], true);
    let own = std::fs::canonicalize(&p.home).unwrap();
    assert_eq!(home.as_str(), own.to_str().unwrap());

    // A file that cannot be read: the start goes on, and the node is told why.
    std::fs::write(&file, "secret").unwrap();
    let done = ask::<BotPrepare>(&p, &req).await.unwrap();
    let why = done.trust_problem.expect("a problem");
    assert!(
        why.contains(".claude.json") && !why.contains("secret"),
        "{why}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "secret");
}
