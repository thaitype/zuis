use zuis_server::auth::clients::*;

#[test]
fn names_follow_the_pattern() {
    let long = format!("a{}", "b".repeat(31));
    for good in ["a", "local", "ci-2", "a-", long.as_str()] {
        assert!(valid_name(good), "{good}");
    }
    let too_long = format!("a{}", "b".repeat(32));
    for bad in [
        "",
        "A",
        "1a",
        "-a",
        "a b",
        "a_b",
        "a.b",
        "é",
        "a\n",
        too_long.as_str(),
    ] {
        assert!(!valid_name(bad), "{bad:?}");
    }
}
