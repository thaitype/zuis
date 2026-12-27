use std::path::PathBuf;

use zuis_runner::Config;
use zuis_runner_proto::paths;

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

const FULL: [(&str, &str); 6] = [
    ("ZUIS_BOT", "bot-a"),
    ("ZUIS_NODE_URL", "unix:/run/zuis/node/node.sock"),
    ("ZUIS_TOKEN_FILE", "/run/zuis/tokens/bot-a"),
    ("ZUIS_HOME", "/home/zuis/.zuis"),
    ("HOME", "/home/zuis"),
    ("XDG_CONFIG_HOME", ""),
];

/// What the node's container sets, and what the runner makes of it.
#[test]
fn the_layout_comes_from_the_zuis_home_and_the_bot() {
    let config = Config::from_env(&env(&FULL)).unwrap();
    assert_eq!(
        config.home,
        PathBuf::from("/home/zuis/.zuis/node/bots/bot-a")
    );
    assert_eq!(
        config.hook_dir,
        PathBuf::from("/home/zuis/.zuis/node/state/sessions")
    );
    assert_eq!(config.runner_socket, PathBuf::from("/run/zuis/runner.sock"));
    assert_eq!(config.runtime_dir, PathBuf::from("/run/zuis"));
    assert_eq!(config.config_home, PathBuf::from("/home/zuis/.config"));
    assert_eq!(config.token_file, PathBuf::from("/run/zuis/tokens/bot-a"));
    // The same, from the one place the runtime also takes it from.
    assert_eq!(config.home, paths::home_of(&config.zuis_home, "bot-a"));
    assert_eq!(config.hook_dir, paths::hook_dir(&config.zuis_home));
    assert_eq!(paths::RUNNER_SOCKET, "/run/zuis/runner.sock");
}

#[test]
fn the_four_settings_are_required_and_nothing_else_is() {
    for missing in ["ZUIS_BOT", "ZUIS_NODE_URL", "ZUIS_TOKEN_FILE", "ZUIS_HOME"] {
        let pairs: Vec<_> = FULL
            .iter()
            .filter(|(k, _)| *k != missing)
            .copied()
            .collect();
        let error = Config::from_env(&env(&pairs)).unwrap_err();
        assert!(error.contains(missing), "{missing}: {error}");
    }
    let mut pairs = FULL.to_vec();
    pairs.push(("ZUIS_HOME", "relative/home"));
    pairs.reverse();
    assert!(
        Config::from_env(&env(&pairs))
            .unwrap_err()
            .contains("absolute")
    );
    // The one optional setting moves the runtime folder, and the socket with it.
    let mut pairs = FULL.to_vec();
    pairs.push(("ZUIS_RUNTIME_DIR", "/tmp/rt"));
    let config = Config::from_env(&env(&pairs)).unwrap();
    assert_eq!(config.runner_socket, PathBuf::from("/tmp/rt/runner.sock"));
}

/// The old names are gone: the layout is not set twice.
#[test]
fn the_runner_reads_no_setting_for_the_home_the_hooks_or_the_state() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for old in [
            "ZUIS_HOME_DIR",
            "ZUIS_HOOK_DIR",
            "ZUIS_RUNNER_STATE",
            "/var/lib/zuis",
        ] {
            assert!(!text.contains(old), "{old}");
        }
    }
}
