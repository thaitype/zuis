//! Each screen of the table, and the same words as conversation text. The files
//! in `screens` were taken from Claude Code 2.1.358 and shortened, but for
//! `first-run`, `sign-in`, `sign-in-code` and `signed-out`, which were written
//! by hand after what it shows.

use zuis_claude::ClaudeCode;
use zuis_core::terminal::{AgentKind, Screen, StateHint};
use zuis_core::{Observed, StatusReason, WaitingFor};

fn read(screen: &str) -> Option<Observed> {
    ClaudeCode::new().screen_reason(&Screen::parse(screen))
}

fn draft(screen: &str) -> bool {
    ClaudeCode::new().holds_draft(&Screen::parse(screen))
}

const SUGGESTION: &str = include_str!("screens/suggestion.ansi");
const DRAFT: &str = include_str!("screens/draft.ansi");
const TRUST: &str = include_str!("screens/trust.ansi");

const RULE: &str = "────────────────────────────────────────";

/// A screen with these rows in its input box, and this above it.
fn boxed(above: &str, rows: &str, below: &str) -> String {
    format!("{above}\n{RULE}\n{rows}\n{RULE}\n{below}\n")
}

// @ref CLAUDE-4
#[test]
fn each_screen_says_what_the_bot_waits_for() {
    use WaitingFor::{Draft, Permission, Picker, SignIn, Trust};
    for (screen, expected) in [
        (TRUST, Trust),
        (
            &TRUST.replace("this folder?", "this repository?")[..],
            Trust,
        ),
        (include_str!("screens/first-run.ansi"), SignIn),
        // Either line of the first-run screens is enough.
        ("Let's get started.\n", SignIn),
        (" Choose the text style that looks best\n", SignIn),
        (include_str!("screens/sign-in.ansi"), SignIn),
        (include_str!("screens/sign-in-code.ansi"), SignIn),
        (include_str!("screens/signed-out.ansi"), SignIn),
        (include_str!("screens/permission.ansi"), Permission),
        (include_str!("screens/rewind-list.ansi"), Picker),
        (include_str!("screens/rewind-confirm.ansi"), Picker),
        (DRAFT, Draft),
    ] {
        assert_eq!(read(screen), Some(Observed::waiting(expected)), "{screen}");
    }
}

#[test]
fn a_busy_box_is_working_and_an_empty_one_leaves_the_hint() {
    let working = include_str!("screens/working.ansi");
    assert_eq!(read(working), Some(StatusReason::Working.into()));
    // A line waiting in Claude Code's own queue is no blocker.
    let queued = include_str!("screens/queued.ansi");
    assert_eq!(read(queued), Some(StatusReason::Working.into()));
    assert_eq!(read(SUGGESTION), None);
    assert_eq!(read(&boxed("done", "❯\u{a0}", "  ? for shortcuts")), None);
    // A screen zuis does not know.
    assert_eq!(read("something new\n  press a key\n"), None);
}

#[test]
fn a_screen_is_known_in_a_narrow_pane() {
    let list = "  Rewind\n\n  ↑/↓ to navigate · enter to continue ·\n  esc to cancel\n";
    let confirm = "  Rewind\n\n  Restore to the point before you sent\n  this message:\n\n  \
                   enter to confirm · esc to\n  go back\n";
    for screen in [list, confirm] {
        let picker = Observed::waiting(WaitingFor::Picker);
        assert_eq!(read(screen), Some(picker), "{screen}");
    }
}

#[test]
fn only_dim_text_is_a_suggestion() {
    let typed = |rows: &str| draft(&boxed("", rows, ""));
    assert!(!typed("❯\u{a0}\x1b[2mTry this\x1b[0m"));
    assert!(!typed(
        "❯\u{a0}\x1b[0m\x1b[38;2;168;168;168m\x1b[2mTry\x1b[0m"
    ));
    assert!(typed("❯\u{a0}held"));
    // The 2 of a colour is not the 2 that means dim.
    assert!(typed("❯\u{a0}\x1b[38;2;215;119;87mif\x1b[0m"));
    assert!(typed("❯\u{a0}\x1b[38;5;2mif\x1b[0m"));
    // Nor is a part of a colour that happens to be 2.
    assert!(typed("❯\u{a0}\x1b[38;2;2;2;2mif\x1b[0m"));
    assert!(typed("❯\u{a0}\x1b[2mTry\x1b[22m this"));
    // Shell mode, and a second line under an empty first one.
    assert!(typed("!\u{a0}ls"));
    assert!(typed("❯\u{a0}\n  second line"));
    // A line of the draft that looks like a rule does not end the box.
    assert!(typed(&format!("❯\u{a0}one\n{RULE}\n  two")));
}

// @ref CORE-15
#[test]
fn the_words_of_a_screen_above_the_box_are_conversation() {
    for words in [
        " Trust this folder?\n ❯ No, exit\n enter to confirm · esc to cancel",
        "Let's get started.\nChoose the text style",
        "Select login method:\nPaste code here if prompted",
        "Not logged in · run /login",
        " Do you want to proceed?\n ❯ 1. Yes\n Esc to cancel",
        "  Rewind\n  ↑/↓ to navigate · enter to continue · esc to cancel",
        "Restore to the point before you sent this message:\n enter to confirm · esc to go back",
        "esc to interrupt",
    ] {
        let screen = boxed(words, "❯\u{a0}", "  ? for shortcuts");
        assert_eq!(read(&screen), None, "{words}");
        // The same above a screen that takes the box's place does not name it.
        let card = format!("{words}\n{RULE}\n A menu\n  press a key\n");
        assert_eq!(read(&card), None, "{words}");
    }
}

#[test]
fn the_screen_is_read_when_the_hint_is_idle_or_blocked() {
    let claude = ClaudeCode::new();
    assert!(claude.reads_screen(StateHint::Idle));
    assert!(claude.reads_screen(StateHint::Blocked));
    assert!(!claude.reads_screen(StateHint::Working));
    assert!(!claude.reads_screen(StateHint::Unknown));
}
