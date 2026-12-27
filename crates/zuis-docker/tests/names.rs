use zuis_docker::{LABEL_BOT, LABEL_BOX, LABEL_LABEL, LABEL_PREFIX, Names};

#[test]
fn default_and_test_prefix_make_box_names() {
    let n = Names::new(None).unwrap();
    assert!(n.is_box(&n.new_box()));
    assert!(n.new_box().starts_with("zuis-box-"));
    let t = Names::new(Some("zuis-test-")).unwrap();
    let name = t.new_box();
    assert!(name.starts_with("zuis-test-box-"), "{name}");
    assert_eq!(name.len(), "zuis-test-box-".len() + 8);
    assert!(!n.is_box(&name), "a test name is not a real box name");
}

#[test]
fn a_bad_prefix_is_refused() {
    for bad in ["Zuis-", "zuis", "-x-", "a b-", "../-"] {
        assert!(Names::new(Some(bad)).is_err(), "{bad}");
    }
}

#[test]
fn labels_carry_all_four_and_filters_name_the_prefix() {
    let n = Names::new(Some("zuis-test-")).unwrap();
    let l = n.labels("zuis-test-box-aaaaaaaa", "bot-1", "alice");
    for k in [LABEL_BOX, LABEL_BOT, LABEL_LABEL, LABEL_PREFIX] {
        assert!(l.contains_key(k), "{k}");
    }
    assert!(n.filter(None).contains("zuis.prefix=zuis-test-"));
    assert!(n.filter(Some("alice")).contains("zuis.label=alice"));
}

// @proves container-host.labels
#[test]
fn owns_needs_our_prefix_and_labels() {
    let a = Names::new(Some("zuis-test-")).unwrap();
    let b = Names::new(None).unwrap();
    let l = Some(a.labels("zuis-test-box-aaaaaaaa", "b", "alice"));
    assert!(a.owns(&l, Some("alice")));
    assert!(!a.owns(&l, Some("bob")));
    assert!(!b.owns(&l, None), "another prefix is not ours");
    assert!(!a.owns(&None, None));
}
