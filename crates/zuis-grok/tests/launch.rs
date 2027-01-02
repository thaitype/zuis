//! What a start of Grok is given (@ref GROK-1, @ref CLI-4).

use zuis_core::terminal::{AgentKind, Conversation, LaunchInput};
use zuis_core::{KindName, Profile, ProfileName, ProfileSource, guide};
use zuis_grok::Grok;

fn profile(words: &[&str]) -> Profile {
    Profile {
        name: ProfileName::new("grok").unwrap(),
        kind: KindName("grok".into()),
        command: String::new(),
        env: Vec::new(),
        argv: words.iter().map(|w| (*w).to_owned()).collect(),
        description: None,
        model: None,
        permission_mode: None,
        while_working: Default::default(),
        source: ProfileSource::Config,
    }
}

fn argv(words: &[&str]) -> Vec<String> {
    let profile = profile(words);
    Grok::new()
        .launch(&LaunchInput {
            profile: &profile,
            conversation: Conversation::New("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"),
            hook_log: std::path::Path::new("/logs/zuis-hello-12345678.jsonl"),
            bot: "hello",
        })
        .unwrap()
        .argv
}

/// The values that follow a `--rules`, and how many words are `--rules`.
fn rules(argv: &[String]) -> (Vec<&str>, usize) {
    let values = argv
        .windows(2)
        .filter(|w| w[0] == "--rules")
        .map(|w| w[1].as_str())
        .collect();
    (
        values,
        argv.iter().filter(|w| w.starts_with("--rules")).count(),
    )
}

#[test]
fn t1_without_rules_in_the_profile_only_the_start_line_is_given() {
    let argv = argv(&["grok", "--minimal"]);
    let (values, count) = rules(&argv);
    assert_eq!(count, 1);
    assert_eq!(values, [guide::start_line("hello")]);
}

#[test]
fn t2_the_start_line_is_one_line_with_the_bot_name() {
    let argv = argv(&["grok"]);
    let (values, _) = rules(&argv);
    let line = values[0];
    assert!(line.contains("You are the bot hello,"));
    assert!(!line.chars().any(char::is_control), "no control character");
}

#[test]
fn t3_rules_of_the_profile_come_first_then_ours_in_one_rules() {
    let argv = argv(&["grok", "--rules", "Codeword: APPLE.", "--minimal"]);
    let (values, count) = rules(&argv);
    assert_eq!(count, 1);
    assert_eq!(
        values,
        [format!("Codeword: APPLE. {}", guide::start_line("hello"))]
    );
    assert!(argv.contains(&"--minimal".to_owned()));
}

#[test]
fn t4_the_equals_form_is_read_too() {
    let argv = argv(&["grok", "--rules=Codeword: APPLE."]);
    let (values, count) = rules(&argv);
    assert_eq!(count, 1);
    assert_eq!(
        values,
        [format!("Codeword: APPLE. {}", guide::start_line("hello"))]
    );
}

#[test]
fn t5_of_two_rules_in_the_profile_the_last_counts() {
    let argv = argv(&["grok", "--rules", "ONE", "--rules=TWO"]);
    let (values, count) = rules(&argv);
    assert_eq!(count, 1);
    assert!(values[0].starts_with("TWO "));
    assert!(!values[0].contains("ONE"));
}

#[test]
fn t6_a_quote_in_the_rules_of_the_profile_is_kept() {
    let argv = argv(&["grok", "--rules", "It's the \"code\": $HOME `x`"]);
    let (values, _) = rules(&argv);
    assert!(values[0].starts_with("It's the \"code\": $HOME `x` "));
}

#[test]
fn trust_is_recorded_in_the_config_directory() {
    use std::path::Path;
    for explicit in [false, true] {
        let file = Grok::new()
            .trust_file(Path::new("/dir"), explicit, Path::new("/u"))
            .expect("a file");
        assert_eq!(file.path, Path::new("/dir/trusted_folders.toml"));
        assert_eq!(file.format, zuis_core::TrustFormat::Grok);
    }
}
