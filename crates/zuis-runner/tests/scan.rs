//! Rules of the runner's sources, kept by a test and not by a promise.

use std::path::Path;

fn sources() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect()
}

/// Typing into a pane and reading a screen happen in the dispatcher and
/// nowhere else.
#[test]
fn only_the_dispatcher_types_and_reads_the_screen() {
    let all = sources();
    assert!(all.iter().any(|(name, _)| name == "dispatcher.rs"));
    for needle in [".submit(", ".peek("] {
        let found: Vec<&str> = all
            .iter()
            .filter(|(_, text)| {
                text.lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .any(|l| l.contains(needle))
            })
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(found, ["dispatcher.rs"], "{needle}");
    }
}

/// The environment is read in `main` and handed on, and the token is never in
/// it: the runner reads the token from its file.
// @proves node-socket.token-hidden
#[test]
fn the_environment_is_read_in_main_only_and_the_token_is_not_in_it() {
    for (name, text) in sources() {
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        if name != "main.rs" {
            assert!(!code.contains("env::var"), "{name}");
        }
        assert!(!code.contains("ZUIS_TOKEN\""), "{name}");
    }
}
