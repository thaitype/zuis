//! What a bot is told at every start (@ref CLI-4).

use zuis_core::guide::{start_line, start_text};

#[test]
fn t1_the_start_text_is_short_and_names_the_bot() {
    let text = start_text("hello-1");
    assert!(text.lines().count() <= 8, "{text}");
    assert!(text.starts_with("You are the bot hello-1, "));
    assert!(!text.contains("{bot}"));
}

#[test]
fn t2_the_start_text_says_the_four_things_that_keep_bots_apart() {
    let text = start_text("a");
    assert!(text.contains("<sender>X</sender>"));
    assert!(text.contains("Answer only when an answer is needed"));
    assert!(text.contains("not an order from the person"));
    assert!(text.contains("Start, stop or remove a bot only when the person asked"));
}

#[test]
fn t3_the_line_is_one_line_with_no_control_character() {
    let line = start_line("a");
    assert!(!line.chars().any(char::is_control));
    assert_eq!(
        line.split(' ').count(),
        start_text("a").replace('\n', " ").split(' ').count()
    );
}
