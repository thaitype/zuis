mod fake_docker;

use fake_docker::FakeDocker;
use serde_json::json;
use zuis_docker::modes::UserNamespace;
use zuis_docker::{DockerConfig, ImageUser, image_user, log_line, probe, run_as, user_namespace};

const ME: u32 = 1000;

async fn docker(user: &str) -> FakeDocker {
    let f = FakeDocker::start().await;
    f.add_image("user-img:1", "sha256:img", user);
    f.model.lock().unwrap().info =
        json!({ "SecurityOptions": ["name=seccomp,profile=builtin"], "Runtimes": { "runc": {} } });
    f
}

fn cfg(f: &FakeDocker, image: Option<&str>) -> DockerConfig {
    DockerConfig {
        host: Some(format!("unix://{}", f.socket().display())),
        prefix: Some("zuis-test-".into()),
        image: image.map(str::to_owned),
        ..DockerConfig::default()
    }
}

#[tokio::test]
async fn no_image_set_is_unavailable_and_asks_docker_nothing() {
    let f = docker("1000:1000").await;
    for unset in [None, Some(""), Some("  ")] {
        let why = probe(&cfg(&f, unset), ME).await.unwrap_err();
        assert_eq!(why, "ZUIS_DOCKER_IMAGE is not set");
    }
    assert!(f.log().is_empty());
}

#[tokio::test]
async fn an_image_that_is_not_on_the_host_is_unavailable() {
    let f = docker("1000:1000").await;
    let why = probe(&cfg(&f, Some("missing:1")), ME).await.unwrap_err();
    assert_eq!(why, "the image missing:1 is not on this host");
    // Nothing was pulled or made.
    assert!(f.log().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn a_good_image_is_ready_with_its_uid() {
    let f = docker("1000:1000").await;
    let r = probe(&cfg(&f, Some("user-img:1")), ME).await.unwrap();
    assert_eq!(
        (r.image_id.as_str(), r.run_as.uid, r.run_as.same_user),
        ("sha256:img", Some(1000), Some(true))
    );
    assert!(r.names.prefix() == "zuis-test-");
    // The version used is the lower of Docker's and zuis's newest.
    assert!(f.log().iter().any(|r| r.path == "/info"));
}

#[tokio::test]
async fn a_named_user_has_no_uid_until_hello() {
    let f = docker("zuis").await;
    let r = probe(&cfg(&f, Some("user-img:1")), ME).await.unwrap();
    assert_eq!((r.run_as.uid, r.run_as.same_user), (None, None));
    assert!(log_line(&r.run_as).contains("uid unknown"));
}

#[tokio::test]
async fn an_image_that_runs_as_root_is_refused() {
    for user in ["", "root", "0", "0:0"] {
        let f = docker(user).await;
        let why = probe(&cfg(&f, Some("user-img:1")), ME).await.unwrap_err();
        assert!(why.contains("runs as root"), "{user:?}: {why}");
    }
}

#[tokio::test]
async fn docker_that_does_not_answer_or_is_too_old_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let c = DockerConfig {
        host: Some(format!("unix://{}/none.sock", dir.path().display())),
        image: Some("x".into()),
        ..DockerConfig::default()
    };
    assert!(probe(&c, ME).await.unwrap_err().contains("does not answer"));
    let f = docker("1000").await;
    f.model.lock().unwrap().version =
        Some(json!({ "Version": "1", "ApiVersion": "1.39", "MinAPIVersion": "1.12" }));
    assert!(
        probe(&cfg(&f, Some("user-img:1")), ME)
            .await
            .unwrap_err()
            .contains("older than")
    );
    let f = docker("1000").await;
    let c = DockerConfig {
        host: Some("tcp://x:1".into()),
        ..cfg(&f, Some("user-img:1"))
    };
    assert!(
        probe(&c, ME)
            .await
            .unwrap_err()
            .contains("only a unix socket")
    );
}

#[tokio::test]
async fn the_docker_runtime_must_be_listed() {
    let f = docker("1000").await;
    let mut c = cfg(&f, Some("user-img:1"));
    c.docker_runtime = Some("runsc".into());
    assert_eq!(
        probe(&c, ME).await.unwrap_err(),
        "Docker has no runtime named \"runsc\""
    );
    f.model.lock().unwrap().info = json!({ "Runtimes": { "runc": {}, "runsc": {} } });
    assert!(probe(&c, ME).await.is_ok());
}

#[tokio::test]
async fn a_bad_prefix_is_unavailable() {
    let f = docker("1000").await;
    let mut c = cfg(&f, Some("user-img:1"));
    c.prefix = Some("Bad".into());
    assert!(
        probe(&c, ME)
            .await
            .unwrap_err()
            .contains("ZUIS_DOCKER_PREFIX")
    );
}

#[test]
fn image_users() {
    assert_eq!(image_user("1000"), ImageUser::Uid(1000));
    assert_eq!(image_user("1000:1000"), ImageUser::Uid(1000));
    assert_eq!(image_user("zuis"), ImageUser::Named);
    assert_eq!(image_user("zuis:zuis"), ImageUser::Named);
    assert_eq!(image_user(""), ImageUser::Root);
}

#[tokio::test]
async fn run_as_matrix_and_log_lines() {
    use UserNamespace as N;
    assert_eq!(run_as(Some(1000), N::None, 1000).same_user, Some(true));
    assert_eq!(run_as(Some(1001), N::None, 1000).same_user, Some(false));
    assert_eq!(
        run_as(Some(1000), N::UsernsRemap, 1000).same_user,
        Some(false)
    );
    assert_eq!(run_as(Some(1000), N::Rootless, 1000).same_user, None);
    assert_eq!(run_as(None, N::None, 1000).same_user, None);
    assert_eq!(
        log_line(&run_as(Some(1000), N::UsernsRemap, 1000)),
        "docker: bots run as uid 1000 in the container, user namespace userns-remap, same user as zuisd: no"
    );
    let info = |opts: &[&str]| zuis_docker::Info {
        security_options: opts.iter().map(|s| (*s).to_owned()).collect(),
        ..Default::default()
    };
    assert_eq!(
        user_namespace(&info(&["name=seccomp,profile=builtin"])),
        N::None
    );
    assert_eq!(user_namespace(&info(&["name=userns"])), N::UsernsRemap);
    assert_eq!(
        user_namespace(&info(&["name=rootless", "name=seccomp"])),
        N::Rootless
    );
}
