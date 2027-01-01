//! Where `zuis` finds zuisd when only `ZUIS_HOME` says something (@ref SERVER-11).

mod common;

use std::fs;

use common::{Ran, zuis_bare};
use tokio::net::TcpListener;

struct Home(tempfile::TempDir);

impl Home {
    fn new(file: &str) -> Self {
        let dir = tempfile::tempdir().expect("dir");
        fs::create_dir_all(dir.path().join("node/state")).expect("dir");
        fs::write(dir.path().join("node/state/url"), file).expect("url");
        Self(dir)
    }

    fn file(&self) -> String {
        self.0.path().join("node/state/url").display().to_string()
    }

    async fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Ran {
        let home = self.0.path().to_str().expect("utf8");
        let mut all = vec![("ZUIS_HOME", home)];
        all.extend_from_slice(env);
        zuis_bare(args, "", &all).await
    }
}

/// An address nothing listens on: it was bound and let go.
async fn gone() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    format!("http://{}", listener.local_addr().expect("address"))
}

#[tokio::test]
async fn a_file_of_a_zuisd_that_is_gone_is_exit_3_and_named() {
    let url = gone().await;
    let home = Home::new(&format!("{url}\n"));
    let ran = home.run(&["ls"], &[]).await;
    assert_eq!(ran.code, 3, "{}", ran.err);
    assert!(ran.err.contains(&url), "{}", ran.err);
    let hint = format!(
        "hint: that address is from {}: start zuisd again, or set ZUIS_URL or --url",
        home.file()
    );
    assert!(ran.err.contains(&hint), "{}", ran.err);
}

#[tokio::test]
async fn a_broken_file_is_exit_3_and_says_the_way_out() {
    let home = Home::new("");
    let ran = home.run(&["ls"], &[]).await;
    assert_eq!(ran.code, 3, "{}", ran.err);
    let said = format!(
        "error: {} does not hold the address of a zuisd: start zuisd again, or set ZUIS_URL or --url",
        home.file()
    );
    assert_eq!(ran.err.trim_end(), said);
}

#[tokio::test]
async fn a_given_address_wins_before_the_file_is_read() {
    let url = gone().await;
    let home = Home::new("broken");
    let by_flag = home.run(&["--url", &url, "ls"], &[]).await;
    let by_variable = home.run(&["ls"], &[("ZUIS_URL", &url)]).await;
    for ran in [by_flag, by_variable] {
        assert!(ran.err.contains(&url), "{}", ran.err);
        assert!(!ran.err.contains(&home.file()), "{}", ran.err);
    }
    // In a container: the runner's socket, whatever a file says.
    let socket = [("ZUIS_URL", "unix:/nonexistent/runner.sock")];
    let ran = home.run(&["send", "b", "x"], &socket).await;
    assert!(ran.err.contains("/nonexistent/runner.sock"), "{}", ran.err);
    assert!(!ran.err.contains(&home.file()), "{}", ran.err);
}

#[tokio::test]
async fn what_needs_no_zuisd_does_not_read_the_file() {
    let home = Home::new("broken");
    for args in [
        &["guide"][..],
        &["--help"],
        &["ls", "--help"],
        &["--version"],
    ] {
        let ran = home.run(args, &[]).await;
        assert_eq!((ran.code, ran.err.as_str()), (0, ""), "{args:?}");
    }
}
