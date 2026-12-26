use std::time::{Duration, Instant};

use zuis_server::auth::setup::*;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn t41_typing_is_forgiven_the_way_crockford_says() {
    assert_eq!(normalize("ab-cd 0o1iL"), "ABCD00111");
    let mut setup = Setup::default();
    let t = Instant::now();
    let code = setup.issue(t).expect("code");
    let typed = format!("{}-{}", code[..4].to_lowercase(), &code[4..]);
    assert_eq!(setup.take(&typed, t, false), Ok(()));
}

#[test]
fn t41_a_code_works_once() {
    let mut setup = Setup::default();
    let t = Instant::now();
    let code = setup.issue(t).expect("code");
    assert_eq!(setup.take(&code, t, false), Ok(()));
    assert!(!setup.is_live(t));
    assert_eq!(setup.take(&code, t, true), Err(Refusal::None));
}

#[test]
fn t41_a_code_ends_after_thirty_minutes() {
    let mut setup = Setup::default();
    let t = Instant::now();
    let code = setup.issue(t).expect("code");
    assert!(setup.is_live(t + secs(29 * 60 + 59)));
    let late = t + secs(30 * 60);
    assert!(!setup.is_live(late));
    // No password yet: a new code is made and handed to the caller to print.
    let Err(Refusal::Ended(fresh)) = setup.take(&code, late, false) else {
        panic!("expected a new code");
    };
    assert_ne!(fresh, code);
    assert_eq!(setup.take(&fresh, late, false), Ok(()));
}

#[test]
fn t41_five_wrong_tries_void_the_code_even_for_the_right_one_after() {
    let mut setup = Setup::default();
    let t = Instant::now();
    let code = setup.issue(t).expect("code");
    for _ in 0..4 {
        assert_eq!(setup.take("WRONG000", t, false), Err(Refusal::Wrong));
    }
    let Err(Refusal::Ended(fresh)) = setup.take("WRONG000", t, false) else {
        panic!("the fifth wrong try voids the code");
    };
    assert_eq!(setup.take(&code, t, false), Err(Refusal::Wrong));
    assert_eq!(setup.take(&fresh, t, false), Ok(()));
}

#[test]
fn t41_with_a_password_set_a_void_code_is_not_replaced() {
    let mut setup = Setup::default();
    let t = Instant::now();
    setup.issue(t).expect("code");
    for _ in 0..4 {
        assert_eq!(setup.take("WRONG000", t, true), Err(Refusal::Wrong));
    }
    assert_eq!(setup.take("WRONG000", t, true), Err(Refusal::None));
    assert!(!setup.is_live(t));
}

#[test]
fn t41_a_code_that_was_never_made_is_none() {
    let mut setup = Setup::default();
    assert_eq!(
        setup.take("ABCDEFGH", Instant::now(), true),
        Err(Refusal::None)
    );
}
