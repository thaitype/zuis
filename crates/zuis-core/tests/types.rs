mod support;

use std::path::Path;
use std::process::Command;

use support::kinds;
use zuis_core::terminal::{builtin_profiles, clean_text, command_line, resolve_profile};
use zuis_core::{
    BotName, BotStatus, ErrorCode, Key, ProfileName, ProfileSpec, SendOutcome, StatusReason,
};

fn spec(kind: &str, command: &str) -> ProfileSpec {
    ProfileSpec {
        kind: kind.into(),
        command: command.into(),
        ..ProfileSpec::default()
    }
}

fn resolve(spec: ProfileSpec) -> Result<zuis_core::Profile, String> {
    let name = ProfileName::new("p").expect("name");
    resolve_profile(&name, spec, &kinds(), Path::new("/srv/user")).map_err(|e| e.to_string())
}

#[test]
fn t6_control_characters_are_removed() {
    let cleaned = clean_text("a\x1b[201~b\x03c\rd\x7fe\u{85}f\r\ng\th ไทย 🙂");
    assert_eq!(cleaned.text, "a[201~bcdef\ng\th ไทย 🙂");
    // ESC, ^C, CR, DEL, U+0085. The CR of CR LF is normalised, not counted.
    assert_eq!(cleaned.removed, 5);
}

#[test]
fn t17_unknown_values_decode_as_unknown() {
    let status: StatusReason = serde_json::from_str("\"sleeping\"").expect("status");
    let outcome: SendOutcome = serde_json::from_str("\"queued\"").expect("outcome");
    assert_eq!(status, StatusReason::Unknown);
    assert_eq!(outcome, SendOutcome::Unknown);
    let wire = serde_json::to_string(&StatusReason::NotRunning).expect("encode");
    assert_eq!(wire, "\"not_running\"");
}

#[test]
fn t27_every_reason_has_its_status() {
    use BotStatus as S;
    use StatusReason as R;
    for (reason, status) in [
        (R::Ready, S::Idle),
        (R::Working, S::Working),
        (R::Blocked, S::Blocked),
        (R::Unknown, S::Unknown),
        (R::Ambiguous, S::Unknown),
        (R::Unavailable, S::Unknown),
        (R::Created, S::Created),
        (R::Stopped, S::Stopped),
        (R::NotRunning, S::Stopped),
        (R::Missing, S::Stopped),
    ] {
        assert_eq!(reason.status(), status, "{reason:?}");
    }
}

#[test]
fn t21_builtins_and_profile_checks() {
    let set = builtin_profiles(&kinds()).expect("builtins");
    let names: Vec<_> = set.list().iter().map(|p| p.name.to_string()).collect();
    assert_eq!(names, ["claude", "other"]);

    let unknown = resolve(spec("mystery", "x")).expect_err("unknown kind");
    assert!(unknown.contains("profile p") && unknown.contains("mystery"));
    assert!(resolve(spec("", "claude")).is_err());
    assert!(resolve(spec("claude-code", "")).is_err());
    assert!(resolve(spec("claude-code", "A=1")).is_err());
    assert!(resolve(spec("claude-code", "claude 'open")).is_err());

    let mut twice = spec("claude-code", "claude --model opus");
    twice.model = Some("sonnet".into());
    assert!(resolve(twice).is_err());
    let mut unsupported = spec("other", "other");
    unsupported.permission_mode = Some("manual".into());
    assert!(resolve(unsupported).is_err());
    let mut model = spec("other", "other");
    model.model = Some("m".into());
    assert!(resolve(model).is_err());

    let split = resolve(spec("claude-code", "A=~/x B='~/y z' claude C=~/kept")).expect("split");
    assert_eq!(
        split.env,
        [
            ("A".to_owned(), "/srv/user/x".to_owned()),
            ("B".to_owned(), "/srv/user/y z".to_owned()),
        ]
    );
    assert_eq!(split.argv, ["claude", "C=~/kept"]);
}

#[test]
fn t22_command_line_survives_a_real_shell() {
    let argv: Vec<String> = [
        "printf",
        r"%s\n",
        "it's",
        "a;b",
        "$(echo no)",
        "two words",
        "`x`",
        "A=1",
        "*",
    ]
    .map(String::from)
    .to_vec();
    let env = [("A".to_owned(), "1 '2".to_owned())];
    let line = command_line(&env, &[], &argv).expect("line");
    assert!(line.starts_with(r"A='1 '\''2' 'printf'"), "{line}");
    let out = Command::new("bash")
        .args(["-c", &line])
        .output()
        .expect("bash");
    let printed = String::from_utf8(out.stdout).expect("utf8");
    assert_eq!(printed.lines().collect::<Vec<_>>(), &argv[2..]);

    for bad in ["a\nb", "a\tb", "a\x1bb"] {
        assert!(command_line(&[], &[], &[bad.to_owned()]).is_err());
        assert!(command_line(&[("A".into(), bad.into())], &[], &argv).is_err());
    }
    assert!(command_line(&[("A;x".into(), "1".into())], &[], &argv).is_err());
    assert!(resolve(spec("claude-code", "claude\nrm")).is_err());
}

#[test]
fn t25_permission_mode_comes_only_from_the_field() {
    for command in [
        "claude --permission-mode auto",
        "claude --permission-mode=auto",
    ] {
        assert!(resolve(spec("claude-code", command)).is_err(), "{command}");
    }
    let default = resolve(spec("claude-code", "claude")).expect("default");
    assert_eq!(default.permission_mode.as_deref(), Some("manual"));
    let mut chosen = spec("claude-code", "claude");
    chosen.permission_mode = Some("plan".into());
    let chosen = resolve(chosen).expect("chosen");
    assert_eq!(chosen.permission_mode.as_deref(), Some("plan"));
}

#[test]
fn t19_key_names() {
    assert_eq!("C-c".parse::<Key>().expect("key"), Key::Ctrl('c'));
    assert_eq!("BackTab".parse::<Key>().expect("key"), Key::BackTab);
    assert_eq!("y".parse::<Key>().expect("key"), Key::Char('y'));
    for bad in ["enter", "C-Z", "", "ab", "\x03", "\n"] {
        let error = bad.parse::<Key>().expect_err("bad key");
        assert_eq!(error.code, ErrorCode::InvalidKey, "{bad:?}");
    }
    assert!(BotName::new("a-1").is_ok());
    for bad in ["", "1a", "A", "a_b", &"a".repeat(33)] {
        assert!(BotName::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn every_wider_key_name_parses() {
    let named = [
        ("Delete", Key::Delete),
        ("Home", Key::Home),
        ("End", Key::End),
        ("PageUp", Key::PageUp),
        ("PageDown", Key::PageDown),
        ("Insert", Key::Insert),
        ("F1", Key::F(1)),
        ("F12", Key::F(12)),
        ("F", Key::Char('F')),
        ("C-a", Key::Ctrl('a')),
        ("C-z", Key::Ctrl('z')),
        ("M-b", Key::Alt('b')),
        ("M-B", Key::Alt('B')),
        ("M-ก", Key::Alt('ก')),
        ("M--", Key::Alt('-')),
        ("M-Enter", Key::AltEnter),
        ("M-Backspace", Key::AltBackspace),
        ("M-Up", Key::AltUp),
        ("M-Down", Key::AltDown),
        ("M-Left", Key::AltLeft),
        ("M-Right", Key::AltRight),
    ];
    for (name, key) in named {
        assert_eq!(name.parse::<Key>().expect(name), key, "{name}");
    }
    for name in [
        "C-", "C-A", "C-1", "C-ab", "C-ก", "M-", "M-ab", "M-\x1b", "M-Tab", "F0", "F13", "F05",
        "F+5", "Del", "home",
    ] {
        assert!(name.parse::<Key>().is_err(), "{name:?}");
    }
}

#[test]
fn a_profile_that_sets_zuis_bot_is_refused_and_one_that_mentions_it_is_not() {
    for command in [
        "ZUIS_BOT=x claude",
        "ZUIS_BOT= claude",
        "A=1 ZUIS_BOT=x claude",
        "env ZUIS_BOT=x claude",
        "claude ZUIS_BOT=x",
    ] {
        let refused = resolve(spec("claude-code", command)).expect_err(command);
        assert!(refused.contains("ZUIS_BOT"), "{command}: {refused}");
    }
    for command in [
        "ZUIS_BOTS=x claude",
        "MY_ZUIS_BOT=x claude",
        "claude --note ZUIS_BOT",
        "claude --name=ZUIS_BOT",
    ] {
        resolve(spec("claude-code", command)).expect(command);
    }
}

#[test]
fn a_variable_read_from_a_file_is_never_in_the_line() {
    let dir = tempfile::tempdir().expect("dir");
    // A name with a quote and a space, and a value with a newline at its end.
    let file = dir.path().join("it's a token");
    std::fs::write(&file, "S3CRET value\n").expect("file");
    let path = file.to_str().expect("path").to_owned();
    let argv = ["sh", "-c", "printf %s \"$T\""].map(String::from).to_vec();
    let line = command_line(&[], &[("T".into(), path)], &argv).expect("line");
    assert!(!line.contains("S3CRET"), "{line}");
    let out = Command::new("bash")
        .args(["-c", &line])
        .output()
        .expect("bash");
    assert_eq!(String::from_utf8(out.stdout).expect("utf8"), "S3CRET value");
    for bad in ["relative/x", "/a\nb", "/a\x1bb", ""] {
        assert!(
            command_line(&[], &[("T".into(), bad.into())], &argv).is_err(),
            "{bad:?}"
        );
    }
    assert!(command_line(&[], &[("T;x".into(), "/f".into())], &argv).is_err());
}
