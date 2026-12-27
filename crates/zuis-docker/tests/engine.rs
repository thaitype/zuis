mod fake_docker;

use std::collections::BTreeMap;
use std::time::Duration;

use fake_docker::FakeDocker;
use serde_json::json;
use zuis_docker::{DockerError, Engine, Names, parse_host};

fn engine(f: &FakeDocker) -> Engine {
    Engine::new(f.socket(), Duration::from_secs(5)).with_api_version("1.47")
}

#[test]
fn docker_host_forms() {
    assert_eq!(
        parse_host(None).unwrap().to_str().unwrap(),
        "/var/run/docker.sock"
    );
    assert_eq!(
        parse_host(Some("unix:///run/user/1/docker.sock"))
            .unwrap()
            .to_str()
            .unwrap(),
        "/run/user/1/docker.sock"
    );
    assert_eq!(
        parse_host(Some("/x/d.sock")).unwrap().to_str().unwrap(),
        "/x/d.sock"
    );
    assert!(
        parse_host(Some("tcp://1.2.3.4:2375"))
            .unwrap_err()
            .contains("only a unix socket")
    );
    assert!(parse_host(Some("unix://rel")).is_err());
}

#[tokio::test]
async fn version_info_and_image() {
    let f = FakeDocker::start().await;
    f.add_image("img:1", "sha256:abc", "1000:1000");
    f.model.lock().unwrap().info = json!({ "SecurityOptions": ["name=seccomp", "name=userns"], "Runtimes": { "runc": {}, "runsc": {} } });
    let e = engine(&f);
    let v = e.version().await.unwrap();
    assert_eq!(
        (v.api_version.as_str(), v.min_api_version.as_str()),
        ("1.55", "1.40")
    );
    let i = e.info().await.unwrap();
    assert!(i.security_options.iter().any(|s| s == "name=userns"));
    assert!(i.runtimes.contains_key("runsc"));
    let img = e.image_inspect("img:1").await.unwrap().unwrap();
    assert_eq!(
        (img.id.as_str(), img.config.user.as_str()),
        ("sha256:abc", "1000:1000")
    );
    assert!(e.image_inspect("nope:1").await.unwrap().is_none());
    // The versioned path is used, and `/version` is not versioned.
    assert!(f.log().iter().any(|r| r.path == "/version"));
}

#[tokio::test]
async fn no_socket_is_unreachable() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(&dir.path().join("none.sock"), Duration::from_secs(5));
    assert!(matches!(
        e.version().await,
        Err(DockerError::Unreachable(_))
    ));
}

#[tokio::test]
async fn a_docker_that_hangs_times_out() {
    let f = FakeDocker::start().await;
    f.model.lock().unwrap().hang = Some("GET /version".into());
    let e = Engine::new(f.socket(), Duration::from_millis(200));
    let started = std::time::Instant::now();
    assert!(
        matches!(e.version().await, Err(DockerError::Unreachable(m)) if m.contains("no answer"))
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn an_error_answer_keeps_docker_message() {
    let f = FakeDocker::start().await;
    f.model.lock().unwrap().fail.insert("GET /info".into(), 500);
    let err = engine(&f).info().await.unwrap_err();
    assert_eq!(err.status(), Some(500));
    assert!(err.to_string().contains("injected failure"));
}

#[tokio::test]
async fn list_finds_by_labels_and_prefix_only() {
    let f = FakeDocker::start().await;
    let ours = Names::new(Some("zuis-test-")).unwrap();
    let real = Names::new(None).unwrap();
    let e = engine(&f);
    let spec = |labels: &BTreeMap<String, String>| json!({ "Image": "img", "Labels": labels });
    let mine = ours.new_box();
    e.container_create(&mine, &spec(&ours.labels(&mine, "b1", "alice")))
        .await
        .unwrap();
    let other = real.new_box();
    e.container_create(&other, &spec(&real.labels(&other, "b2", "alice")))
        .await
        .unwrap();
    e.container_create("plain", &spec(&BTreeMap::new()))
        .await
        .unwrap();
    let found = e.container_list(&ours.filter(Some("alice"))).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].names, [format!("/{mine}")]);
    assert!(ours.owns(&found[0].labels, Some("alice")));
    // Volumes the same way.
    e.volume_create(&mine, &ours.labels(&mine, "b1", "alice"))
        .await
        .unwrap();
    e.volume_create("someone-elses", &BTreeMap::new())
        .await
        .unwrap();
    let v = e.volume_list(&ours.filter(None)).await.unwrap();
    assert_eq!(
        v.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        [mine.as_str()]
    );
}

#[tokio::test]
async fn container_calls_and_gone_answers() {
    let f = FakeDocker::start().await;
    let e = engine(&f);
    let id = e
        .container_create("c1", &json!({ "Image": "img", "Labels": {} }))
        .await
        .unwrap();
    e.container_start(&id).await.unwrap();
    assert!(
        e.container_inspect(&id)
            .await
            .unwrap()
            .unwrap()
            .state
            .running
    );
    e.container_stop(&id, 10).await.unwrap();
    assert!(
        f.log().iter().any(
            |r| r.path.ends_with("/stop") && r.query.get("t").map(String::as_str) == Some("10")
        )
    );
    e.container_remove(&id).await.unwrap();
    e.container_remove(&id).await.unwrap();
    assert!(e.container_inspect(&id).await.unwrap().is_none());
    e.volume_remove("never-was").await.unwrap();
}
