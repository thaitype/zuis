mod fake_docker;

use fake_docker::FakeDocker;
use serde_json::json;
use zuis_docker::modes::UserNamespace;
use zuis_docker::{DockerConfig, ImageUser, UserCache, image_user, probe, run_as, user_namespace};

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
        let why = probe(&cfg(&f, unset), ME, &UserCache::default())
            .await
            .unwrap_err();
        assert_eq!(why, "ZUIS_DOCKER_IMAGE is not set");
    }
    assert!(f.log().is_empty());
}

#[tokio::test]
async fn an_image_that_is_not_on_the_host_is_unavailable() {
    let f = docker("1000:1000").await;
    let why = probe(&cfg(&f, Some("missing:1")), ME, &UserCache::default())
        .await
        .unwrap_err();
    assert_eq!(why, "the image missing:1 is not on this host");
    // Nothing was pulled or made.
    assert!(f.log().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn a_good_image_is_ready_with_its_uid() {
    let f = docker("1000:1000").await;
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap();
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
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap();
    assert_eq!((r.run_as.uid, r.run_as.same_user), (None, None));
}

// @proves container-host.non-root
#[tokio::test]
async fn an_image_that_runs_as_root_is_refused() {
    for user in ["", "root", "0", "0:0"] {
        let f = docker(user).await;
        let why = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
            .await
            .unwrap_err();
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
    assert!(
        probe(&c, ME, &UserCache::default())
            .await
            .unwrap_err()
            .contains("does not answer")
    );
    let f = docker("1000").await;
    f.model.lock().unwrap().version =
        Some(json!({ "Version": "1", "ApiVersion": "1.39", "MinAPIVersion": "1.12" }));
    assert!(
        probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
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
        probe(&c, ME, &UserCache::default())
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
        probe(&c, ME, &UserCache::default()).await.unwrap_err(),
        "Docker has no runtime named \"runsc\""
    );
    f.model.lock().unwrap().info = json!({ "Runtimes": { "runc": {}, "runsc": {} } });
    assert!(probe(&c, ME, &UserCache::default()).await.is_ok());
}

#[tokio::test]
async fn a_bad_prefix_is_unavailable() {
    let f = docker("1000").await;
    let mut c = cfg(&f, Some("user-img:1"));
    c.prefix = Some("Bad".into());
    assert!(
        probe(&c, ME, &UserCache::default())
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
async fn run_as_matrix() {
    use UserNamespace as N;
    assert_eq!(run_as(Some(1000), N::None, 1000).same_user, Some(true));
    assert_eq!(run_as(Some(1001), N::None, 1000).same_user, Some(false));
    assert_eq!(
        run_as(Some(1000), N::UsernsRemap, 1000).same_user,
        Some(false)
    );
    assert_eq!(run_as(Some(1000), N::Rootless, 1000).same_user, None);
    assert_eq!(run_as(None, N::None, 1000).same_user, None);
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

const PASSWD: &str =
    "root:x:0:0:root:/root:/bin/bash\nzuis:x:1000:1001:zuis:/home/zuis:/bin/bash\n";
const GROUP: &str = "root:x:0:\nstaff:x:50:\nzuis:x:1001:\n";

async fn named(user: &str) -> FakeDocker {
    let f = docker(user).await;
    f.add_image_file("user-img:1", "/etc/passwd", PASSWD);
    f.add_image_file("user-img:1", "/etc/group", GROUP);
    f
}

fn probe_calls(f: &FakeDocker) -> Vec<String> {
    f.log()
        .iter()
        .filter(|r| r.path.contains("/containers/") || r.path.ends_with("/containers/create"))
        .map(|r| format!("{} {}", r.method, r.path.rsplit('/').next().unwrap_or("")))
        .collect()
}

// @proves container-host.image-user-unrun
#[tokio::test]
async fn a_user_given_by_name_is_read_from_the_image_without_running_it() {
    let f = named("zuis").await;
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap();
    assert_eq!(r.ids, Some((1000, 1001)));
    assert_eq!((r.run_as.uid, r.run_as.same_user), (Some(1000), Some(true)));
    // One container, made and never started, named with the prefix, and gone afterwards.
    let log = f.log();
    let made: Vec<_> = log
        .iter()
        .filter(|r| r.path.ends_with("/containers/create"))
        .collect();
    assert_eq!(made.len(), 1);
    assert!(
        made[0].query["name"].starts_with("zuis-test-probe-"),
        "{:?}",
        made[0].query
    );
    assert_eq!(made[0].body["NetworkDisabled"], true);
    assert!(
        !log.iter().any(|r| r.path.ends_with("/start")),
        "{:?}",
        probe_calls(&f)
    );
    assert!(f.model.lock().unwrap().containers.is_empty(), "removed");
    assert!(
        log.iter()
            .any(|r| r.method == "DELETE" && r.path.contains("/containers/"))
    );
}

#[tokio::test]
async fn every_form_of_a_user_is_read() {
    for (user, want) in [
        ("zuis", Some((1000, 1001))),
        ("zuis:staff", Some((1000, 50))),
        ("zuis:77", Some((1000, 77))),
        ("1000:staff", Some((1000, 50))),
        ("1000:zuis", Some((1000, 1001))),
        ("1000", Some((1000, 1000))),
        ("1000:1001", Some((1000, 1001))),
        ("nobody", None),
        ("zuis:nogroup", None),
        ("1000:nogroup", None),
    ] {
        let f = named(user).await;
        let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
            .await
            .unwrap();
        assert_eq!(r.ids, want, "{user}");
        assert_eq!(r.run_as.uid, want.map(|w| w.0), "{user}");
        assert!(
            f.model.lock().unwrap().containers.is_empty(),
            "{user}: removed"
        );
    }
}

#[tokio::test]
async fn a_number_needs_no_container_to_ask() {
    for user in ["1000", "1000:1000"] {
        let f = named(user).await;
        probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
            .await
            .unwrap();
        assert!(
            !f.log()
                .iter()
                .any(|r| r.path.ends_with("/containers/create")),
            "{user}"
        );
    }
}

#[tokio::test]
async fn a_name_that_is_root_in_the_files_is_refused() {
    let f = docker("toor").await;
    f.add_image_file("user-img:1", "/etc/passwd", "toor:x:0:0::/:/bin/sh\n");
    f.add_image_file("user-img:1", "/etc/group", "root:x:0:\n");
    let why = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap_err();
    assert!(why.contains("runs as root"), "{why}");
    assert!(f.model.lock().unwrap().containers.is_empty());
}

#[tokio::test]
async fn files_that_cannot_be_read_leave_the_uid_unknown_and_the_container_removed() {
    // No passwd at all.
    let f = docker("zuis").await;
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap();
    assert_eq!(r.ids, None);
    assert!(f.model.lock().unwrap().containers.is_empty());
    // Docker refuses the archive.
    let f = named("zuis").await;
    f.model.lock().unwrap().fail.insert("/archive".into(), 500);
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap();
    assert_eq!(r.ids, None);
    assert!(
        f.model.lock().unwrap().containers.is_empty(),
        "removed after the error too"
    );
    // A file that is not a passwd file.
    let f = docker("zuis").await;
    f.add_image_file("user-img:1", "/etc/passwd", "\u{0}\u{1}garbage\n::::\n");
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &UserCache::default())
        .await
        .unwrap();
    assert_eq!(r.ids, None);
}

#[tokio::test]
async fn the_answer_is_kept_by_the_image_id_and_asked_again_for_a_rebuilt_image() {
    let f = named("zuis").await;
    let cache = UserCache::default();
    let asks = |f: &FakeDocker| {
        f.log()
            .iter()
            .filter(|r| r.path.ends_with("/containers/create"))
            .count()
    };
    probe(&cfg(&f, Some("user-img:1")), ME, &cache)
        .await
        .unwrap();
    probe(&cfg(&f, Some("user-img:1")), ME, &cache)
        .await
        .unwrap();
    assert_eq!(asks(&f), 1, "the same image is not asked twice");
    // Built again under the same name: another id, and now another uid.
    f.add_image("user-img:1", "sha256:rebuilt", "zuis");
    f.add_image_file("user-img:1", "/etc/passwd", "zuis:x:2000:2000::/:/bin/sh\n");
    f.add_image_file("user-img:1", "/etc/group", "zuis:x:2000:\n");
    let r = probe(&cfg(&f, Some("user-img:1")), ME, &cache)
        .await
        .unwrap();
    assert_eq!(asks(&f), 2);
    assert_eq!(r.ids, Some((2000, 2000)));
}
