use std::time::{Duration, Instant};

use zuis_server::auth::limit::*;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn each_failure_doubles_the_wait_up_to_a_minute() {
    let mut a = Attempts::default();
    let mut now = Instant::now();
    let mut waits = Vec::new();
    for _ in 0..9 {
        a.take("c", now).unwrap();
        a.failed("c", true, now);
        let wait = a.take("c", now).unwrap_err();
        waits.push(wait.as_secs());
        now += wait;
    }
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
}

#[test]
fn a_wait_is_per_client_and_a_refused_try_is_not_a_try() {
    let mut a = Attempts::default();
    let now = Instant::now();
    a.take("a", now).unwrap();
    a.failed("a", true, now);
    assert!(a.take("a", now).is_err());
    assert!(a.take("a", now + Duration::from_millis(500)).is_err());
    assert!(a.take("b", now).is_ok(), "another client is not held up");
    // Asking again in the wait does not lengthen it.
    assert!(a.take("a", now + secs(1)).is_ok());
}

#[test]
fn a_success_or_a_long_quiet_starts_again_at_one_second() {
    let mut a = Attempts::default();
    let mut now = Instant::now();
    for _ in 0..4 {
        a.take("c", now).unwrap();
        a.failed("c", true, now);
        now += secs(60);
    }
    a.take("c", now).unwrap();
    a.succeeded("c");
    a.take("c", now).unwrap();
    a.failed("c", true, now);
    assert_eq!(a.take("c", now).unwrap_err(), secs(1));
    let mut a = Attempts::default();
    let t = Instant::now();
    for i in 0..5 {
        a.failed("c", true, t + secs(i));
    }
    a.failed("c", true, t + secs(5000));
    assert_eq!(a.take("c", t + secs(5000)).unwrap_err(), secs(1));
}

#[test]
fn with_a_cap_thirty_tries_a_minute_in_all_whoever_tries() {
    let mut a = Attempts::with_cap(Some(30));
    let now = Instant::now();
    for i in 0..30 {
        a.take(&format!("c{i}"), now).unwrap();
    }
    let wait = a.take("fresh", now).unwrap_err();
    assert!(wait <= secs(60) && wait >= secs(1));
    assert!(a.take("fresh", now + secs(59)).is_err());
    assert!(a.take("fresh", now + secs(60)).is_ok());
}

#[test]
fn without_a_cap_there_is_no_limit_and_nothing_is_kept() {
    let mut a = Attempts::default();
    let now = Instant::now();
    for i in 0..1000 {
        a.take(&format!("c{i}"), now).unwrap();
        assert!(a.take("same", now).is_ok());
    }
}

#[test]
fn without_a_cap_the_wait_after_a_wrong_secret_stays() {
    let mut a = Attempts::default();
    let now = Instant::now();
    a.take("c", now).unwrap();
    a.failed("c", true, now);
    assert_eq!(a.take("c", now).unwrap_err(), secs(1));
}

// @proves api.tries
#[test]
fn names_made_up_do_not_push_out_the_wait_of_the_password_or_of_a_client() {
    for name in [PASSWORD, "local"] {
        let mut a = Attempts::default();
        let now = Instant::now();
        for _ in 0..7 {
            a.failed(name, true, now);
        }
        let wait = a.take(name, now).unwrap_err();
        assert_eq!(wait, secs(60));
        // Thousands of ids a caller made up, in a burst.
        for i in 0..5000 {
            a.failed(
                &format!("made-up-{i}"),
                false,
                now + Duration::from_millis(i),
            );
        }
        assert!(
            a.take(name, now + secs(5)).unwrap_err() >= secs(50),
            "{name}"
        );
    }
}
