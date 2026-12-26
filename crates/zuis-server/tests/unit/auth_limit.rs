use super::*;

#[test]
fn names_made_up_by_a_caller_do_not_grow_the_table_without_end() {
    let mut a = Attempts::default();
    let now = Instant::now();
    for i in 0..MAX_KEPT * 2 {
        a.failed(
            &format!("c{i}"),
            false,
            now + Duration::from_millis(i as u64),
        );
    }
    assert!(a.made_up.len() <= MAX_KEPT);
    // Clients that exist are kept apart, and bounded as well.
    for i in 0..MAX_KEPT * 2 {
        a.failed(
            &format!("e{i}"),
            true,
            now + Duration::from_millis(i as u64),
        );
    }
    assert!(a.clients.len() <= MAX_KEPT);
    assert!(a.made_up.len() <= MAX_KEPT);
}

#[test]
fn without_a_cap_the_tries_taken_do_not_grow() {
    let mut a = Attempts::default();
    let now = Instant::now();
    for _ in 0..10_000 {
        a.take("c", now).unwrap();
    }
    assert!(a.taken.is_empty());
}
