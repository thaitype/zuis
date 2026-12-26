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

mod tries_per_minute {
    use std::fs;

    use zuis_server::config::load_tries_per_minute;

    fn load(text: Option<&str>) -> Result<Option<usize>, String> {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("config.toml");
        if let Some(text) = text {
            fs::write(&path, text).expect("write");
        }
        load_tries_per_minute(&path).map_err(|e| e.to_string())
    }

    #[test]
    fn left_out_means_no_limit() {
        assert_eq!(load(None), Ok(None));
        assert_eq!(load(Some("")), Ok(None));
        assert_eq!(load(Some("[auth]\n")), Ok(None));
        assert_eq!(
            load(Some("[profiles.x]\nkind = \"grok\"\ncommand = \"grok\"\n")),
            Ok(None)
        );
    }

    #[test]
    fn a_whole_number_of_one_or_more_is_the_limit() {
        assert_eq!(load(Some("[auth]\ntries_per_minute = 30\n")), Ok(Some(30)));
        assert_eq!(load(Some("[auth]\ntries_per_minute = 1\n")), Ok(Some(1)));
    }

    #[test]
    fn zero_or_a_bad_value_is_refused_naming_the_field() {
        for bad in ["0", "-3", "\"30\"", "1.5", "true", "[]"] {
            let error = load(Some(&format!("[auth]\ntries_per_minute = {bad}\n"))).unwrap_err();
            assert!(error.contains("auth.tries_per_minute"), "{bad}: {error}");
        }
    }

    #[test]
    fn an_unknown_field_of_auth_is_refused() {
        assert!(load(Some("[auth]\ntries = 3\n")).is_err());
    }
}
