//! What a start of Claude Code is given (@ref CLAUDE-1, @ref CLI-4).

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::Value;
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{AgentKind, Conversation, LaunchInput};
use zuis_core::{KindName, Profile, ProfileName, ProfileSource, guide};

fn settings(logs: &std::path::Path) -> Value {
    let profile = Profile {
        name: ProfileName::new("claude").unwrap(),
        kind: KindName("claude-code".into()),
        command: String::new(),
        env: Vec::new(),
        argv: vec!["claude".to_owned()],
        description: None,
        model: None,
        permission_mode: None,
        while_working: Default::default(),
        source: ProfileSource::Config,
    };
    let argv = ClaudeCode::new()
        .launch(&LaunchInput {
            profile: &profile,
            conversation: Conversation::New("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"),
            hook_log: &logs.join("zuis-hello-12345678.jsonl"),
            bot: "hello",
        })
        .unwrap()
        .argv;
    let at = argv.iter().position(|w| w == "--settings").unwrap();
    serde_json::from_str(&argv[at + 1]).unwrap()
}

/// Runs the hook as Claude Code does: a shell, with the input on stdin.
fn run_hook(settings: &Value, input: &str) -> String {
    let command = settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn t1_the_hook_logs_its_input_and_gives_the_start_text_as_context() {
    let dir = tempfile::tempdir().unwrap();
    let settings = settings(dir.path());
    let input = r#"{"session_id":"11111111-2222-4333-8444-555555555555","source":"clear"}"#;
    let out = run_hook(&settings, input);
    let said: Value = serde_json::from_str(&out).expect("stdout is one JSON value");
    assert_eq!(said["hookSpecificOutput"]["hookEventName"], "SessionStart");
    assert_eq!(
        said["hookSpecificOutput"]["additionalContext"],
        guide::start_text("hello")
    );
    // The log holds the input and nothing of the text.
    let logs: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(logs.len(), 1);
    let log = std::fs::read_to_string(logs[0].as_ref().unwrap().path()).unwrap();
    assert_eq!(log, format!("{input}\n"));
}

#[test]
fn t2_the_start_text_has_the_bot_name_and_several_lines() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_hook(&settings(dir.path()), "{}");
    let said: Value = serde_json::from_str(&out).unwrap();
    let text = said["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.starts_with("You are the bot hello, "));
    assert!(text.lines().count() > 3 && text.lines().count() <= 8);
}

// @ref CLAUDE-3: unset, the settings file is beside `~/.claude`, not in it.
#[test]
fn trust_is_recorded_in_the_settings_file_the_start_uses() {
    use std::path::Path;
    for (explicit, path) in [(false, "/u/.claude.json"), (true, "/dir/.claude.json")] {
        let file = ClaudeCode::new()
            .trust_file(Path::new("/dir"), explicit, Path::new("/u"))
            .expect("a file");
        assert_eq!(file.path, Path::new(path));
        assert_eq!(file.format, zuis_core::TrustFormat::Claude);
    }
}
