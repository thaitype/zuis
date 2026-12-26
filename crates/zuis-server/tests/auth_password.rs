use zuis_server::auth::password::*;

#[test]
fn t40_the_length_rules_count_characters_at_the_bottom_and_bytes_at_the_top() {
    assert!(check("elevenchars").is_err());
    assert!(check("twelve chars").is_ok());
    // Twelve characters of two bytes each.
    assert!(check(&"é".repeat(12)).is_ok());
    assert!(check(&"é".repeat(11)).is_err());
    assert!(check(&"a".repeat(1024)).is_ok());
    assert!(check(&"a".repeat(1025)).is_err());
    assert!(check(&"é".repeat(513)).is_err(), "1026 bytes");
}

#[test]
fn t40_a_hash_is_argon2id_salted_and_checks_only_its_password() {
    let one = hash("correct horse battery").expect("hash");
    let two = hash("correct horse battery").expect("hash");
    assert!(one.starts_with("$argon2id$"), "{one}");
    assert_ne!(one, two, "each hash has its own salt");
    assert!(verify(&one, "correct horse battery"));
    assert!(!verify(&one, "correct horse batterY"));
    assert!(!verify("not a hash", "correct horse battery"));
    assert!(!verify("", ""));
}
