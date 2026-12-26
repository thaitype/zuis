use super::*;

#[test]
fn names_made_up_by_a_caller_do_not_grow_the_table_without_end() {
    let mut a = Attempts::default();
    let now = Instant::now();
    for i in 0..MAX_KEPT * 2 {
        a.failed(&format!("c{i}"), now + Duration::from_millis(i as u64));
    }
    assert!(a.clients.len() <= MAX_KEPT);
}
