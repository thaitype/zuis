//! Screens written after what Grok 2.0.25 shows, with made-up content.

use zuis_core::StatusReason::{self, Blocked, Ready, Unknown, Working};
use zuis_core::WaitingFor;
use zuis_core::terminal::{AgentKind, Screen};
use zuis_grok::Grok;

fn reason(screen: &str) -> Option<StatusReason> {
    Grok::new()
        .screen_reason(&Screen::parse(screen))
        .map(|seen| seen.reason)
}

fn answer(screen: &str) -> Option<String> {
    Grok::new().session_query().expect("asks").answer(screen)
}

const READY: &str = include_str!("screens/ready.txt");

#[test]
fn each_screen_has_its_reason() {
    for (screen, expected) in [
        (READY, Ready),
        (include_str!("screens/working.txt"), Working),
        // A message would be added to what is there.
        (include_str!("screens/draft.txt"), Blocked),
        (include_str!("screens/menu.txt"), Unknown),
        (include_str!("screens/trust.txt"), Blocked),
        (include_str!("screens/sign-in.txt"), Blocked),
        (include_str!("screens/permission.txt"), Blocked),
        ("", Unknown),
        ("user@host:/work/demo$ ", Unknown),
    ] {
        assert_eq!(reason(screen), Some(expected), "{screen}");
    }
}

#[test]
fn the_words_of_a_question_in_the_conversation_are_not_a_question() {
    let quoted = format!("Do you trust the contents of this directory?\ny Yes, proceed\n{READY}");
    assert_eq!(reason(&quoted), Some(Ready));
}

#[test]
fn the_session_is_read_from_a_report_at_the_end() {
    let report = include_str!("screens/session-info.txt");
    let id = "22222222-2222-4222-8222-222222222222";
    assert_eq!(answer(report).as_deref(), Some(id));
    assert_eq!(reason(report), Some(Ready));
    let narrow = include_str!("screens/session-info-narrow.txt");
    assert_eq!(answer(narrow).as_deref(), Some(id));
    assert_eq!(answer(READY), None);
    // Something was said since: the report may be of another conversation.
    let old = report.replace("minimal · /help", "❯ hello\nHi.\nminimal · /help");
    assert_eq!(answer(&old), None);
    let switched = report.replace("minimal · /help", "Session x, use /resume\nminimal · /help");
    assert_eq!(answer(&switched), None);
}

#[test]
fn a_new_conversation_is_asked_for_with_new_or_clear() {
    let grok = Grok::new();
    let query = grok.session_query().expect("asks");
    for message in ["/new", "  /new  ", "/clear"] {
        assert!(query.starts_conversation(message), "{message}");
    }
    for message in ["/newer", "what does /new do?", "/resume"] {
        assert!(!query.starts_conversation(message), "{message}");
    }
}

// @ref GROK-3
#[test]
fn each_screen_says_what_the_bot_waits_for() {
    use WaitingFor::{Draft, Permission, Picker, SignIn, Trust};
    let waits = |screen: &str| {
        let seen = Grok::new().screen_reason(&Screen::parse(screen));
        seen.expect("Grok always decides").waiting_for
    };
    for (screen, expected) in [
        (include_str!("screens/trust.txt"), Some(Trust)),
        (include_str!("screens/sign-in.txt"), Some(SignIn)),
        (include_str!("screens/permission.txt"), Some(Permission)),
        (include_str!("screens/rewind-list.txt"), Some(Picker)),
        (include_str!("screens/rewind-confirm.txt"), Some(Picker)),
        (include_str!("screens/draft.txt"), Some(Draft)),
        (include_str!("screens/menu.txt"), Some(WaitingFor::Other)),
        (READY, None),
        (include_str!("screens/working.txt"), None),
    ] {
        assert_eq!(waits(screen), expected, "{screen}");
    }
}

// @ref CORE-15
#[test]
fn the_words_of_a_screen_above_the_composer_are_conversation() {
    for words in [
        "Do you trust the contents of this directory?\ny Yes, proceed",
        "Choose a sign-in method\n▶ Continue signed out Esc",
        "┃  3 (●) Yes, proceed\n┃  4 (○) No, reject",
        "┃  Rewind to which turn?",
        "┃  Rewind conversation to “x”?",
        "Auto-review blocked this action\n Yes, proceed",
    ] {
        assert_eq!(reason(&format!("{words}\n{READY}")), Some(Ready), "{words}");
    }
}

// @ref GROK-3
#[test]
fn only_its_own_option_makes_grok_take_text_while_it_works() {
    let grok = Grok::new();
    assert!(grok.steers("[ui]\nfollow_up_behavior = \"steer\"\n"));
    for other in [
        "",
        "[ui]\n",
        "[ui]\nfollow_up_behavior = \"queue\"\n",
        "follow_up_behavior = \"steer\"\n",
        "[ui\n",
    ] {
        assert!(!grok.steers(other), "{other:?}");
    }
}
