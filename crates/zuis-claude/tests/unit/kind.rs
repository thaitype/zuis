use std::io::Write;
use std::process::{Command, Stdio};

use super::*;

fn run(settings: &str, input: &str) -> String {
    let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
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
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn t1_a_quote_a_backslash_and_a_dollar_in_the_text_arrive_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log it's");
    let text = "It's \"quoted\", a \\ and $HOME and `x`\nsecond line";
    let settings = hook_settings(log.to_str(), text);
    let out = run(&settings, "{}");
    let said: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(said["hookSpecificOutput"]["additionalContext"], text);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "{}\n");
}

#[test]
fn t2_with_no_log_the_hook_still_reads_its_input_and_gives_the_text() {
    let settings = hook_settings(None, "hello");
    let out = run(&settings, "{}");
    let said: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(said["hookSpecificOutput"]["additionalContext"], "hello");
}
