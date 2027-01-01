#[path = "../../zuis-server/tests/common/guard.rs"]
mod guard;

use std::path::Path;

use zuis_runner::Config;

fn config(root: &Path) -> Config {
    let pairs = [
        ("ZUIS_BOT", "bot-a".to_owned()),
        ("ZUIS_NODE_URL", "unix:/n.sock".to_owned()),
        ("ZUIS_TOKEN_FILE", "/t".to_owned()),
        (
            "ZUIS_HOME",
            root.join("home/.zuis").to_string_lossy().into_owned(),
        ),
        ("HOME", root.join("home").to_string_lossy().into_owned()),
        (
            "ZUIS_RUNTIME_DIR",
            root.join("run").to_string_lossy().into_owned(),
        ),
    ];
    Config::from_env(&|name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    })
    .unwrap()
}

#[test]
fn the_socket_of_herdr_is_reached_through_a_link_into_the_runtime_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let config = config(&root);
    let herdr = zuis_runner::herdr::config(&config).unwrap();
    let socket = herdr.socket_path().to_owned();
    // Where Herdr looks is under the home's config...
    assert!(socket.starts_with(root.join("home/.config/herdr/sessions/zuis")));
    // ...and what it finds is in the runtime folder.
    let parent = socket.parent().unwrap();
    assert_eq!(parent.canonicalize().unwrap(), root.join("run/herdr/zuis"));
    // The log is in the volume.
    assert!(!root.join("run").join("herdr.log").exists());
    // Again: nothing changes.
    zuis_runner::herdr::config(&config).unwrap();
}

#[test]
fn a_stale_link_is_replaced_and_a_folder_with_files_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let config = config(&root);
    let sessions = root.join("home/.config/herdr/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::os::unix::fs::symlink("/nonexistent/old", sessions.join("zuis")).unwrap();
    zuis_runner::herdr::config(&config).unwrap();
    assert_eq!(
        std::fs::read_link(sessions.join("zuis")).unwrap(),
        root.join("run/herdr/zuis")
    );
    // A real folder with something in it (a Herdr of an older layout).
    std::fs::remove_file(sessions.join("zuis")).unwrap();
    std::fs::create_dir(sessions.join("zuis")).unwrap();
    std::fs::write(sessions.join("zuis/keep.txt"), "x").unwrap();
    assert!(zuis_runner::herdr::config(&config).is_err());
    assert!(sessions.join("zuis/keep.txt").exists());
    // An empty one is replaced.
    std::fs::remove_file(sessions.join("zuis/keep.txt")).unwrap();
    zuis_runner::herdr::config(&config).unwrap();
}

/// With a real Herdr: the server starts from the runner's own config and no
/// socket is made under the home. Needs `herdr`; run with `--ignored`.
#[tokio::test]
#[ignore = "starts a real Herdr server"]
async fn no_socket_lands_under_the_home() {
    use std::os::unix::fs::FileTypeExt;
    use zuis_core::terminal::TerminalEngine;
    // Where the clean-up of a killed run looks.
    let dir = tempfile::Builder::new()
        .prefix("zt.")
        .tempdir_in("/tmp")
        .unwrap();

    let root = dir.path().canonicalize().unwrap();
    let mut config = config(&root);
    // A session of its own, and no update check.
    config.herdr_session = format!("zuis-rt-{}", std::process::id());
    std::fs::create_dir_all(root.join("home/.config/herdr")).unwrap();
    std::fs::write(
        root.join("home/.config/herdr/config.toml"),
        "[updates]\nauto_check = false\n",
    )
    .unwrap();
    let env: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("PATH".into(), std::env::var_os("PATH").unwrap()),
        ("HOME".into(), root.join("home").into()),
        ("XDG_CONFIG_HOME".into(), config.config_home.clone().into()),
    ];
    let herdr = zuis_runner::herdr::config(&config).unwrap().with_env(env);
    let engine = zuis_herdr::HerdrEngine::new(herdr);
    let config_home = config.config_home.strip_prefix(&root).unwrap();
    guard::own(
        &root,
        &config.herdr_session,
        "home",
        config_home.to_str().unwrap(),
    );
    engine.ensure_running().await.unwrap();
    let sockets_under = |at: &Path| {
        let mut found = Vec::new();
        let mut stack = vec![at.to_owned()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let t = e.file_type().unwrap();
                if t.is_socket() {
                    found.push(e.path());
                } else if t.is_dir() {
                    stack.push(e.path());
                }
            }
        }
        found
    };
    let in_home = sockets_under(&root.join("home"));
    let in_run = sockets_under(&root.join("run"));
    // Stop the server before judging, so that nothing is left running.
    guard::release(&root);
    assert!(in_home.is_empty(), "{in_home:?}");
    assert!(
        in_run.iter().any(|p| p.ends_with("herdr.sock")),
        "{in_run:?}"
    );
}
