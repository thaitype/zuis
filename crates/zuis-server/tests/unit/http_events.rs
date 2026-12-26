use axum::http::header;

use super::*;

fn told(samples: &[Option<u64>]) -> Vec<bool> {
    let mut watched = Watched::default();
    samples.iter().map(|s| watched.changed(*s)).collect()
}

#[test]
fn a_change_is_told_once() {
    assert_eq!(
        told(&[Some(1), Some(1), Some(2), Some(2), Some(1)]),
        [false, false, true, false, true]
    );
}

#[test]
fn a_failed_read_keeps_what_was_seen() {
    assert_eq!(
        told(&[Some(1), None, Some(1), None, Some(2)]),
        [false, false, false, false, true]
    );
}

#[test]
fn the_first_good_look_after_a_failed_start_is_told() {
    assert_eq!(
        told(&[None, None, Some(1), Some(1)]),
        [false, false, true, false]
    );
}

#[test]
fn only_the_servers_own_origin_may_listen() {
    let with = |origin: Option<&str>| {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "127.0.0.1:7420".parse().expect("host"));
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, origin.parse().expect("origin"));
        }
        own_origin(&headers, None, false)
    };
    assert!(with(None));
    assert!(with(Some("http://127.0.0.1:7420")));
    for other in [
        "http://evil.example",
        "http://127.0.0.1:7421",
        "null",
        "127.0.0.1:7420",
    ] {
        assert!(!with(Some(other)), "{other}");
    }
}
