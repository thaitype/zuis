use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use zuis_docker::modes::Modes;
use zuis_docker::{BoxError, Boxes, Secrets, SecretsError};

fn put(path: &Path, text: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(p: &Path) -> u32 {
    fs::symlink_metadata(p).unwrap().mode() & 0o777
}

const PRIVATE: Modes = Modes {
    dir: 0o700,
    file: 0o600,
};
const OPEN: Modes = Modes {
    dir: 0o755,
    file: 0o644,
};

#[test]
fn a_bots_own_file_overrides_the_profiles() {
    let d = tempfile::tempdir().unwrap();
    let s = Secrets::new(d.path().to_owned());
    put(
        &d.path().join("p/claude-oauth-token"),
        "profile-tok\n",
        0o600,
    );
    put(&d.path().join("p/xai-api-key"), "xai-1", 0o600);
    put(
        &d.path().join("bots/alice/claude-oauth-token"),
        " own-tok ",
        0o600,
    );
    let c = s.resolve("p", "alice").unwrap();
    let get = |f: &str| {
        c.iter()
            .find(|c| c.file == f)
            .map(|c| c.value.expose().to_owned())
    };
    assert_eq!(get("claude-oauth-token").as_deref(), Some("own-tok"));
    assert_eq!(get("xai-api-key").as_deref(), Some("xai-1"));
    let other = s.resolve("p", "bob").unwrap();
    assert_eq!(
        other
            .iter()
            .find(|c| c.var == "CLAUDE_CODE_OAUTH_TOKEN")
            .unwrap()
            .value
            .expose(),
        "profile-tok"
    );
}

#[test]
fn empty_and_missing_are_no_credential() {
    let d = tempfile::tempdir().unwrap();
    let s = Secrets::new(d.path().to_owned());
    assert!(s.resolve("p", "a").unwrap().is_empty());
    put(&d.path().join("p/claude-oauth-token"), " \n", 0o600);
    assert!(s.resolve("p", "a").unwrap().is_empty());
}

// @proves credentials.refused-file
#[test]
fn a_file_others_can_read_or_a_link_is_refused_without_the_value() {
    let d = tempfile::tempdir().unwrap();
    let s = Secrets::new(d.path().to_owned());
    put(&d.path().join("p/claude-oauth-token"), "SECRETVALUE", 0o644);
    let e = s.resolve("p", "a").unwrap_err();
    assert!(matches!(e, SecretsError::TooOpen(_)));
    assert!(!format!("{e} {e:?}").contains("SECRETVALUE"));
    fs::remove_file(d.path().join("p/claude-oauth-token")).unwrap();
    put(&d.path().join("elsewhere"), "SECRETVALUE", 0o600);
    symlink(
        d.path().join("elsewhere"),
        d.path().join("p/claude-oauth-token"),
    )
    .unwrap();
    assert!(matches!(
        s.resolve("p", "a").unwrap_err(),
        SecretsError::NotAFile(_)
    ));
}

// @proves credentials.no-climb
#[test]
fn names_cannot_climb_and_bots_is_not_a_profile() {
    let d = tempfile::tempdir().unwrap();
    let s = Secrets::new(d.path().to_owned());
    for bad in ["", "..", "a/b", "."] {
        assert!(s.resolve(bad, "a").is_err(), "{bad}");
        assert!(s.resolve("p", bad).is_err(), "{bad}");
    }
    assert!(s.resolve("bots", "a").is_err());
}

#[test]
fn the_value_is_not_printed() {
    let d = tempfile::tempdir().unwrap();
    let s = Secrets::new(d.path().to_owned());
    put(&d.path().join("p/claude-oauth-token"), "SECRETVALUE", 0o600);
    let c = s.resolve("p", "a").unwrap();
    assert!(!format!("{c:?}").contains("SECRETVALUE"));
}

#[test]
fn prepare_writes_exactly_the_files_with_the_modes() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    let secrets = Secrets::new(d.path().join("secrets-src"));
    put(
        &d.path().join("secrets-src/p/claude-oauth-token"),
        "tok-1",
        0o600,
    );
    let creds = secrets.resolve("p", "alice").unwrap();
    let b = Boxes::new(state.clone());
    let p = b
        .prepare(
            "zuis-test-box-aaaaaaaa",
            "alice",
            "runner-token",
            &creds,
            OPEN,
        )
        .unwrap();
    assert_eq!(mode(&state), 0o700, "node/state stays private");
    assert_eq!(
        fs::read_to_string(p.tokens_dir.join("alice")).unwrap(),
        "runner-token"
    );
    let sec = p.secrets_dir.clone().unwrap();
    assert_eq!(
        fs::read_to_string(sec.join("claude-oauth-token")).unwrap(),
        "tok-1"
    );
    assert_eq!(
        (mode(&p.tokens_dir), mode(&p.tokens_dir.join("alice"))),
        (0o755, 0o644)
    );
    assert_eq!(
        (mode(&sec), mode(&sec.join("claude-oauth-token"))),
        (0o755, 0o644)
    );
    assert_eq!(mode(p.tokens_dir.parent().unwrap()), 0o755);
    // Again, with private modes, a new token, and the credential gone: stale files are gone.
    let p = b
        .prepare(
            "zuis-test-box-aaaaaaaa",
            "alice",
            "runner-token-2",
            &[],
            PRIVATE,
        )
        .unwrap();
    assert!(p.secrets_dir.is_none());
    assert!(!state.join("boxes/zuis-test-box-aaaaaaaa/secrets").exists());
    assert_eq!(
        fs::read_to_string(p.tokens_dir.join("alice")).unwrap(),
        "runner-token-2"
    );
    assert_eq!(
        (mode(&p.tokens_dir), mode(&p.tokens_dir.join("alice"))),
        (0o700, 0o600)
    );
}

#[test]
fn a_stray_file_in_the_folder_is_removed() {
    let d = tempfile::tempdir().unwrap();
    let b = Boxes::new(d.path().join("state"));
    let p = b
        .prepare("zuis-test-box-aaaaaaaa", "alice", "t", &[], PRIVATE)
        .unwrap();
    fs::write(p.tokens_dir.join("other-bot"), "stolen").unwrap();
    b.prepare("zuis-test-box-aaaaaaaa", "alice", "t2", &[], PRIVATE)
        .unwrap();
    let names: Vec<_> = fs::read_dir(&p.tokens_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["alice"]);
}

// @proves bot-bot.own-folders
#[test]
fn two_boxes_never_share_a_folder() {
    let d = tempfile::tempdir().unwrap();
    let b = Boxes::new(d.path().join("state"));
    let a = b
        .prepare("zuis-test-box-aaaaaaaa", "alice", "ta", &[], PRIVATE)
        .unwrap();
    let c = b
        .prepare("zuis-test-box-bbbbbbbb", "bob", "tb", &[], PRIVATE)
        .unwrap();
    assert_ne!(a.tokens_dir, c.tokens_dir);
    assert!(!a.tokens_dir.join("bob").exists() && !c.tokens_dir.join("alice").exists());
}

// @proves bot-bot.own-folders
#[test]
fn remove_takes_only_that_box() {
    let d = tempfile::tempdir().unwrap();
    let b = Boxes::new(d.path().join("state"));
    b.prepare("zuis-test-box-aaaaaaaa", "alice", "ta", &[], PRIVATE)
        .unwrap();
    let keep = b
        .prepare("zuis-test-box-bbbbbbbb", "bob", "tb", &[], PRIVATE)
        .unwrap();
    b.remove("zuis-test-box-aaaaaaaa").unwrap();
    b.remove("zuis-test-box-aaaaaaaa").unwrap();
    assert!(!d.path().join("state/boxes/zuis-test-box-aaaaaaaa").exists());
    assert!(keep.tokens_dir.join("bob").exists());
    assert!(matches!(b.remove(".."), Err(BoxError::BadName(_))));
}

#[test]
fn a_state_folder_others_can_enter_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    fs::create_dir(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o755)).unwrap();
    let e = Boxes::new(state.clone())
        .prepare("zuis-test-box-aaaaaaaa", "a", "t", &[], OPEN)
        .unwrap_err();
    assert!(matches!(e, BoxError::StateNotPrivate { mode: 0o755, .. }));
    assert!(!state.join("boxes").exists());
}
