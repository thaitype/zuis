//! The state folder and the socket of runners: a folder that others can open
//! is made private when it is zuisd's; one that cannot be made so leaves zuisd
//! running without the socket.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use zuis_api::Client;
use zuis_api::CreateBot;
use zuis_docker::RunnerLink;
use zuis_server::daemon::{Dirs, Options, prepare, prepare_as};
use zuis_server::runner::RunnerListener;

fn dirs(home: &Path, state_mode: u32) -> Dirs {
    let home = home.to_owned();
    let dirs = Dirs::from_env(|name| match name {
        "HOME" => Some(home.clone().into_os_string()),
        _ => None,
    })
    .expect("dirs");
    std::fs::create_dir_all(&dirs.state).unwrap();
    std::fs::set_permissions(&dirs.state, std::fs::Permissions::from_mode(state_mode)).unwrap();
    dirs
}

fn options() -> Options {
    Options {
        listen: "127.0.0.1:0".parse().unwrap(),
        auth: zuis_server::auth::config::AuthConfig {
            enabled: false,
            ..Default::default()
        },
        start_herdr: false,
        herdr_socket: Some("/nonexistent/herdr.sock".into()),
        ..Default::default()
    }
}

/// A state folder as 0.6 leaves it after a first run (the client file exists, so
/// nothing else tightens it), made open to others since.
async fn used_and_opened(home: &Path) -> Dirs {
    let dirs = dirs(home, 0o700);
    let first = prepare(&options(), &dirs).await.expect("first start");
    drop(first);
    // The socket of that run is not there for the next.
    std::fs::remove_dir_all(zuis_runner_proto::paths::node_folder(&dirs.state)).unwrap();
    std::fs::set_permissions(&dirs.state, std::fs::Permissions::from_mode(0o755)).unwrap();
    dirs
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn tighten_makes_an_open_folder_of_the_owner_private_and_says_so_once() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();
    let owner = rustix::process::geteuid().as_raw();
    let note = RunnerListener::tighten(&state, owner)
        .unwrap()
        .expect("a note");
    assert!(note.contains("0700"), "{note}");
    assert_eq!(mode(&state), 0o700);
    // Private already: nothing done, nothing said.
    assert_eq!(RunnerListener::tighten(&state, owner).unwrap(), None);
}

#[test]
fn tighten_leaves_the_folder_of_another_user_alone() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();
    let other = rustix::process::geteuid().as_raw() + 1;
    assert!(RunnerListener::tighten(&state, other).is_err());
    assert_eq!(mode(&state), 0o755);
}

// @proves container-host.modes
#[tokio::test]
async fn a_state_folder_open_to_others_is_tightened_and_zuisd_starts_with_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = used_and_opened(dir.path()).await;
    let daemon = prepare(&options(), &dirs).await.expect("zuisd starts");
    assert_eq!(mode(&dirs.state), 0o700);
    assert!(zuis_runner_proto::paths::node_socket(&dirs.state).exists());
    assert_eq!(daemon.runner_hub().runner_unavailable(), None);
}

/// A folder zuisd cannot make private: it still starts, a local bot works, the
/// socket is not made, and what has a runner says why and names the folder.
#[tokio::test]
async fn a_folder_that_cannot_be_tightened_leaves_zuisd_running_without_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = used_and_opened(dir.path()).await;
    let not_ours = rustix::process::geteuid().as_raw() + 1;
    let daemon = prepare_as(&options(), &dirs, not_ours)
        .await
        .expect("zuisd starts");
    assert_eq!(mode(&dirs.state), 0o755, "left as it was");
    // The address file of the run before is not written again in such a folder.
    let url = std::fs::read_to_string(dirs.state.join("url")).unwrap();
    assert!(
        !url.ends_with(&format!(":{}\n", daemon.address.port())),
        "{url}"
    );
    assert!(!zuis_runner_proto::paths::node_folder(&dirs.state).exists());
    let why = daemon.runner_hub().runner_unavailable().expect("a reason");
    assert!(why.contains(&dirs.state.display().to_string()), "{why}");
    assert!(why.contains("no runner can connect"), "{why}");
    // The local bot works as before.
    let url = format!("http://{}", daemon.address);
    tokio::spawn(daemon.serve(std::future::pending()));
    let client = Client::new(&url).expect("client");
    client
        .create(&CreateBot {
            name: "a".into(),
            profile: "claude".into(),
            home: None,
            runtime: None,
        })
        .await
        .expect("a local bot is made");
    assert_eq!(client.bot("a").await.expect("bot").name, "a");
}
