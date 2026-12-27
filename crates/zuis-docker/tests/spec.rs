use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;
use zuis_docker::modes::{UserNamespace, mount_modes};
use zuis_docker::spec::{Plan, SpecError, container_spec};

fn plan<'a>(labels: &'a BTreeMap<String, String>) -> Plan<'a> {
    Plan {
        image: "zuis-test-runtime:0.7.0",
        volume: "zuis-test-box-aaaaaaaa",
        labels,
        node_dir: PathBuf::from("/state/runner"),
        tokens_dir: PathBuf::from("/state/boxes/zuis-test-box-aaaaaaaa/tokens"),
        secrets_dir: Some(PathBuf::from("/state/boxes/zuis-test-box-aaaaaaaa/secrets")),
        token_file: "alice-label",
        bot: "alice",
        image_uid: 1000,
        image_gid: 1000,
        docker_runtime: None,
    }
}

fn labels() -> BTreeMap<String, String> {
    BTreeMap::from([("zuis.box".to_owned(), "zuis-test-box-aaaaaaaa".to_owned())])
}

// @proves container-host.hardening
// @proves container-host.no-docker-socket
#[test]
fn hardening_fields() {
    let l = labels();
    let v = container_spec(&plan(&l)).unwrap();
    let h = &v["HostConfig"];
    assert_eq!(h["CapDrop"], serde_json::json!(["ALL"]));
    assert_eq!(h["Privileged"], Value::Bool(false));
    assert_eq!(h["Init"], Value::Bool(true));
    assert_eq!(
        h["SecurityOpt"],
        serde_json::json!(["no-new-privileges:true"])
    );
    assert_eq!(h["PublishAllPorts"], Value::Bool(false));
    assert!(h.get("PortBindings").is_none());
    assert!(h.get("CapAdd").is_none());
    assert!(
        v.get("User").is_none(),
        "the image's own non-root user runs it"
    );
    assert!(v.get("ExposedPorts").is_none());
}

// @proves container-host.mounts
#[test]
fn mounts_are_the_volume_and_three_folders() {
    let l = labels();
    let v = container_spec(&plan(&l)).unwrap();
    let binds: Vec<&str> = v["HostConfig"]["Binds"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        binds,
        [
            "zuis-test-box-aaaaaaaa:/home/zuis",
            "/state/runner:/run/zuis/node:ro",
            "/state/boxes/zuis-test-box-aaaaaaaa/tokens:/run/zuis/tokens:ro",
            "/state/boxes/zuis-test-box-aaaaaaaa/secrets:/run/secrets:ro",
        ]
    );
    assert!(
        v["HostConfig"]["Tmpfs"]["/run/zuis"]
            .as_str()
            .unwrap()
            .contains("uid=1000")
    );
    assert!(!v.to_string().contains("docker.sock"));
}

// @proves container-host.mounts
#[test]
fn the_socket_mount_is_the_folder() {
    let l = labels();
    let v = container_spec(&plan(&l)).unwrap();
    let env: Vec<&str> = v["Env"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(env.contains(&"ZUIS_NODE_URL=unix:/run/zuis/node/node.sock"));
    assert!(env.contains(&"ZUIS_TOKEN_FILE=/run/zuis/tokens/alice-label"));
    assert!(env.contains(&"ZUIS_BOT=alice"));
}

// @proves container-host.no-docker-socket
#[test]
fn the_docker_socket_is_never_mounted() {
    let l = labels();
    let mut p = plan(&l);
    p.node_dir = PathBuf::from("/var/run/docker.sock");
    assert!(matches!(
        container_spec(&p),
        Err(SpecError::DockerSocket(_))
    ));
    let mut p = plan(&l);
    p.secrets_dir = Some(PathBuf::from("relative"));
    assert!(matches!(container_spec(&p), Err(SpecError::NotAbsolute(_))));
}

// @proves container-host.environment
#[test]
fn no_credential_or_token_in_the_spec() {
    let l = labels();
    let v = container_spec(&plan(&l)).unwrap();
    // The environment names where things are, never a credential or a token itself.
    let names: Vec<&str> = v["Env"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|e| e.split_once('=').map(|(k, _)| k))
        .collect();
    assert_eq!(
        names,
        ["ZUIS_NODE_URL", "ZUIS_TOKEN_FILE", "ZUIS_BOT", "ZUIS_HOME"]
    );
    let text = v.to_string();
    for word in [
        "CLAUDE_CODE_OAUTH_TOKEN",
        "XAI_API_KEY",
        "SECRET",
        "PASSWORD",
    ] {
        assert!(!text.contains(word), "{word}");
    }
}

#[test]
fn runtime_name_is_passed_as_given() {
    let l = labels();
    let mut p = plan(&l);
    p.docker_runtime = Some("runsc");
    assert_eq!(
        container_spec(&p).unwrap()["HostConfig"]["Runtime"],
        "runsc"
    );
    assert!(
        container_spec(&plan(&l)).unwrap()["HostConfig"]
            .get("Runtime")
            .is_none()
    );
}

// @proves container-host.modes
#[test]
fn mount_modes_are_private_only_when_the_user_is_certainly_ours() {
    use UserNamespace::*;
    assert_eq!(
        (
            mount_modes(None, Some(1000), 1000).dir,
            mount_modes(None, Some(1000), 1000).file
        ),
        (0o700, 0o600)
    );
    for (ns, uid, me) in [
        (None, Some(1001), 1000),
        (None, Option::<u32>::None, 1000),
        (UsernsRemap, Some(1000), 1000),
        (Rootless, Some(1000), 1000),
    ] {
        let m = mount_modes(ns, uid, me);
        assert_eq!((m.dir, m.file), (0o755, 0o644), "{ns:?} {uid:?}");
    }
}
