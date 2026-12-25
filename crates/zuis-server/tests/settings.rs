//! `ZUIS_LOGS_WARN_SIZE` (SERVER-3): parsed here, used by the ledger (SERVER-6).

use zuis_server::daemon::{DEFAULT_LOGS_WARN_SIZE, logs_warn_size};

fn size(text: &str) -> Option<u64> {
    logs_warn_size(Some(text)).ok()
}

#[test]
fn t21_the_default_is_one_gib() {
    assert_eq!(logs_warn_size(None).expect("default"), 1 << 30);
    assert_eq!(DEFAULT_LOGS_WARN_SIZE, 1 << 30);
}

#[test]
fn t21_a_whole_number_with_an_optional_unit_of_1024() {
    assert_eq!(size("0"), Some(0), "0 turns it off");
    assert_eq!(size("500"), Some(500));
    for (text, bytes) in [
        ("2K", 2 << 10),
        ("2KB", 2 << 10),
        ("2KiB", 2 << 10),
        ("2kib", 2 << 10),
        ("3M", 3 << 20),
        ("3MB", 3 << 20),
        ("3MiB", 3 << 20),
        ("1G", 1 << 30),
        ("4GB", 4 << 30),
        ("4GiB", 4 << 30),
    ] {
        assert_eq!(size(text), Some(bytes), "{text}");
    }
}

#[test]
fn t21_anything_else_is_refused_naming_the_variable() {
    for bad in [
        "",
        "G",
        "1.5G",
        "-1",
        " 1G",
        "1 G",
        "1T",
        "1GBB",
        "one",
        "99999999999999999999",
        "99999999999999999G",
    ] {
        let error = logs_warn_size(Some(bad)).expect_err(bad);
        assert!(
            error.to_string().contains("ZUIS_LOGS_WARN_SIZE"),
            "{bad:?}: {error}"
        );
    }
}
