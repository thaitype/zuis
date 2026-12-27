//! `zuis guide` (@ref CLI-4): fixed text that needs no zuisd.

mod common;

use common::zuis;
use zuis_core::guide;

/// Where nothing listens: the command must not ask.
const NOWHERE: &str = "http://127.0.0.1:1";

#[tokio::test]
async fn t1_with_no_topic_it_lists_the_topics_and_asks_nobody() {
    let ran = zuis(NOWHERE, &["guide"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.out, guide::index());
    assert_eq!(ran.err, "");
    for (name, ..) in guide::TOPICS {
        assert!(ran.out.contains(name));
    }
}

#[tokio::test]
async fn t2_a_topic_prints_its_text() {
    for (name, _, text) in guide::TOPICS {
        let ran = zuis(NOWHERE, &["guide", name], "").await;
        assert_eq!(ran.code, 0, "{}", ran.err);
        assert_eq!(ran.out, *text);
    }
}

#[tokio::test]
async fn t3_an_unknown_topic_is_exit_2_with_a_hint() {
    let ran = zuis(NOWHERE, &["guide", "nope"], "").await;
    assert_eq!(ran.code, 2);
    assert_eq!(ran.out, "");
    assert!(ran.err.contains("no topic") && ran.err.contains("hint: zuis guide"));
}

#[tokio::test]
async fn t4_every_command_the_texts_name_is_a_command_of_zuis() {
    let help = zuis(NOWHERE, &["--help"], "").await.out;
    let commands: Vec<&str> = help
        .lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert!(commands.contains(&"send") && commands.contains(&"guide"));
    let mut texts = vec![guide::start_text("a")];
    texts.extend(guide::TOPICS.iter().map(|(.., t)| (*t).to_owned()));
    for text in texts {
        let words: Vec<&str> = text.split_whitespace().collect();
        for pair in words.windows(2).filter(|p| p[0] == "zuis") {
            let word = pair[1].trim_matches(|c: char| !c.is_ascii_alphanumeric());
            // "zuis says" is a sentence about the program, not a command.
            assert!(
                commands.contains(&word) || word.is_empty() || word == "says",
                "`zuis {word}` is not a command"
            );
        }
    }
}
