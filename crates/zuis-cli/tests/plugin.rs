//! The plugin of zuis (`plugins/zuis`): what its skill names exists, and its hook.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::zuis;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn plugin() -> PathBuf {
    root().join("plugins/zuis")
}

fn skill_files() -> Vec<PathBuf> {
    let skill = plugin().join("skills/zuis");
    let mut files = vec![skill.join("SKILL.md")];
    let mut refs: Vec<_> = std::fs::read_dir(skill.join("references"))
        .expect("references")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    refs.sort();
    files.extend(refs);
    files
}

/// The text between a pair of backticks, and the text of a `$ zuis …` line of a code block.
fn spans(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            if let Some(command) = line.strip_prefix("$ ") {
                // The comment after a `#` is prose.
                out.push(
                    command
                        .split(" #")
                        .next()
                        .unwrap_or(command)
                        .trim()
                        .to_owned(),
                );
            }
            continue;
        }
        for (i, part) in line.split('`').enumerate() {
            if i % 2 == 1 {
                out.push(part.to_owned());
            }
        }
    }
    out
}

/// The command words of a span that starts with `zuis` (up to the first argument), and the flags
/// it names anywhere.
fn command_and_flags(span: &str) -> Option<(Vec<String>, BTreeSet<String>)> {
    let words: Vec<&str> = span.split_whitespace().collect();
    if words.first() != Some(&"zuis") {
        return None;
    }
    let mut command = Vec::new();
    let mut flags = BTreeSet::new();
    let mut in_command = true;
    for word in &words[1..] {
        let clean = word.trim_matches(|c: char| matches!(c, '[' | ']' | '|' | '\\' | ',' | '…'));
        if let Some(flag) = clean.strip_prefix("--") {
            flags.insert(format!("--{}", flag.split('=').next().unwrap_or(flag)));
            in_command = false;
        } else if in_command
            && command.len() < 2
            && !clean.is_empty()
            && clean.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        {
            command.push(clean.to_owned());
        } else {
            in_command = false;
        }
    }
    Some((command, flags))
}

async fn help(args: &[&str]) -> Option<String> {
    let mut all = args.to_vec();
    all.push("--help");
    let ran = zuis("http://127.0.0.1:1", &all, "").await;
    (ran.code == 0).then_some(ran.out)
}

#[tokio::test]
async fn t1_every_command_and_flag_the_skill_names_is_in_help() {
    let mut checked = 0;
    for file in skill_files() {
        let text = std::fs::read_to_string(&file).expect("read");
        for span in spans(&text) {
            let Some((command, flags)) = command_and_flags(&span) else {
                continue;
            };
            if command.is_empty() {
                continue;
            }
            // A word that follows `zuis` in prose ("zuis says", "zuis holds") is no command.
            let words: Vec<&str> = command.iter().map(String::as_str).collect();
            let mut found = None;
            for take in (1..=words.len()).rev() {
                if let Some(text) = help(&words[..take]).await {
                    found = Some((take, text));
                    break;
                }
            }
            let (_, help_text) = found.unwrap_or_else(|| {
                panic!(
                    "{}: `{span}`: `zuis {}` is not a command",
                    file.display(),
                    command[0]
                )
            });
            let global = ["--json", "--url", "--help"];
            for flag in flags {
                assert!(
                    global.contains(&flag.as_str()) || help_text.contains(&flag),
                    "{}: `{span}`: {flag} is not in `zuis {} --help`",
                    file.display(),
                    command.join(" ")
                );
            }
            checked += 1;
        }
    }
    assert!(checked > 40, "only {checked} commands were looked at");
}

#[tokio::test]
async fn t2_every_error_code_the_skill_names_is_one_zuis_can_give() {
    // The codes are the ones of @ref CORE-7, in the code of `zuis-core`.
    let known: BTreeSet<&str> = [
        "bot_not_found",
        "bot_not_started",
        "bot_not_running",
        "bot_missing",
        "bot_ambiguous",
        "bot_blocked",
        "bot_working",
        "bot_busy",
        "bot_not_ready",
        "bot_running",
        "bot_exists",
        "message_too_large",
        "no_session",
        "session_not_found",
        "invalid_request",
        "invalid_key",
        "key_not_allowed",
        "stale_epoch",
        "start_timeout",
        "too_many_attempts",
        "invalid_client",
        "client_not_found",
        "client_exists",
        "client_in_use",
        "home_not_allowed",
        "home_not_empty",
        "profile_unknown",
        "profile_not_for_runtime",
        "runtime_unavailable",
        "runtime_gone",
        "queue_item_gone",
        "engine_failed",
    ]
    .into_iter()
    .collect();
    for file in skill_files() {
        let text = std::fs::read_to_string(&file).expect("read");
        for span in spans(&text) {
            let word = span.trim();
            let looks_like_code = word.contains('_')
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                && !word.starts_with("zuis")
                && (word.starts_with("bot_")
                    || word.starts_with("client_")
                    || word.starts_with("profile_")
                    || word.starts_with("session_")
                    || word.ends_with("_session")
                    || word.starts_with("message_")
                    || word.starts_with("home_")
                    || word.starts_with("runtime_")
                    || word.starts_with("key_")
                    || word.starts_with("stale_")
                    || word.starts_with("too_")
                    || word.starts_with("invalid_"));
            if looks_like_code {
                assert!(
                    known.contains(word),
                    "{}: `{word}` is not an error code",
                    file.display()
                );
            }
        }
    }
}

fn hook(env: &[(&str, &str)]) -> (i32, String) {
    let mut command = Command::new("sh");
    command
        .arg(plugin().join("hooks/session-start.sh"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    for (k, v) in env {
        command.env(k, v);
    }
    let out = command.output().expect("sh");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).expect("utf8"),
    )
}

#[test]
fn t3_the_hook_says_nothing_outside_a_bot() {
    assert_eq!(hook(&[]), (0, String::new()));
    assert_eq!(hook(&[("ZUIS_BOT", "")]), (0, String::new()));
}

#[test]
fn t4_in_a_bot_the_hook_points_to_the_skill_by_its_full_name() {
    let (code, out) = hook(&[("ZUIS_BOT", "helper")]);
    assert_eq!(code, 0);
    assert!(out.contains("zuis:zuis"), "{out}");
    assert!(out.lines().count() <= 2, "one short instruction: {out}");
    // The start text of zuisd is not said again.
    assert!(
        !out.contains("<sender>") && !out.contains("zuis send"),
        "{out}"
    );
}

#[test]
fn t5_the_hook_is_listed_for_the_events_of_a_session() {
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(plugin().join("hooks/hooks.json")).unwrap())
            .unwrap();
    let entry = &json["hooks"]["SessionStart"][0];
    assert_eq!(entry["matcher"], "startup|resume|clear|compact");
    assert!(
        entry["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("hooks/session-start.sh")
    );
}

#[test]
fn t6_the_skill_says_its_version_and_has_the_fields_a_skill_needs() {
    let text = std::fs::read_to_string(plugin().join("skills/zuis/SKILL.md")).unwrap();
    assert!(text.starts_with("---\nname: zuis\ndescription: "));
    assert!(text.contains(&format!(
        "Written for **zuis {}**.",
        env!("CARGO_PKG_VERSION")
    )));
}
