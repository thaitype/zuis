//! Moving the files of 0.5 into `ZUIS_HOME` (@ref SERVER-10). Everything is under a
//! temporary directory; no real directory of the user is read.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use zuis_server::migrate::{MoveError, Moves, move_files, move_with};

struct Fixture {
    _root: tempfile::TempDir,
    moves: Moves,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("dir");
    let at = |p: &str| root.path().join(p);
    let moves = Moves {
        old_config: at("config/zuis"),
        old_state: at("state/zuis"),
        config: at("home/node/config"),
        state: at("home/node/state"),
    };
    Fixture { _root: root, moves }
}

fn write(path: &Path, text: &str, mode: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, text).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

/// Every file of 0.5 that moves, with what is in it.
const CONFIG_FILES: [&str; 1] = ["config.toml"];
const STATE_FILES: [&str; 6] = [
    "zuis.db",
    "zuis.db-wal",
    "zuis.db-shm",
    "herdr.log",
    "token-key",
    "oidc-jwks.json",
];

fn old_install(m: &Moves) {
    for name in CONFIG_FILES {
        write(&m.old_config.join(name), &format!("old {name}"), 0o600);
    }
    write(&m.old_config.join("client"), "old client", 0o600);
    for name in STATE_FILES {
        write(&m.old_state.join(name), &format!("old {name}"), 0o600);
    }
    write(&m.old_state.join("zuisd.lock"), "", 0o600);
}

fn move_it(m: &Moves) -> Result<Vec<String>, MoveError> {
    let mut said = Vec::new();
    move_files(m, &mut |line| said.push(line)).map(|()| said)
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[test]
fn t22_with_nothing_to_move_nothing_is_made() {
    let f = fixture();
    let said = move_it(&f.moves).expect("moves");
    assert!(said.is_empty(), "{said:?}");
    assert!(!f.moves.config.exists() && !f.moves.state.exists());
    assert!(!f.moves.config.parent().expect("node").exists());
}

#[test]
fn t22_all_the_files_are_moved_with_their_content_and_mode_and_the_old_folders_go() {
    let f = fixture();
    old_install(&f.moves);
    let said = move_it(&f.moves).expect("moves");
    for name in CONFIG_FILES {
        let new = f.moves.config.join(name);
        assert_eq!(
            fs::read_to_string(&new).expect("file"),
            format!("old {name}")
        );
        assert_eq!(fs::metadata(&new).expect("meta").mode() & 0o777, 0o600);
        assert!(
            said.iter().any(|l| l.contains(&new.display().to_string())),
            "{said:?}"
        );
    }
    // The client file of 0.5 was beside the config; now it is with the state.
    let client = f.moves.state.join("client");
    assert_eq!(fs::read_to_string(&client).expect("client"), "old client");
    assert_eq!(fs::metadata(&client).expect("meta").mode() & 0o777, 0o600);
    assert!(!f.moves.config.join("client").exists());
    for name in STATE_FILES {
        let new = f.moves.state.join(name);
        assert_eq!(
            fs::read_to_string(&new).expect("file"),
            format!("old {name}")
        );
        assert!(
            said.iter().any(|l| l.contains(&new.display().to_string())),
            "{said:?}"
        );
    }
    assert_eq!(
        said.len(),
        CONFIG_FILES.len() + STATE_FILES.len() + 1,
        "one line each: {said:?}"
    );
    // The directories made for them are closed to others.
    for dir in [&f.moves.config, &f.moves.state] {
        assert_eq!(fs::metadata(dir).expect("meta").mode() & 0o777, 0o700);
    }
    // The lock is not moved: it is only the lock. Both old folders are gone.
    assert!(!f.moves.state.join("zuisd.lock").exists());
    assert!(
        !f.moves.old_config.exists(),
        "empty old config folder removed"
    );
    assert!(
        !f.moves.old_state.exists(),
        "empty old state folder removed"
    );
}

#[test]
fn t22_a_second_start_has_nothing_to_move() {
    let f = fixture();
    old_install(&f.moves);
    move_it(&f.moves).expect("first");
    assert!(move_it(&f.moves).expect("second").is_empty());
}

#[test]
fn t22_a_file_in_both_places_stops_it_and_nothing_is_overwritten_or_moved() {
    let f = fixture();
    old_install(&f.moves);
    write(&f.moves.state.join("token-key"), "new key", 0o600);
    let error = move_it(&f.moves).expect_err("both");
    let said = error.to_string();
    let (old, new) = (
        f.moves.old_state.join("token-key"),
        f.moves.state.join("token-key"),
    );
    assert!(
        said.contains(&old.display().to_string()) && said.contains(&new.display().to_string()),
        "names both paths: {said}"
    );
    assert_eq!(fs::read_to_string(&new).expect("new"), "new key");
    assert_eq!(fs::read_to_string(&old).expect("old"), "old token-key");
    // Not one of the others was moved either.
    assert_eq!(names(&f.moves.state), ["token-key"]);
    assert!(!f.moves.config.exists());
    assert!(f.moves.old_config.join("config.toml").exists());
    assert!(f.moves.old_config.join("client").exists());
}

#[test]
fn t22_a_link_in_the_new_place_counts_as_a_file_there() {
    let f = fixture();
    old_install(&f.moves);
    fs::create_dir_all(&f.moves.state).expect("dir");
    symlink("/nonexistent", f.moves.state.join("herdr.log")).expect("link");
    assert!(matches!(move_it(&f.moves), Err(MoveError::Both { .. })));
    assert!(f.moves.old_state.join("herdr.log").exists());
}

#[test]
fn t22_the_lock_held_by_a_zuisd_of_0_5_stops_it_and_nothing_is_moved() {
    let f = fixture();
    old_install(&f.moves);
    // What a running 0.5 zuisd does: an exclusive lock on this file.
    let lock = File::options()
        .write(true)
        .open(f.moves.old_state.join("zuisd.lock"))
        .expect("lock");
    lock.try_lock().expect("held");
    let error = move_it(&f.moves).expect_err("running");
    assert!(matches!(error, MoveError::Running(_)), "{error}");
    assert!(error.to_string().contains("zuisd.lock"), "{error}");
    assert!(!f.moves.config.exists() && !f.moves.state.exists());
    assert!(f.moves.old_state.join("zuis.db").exists());
    assert!(f.moves.old_config.join("client").exists());
    // Once it has stopped, the move goes through.
    drop(lock);
    move_it(&f.moves).expect("moves");
    assert!(f.moves.state.join("zuis.db").exists());
}

fn crosses(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::CrossesDevices.into())
}

#[test]
fn t22_across_file_systems_it_copies_syncs_and_removes_the_old_file() {
    let f = fixture();
    old_install(&f.moves);
    write(
        &f.moves.old_state.join("zuis.db"),
        &"x".repeat(300_000),
        0o640,
    );
    let mut said = Vec::new();
    move_with(&f.moves, &mut |l| said.push(l), &crosses).expect("moves");
    let db = f.moves.state.join("zuis.db");
    assert_eq!(fs::metadata(&db).expect("meta").len(), 300_000);
    assert_eq!(
        fs::metadata(&db).expect("meta").mode() & 0o777,
        0o640,
        "mode kept"
    );
    assert_eq!(
        fs::read_to_string(f.moves.state.join("client")).expect("client"),
        "old client"
    );
    assert!(!f.moves.old_state.exists() && !f.moves.old_config.exists());
    assert!(
        names(&f.moves.state)
            .iter()
            .all(|n| !n.ends_with(".moving")),
        "no temporary file is left"
    );
    assert_eq!(said.len(), CONFIG_FILES.len() + STATE_FILES.len() + 1);
}

#[test]
fn t22_a_failed_copy_leaves_the_old_file_whole() {
    let f = fixture();
    old_install(&f.moves);
    // The new directory cannot be written: the copy fails after the rename did.
    fs::create_dir_all(&f.moves.config).expect("dir");
    fs::set_permissions(&f.moves.config, fs::Permissions::from_mode(0o500)).expect("mode");
    if File::create(f.moves.config.join("probe")).is_ok() {
        return; // running as a user that may write anywhere
    }
    let mut said = Vec::new();
    let error = move_with(&f.moves, &mut |l| said.push(l), &crosses).expect_err("fails");
    assert!(matches!(error, MoveError::Io { .. }), "{error}");
    assert_eq!(
        fs::read_to_string(f.moves.old_config.join("config.toml")).expect("old"),
        "old config.toml"
    );
    fs::set_permissions(&f.moves.config, fs::Permissions::from_mode(0o700)).expect("mode");
}

/// A directory that is on another file system than the target directory, if
/// there is one: a tmpfs against the disk. Says so when there is not.
fn other_file_system(like: &Path) -> Option<PathBuf> {
    let shm = Path::new("/dev/shm");
    let same = fs::metadata(shm).ok()?.dev() == fs::metadata(like).ok()?.dev();
    (!same && shm.is_dir()).then(|| shm.to_owned())
}

#[test]
fn t22_across_real_file_systems_the_move_is_a_copy() {
    let disk = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("disk");
    let Some(shm) = other_file_system(disk.path()) else {
        eprintln!("skipped: no second file system here; the injected rename covers it");
        return;
    };
    let tmpfs = tempfile::tempdir_in(shm).expect("tmpfs");
    let moves = Moves {
        old_config: tmpfs.path().join("config/zuis"),
        old_state: tmpfs.path().join("state/zuis"),
        config: disk.path().join("node/config"),
        state: disk.path().join("node/state"),
    };
    old_install(&moves);
    // The plain rename really is refused between them.
    let probe = moves.old_state.join("herdr.log");
    fs::create_dir_all(&moves.state).expect("dir");
    let refused = fs::rename(&probe, moves.state.join("probe")).expect_err("crosses");
    assert_eq!(refused.kind(), io::ErrorKind::CrossesDevices);

    let said = move_it(&moves).expect("moves");
    assert_eq!(
        said.len(),
        CONFIG_FILES.len() + STATE_FILES.len() + 1,
        "{said:?}"
    );
    assert_eq!(
        fs::read_to_string(moves.state.join("zuis.db")).expect("db"),
        "old zuis.db"
    );
    assert_eq!(
        fs::read_to_string(moves.state.join("client")).expect("client"),
        "old client"
    );
    assert!(!moves.old_state.exists() && !moves.old_config.exists());
}

#[test]
fn t22_old_hook_logs_go_with_the_folder_and_anything_else_in_it_stays_and_is_said() {
    let f = fixture();
    old_install(&f.moves);
    write(&f.moves.old_state.join("sessions/a.jsonl"), "{}", 0o600);
    write(&f.moves.old_state.join("sessions/b.jsonl"), "{}", 0o600);
    let said = move_it(&f.moves).expect("moves");
    assert!(
        !f.moves.old_state.exists(),
        "hook logs only: the folder empties"
    );
    assert!(said.iter().all(|l| !l.contains("sessions")), "{said:?}");
    assert!(!f.moves.state.join("sessions").exists(), "not moved");

    // Something else in sessions/: it stays, with its folder, and a line says so.
    let f = fixture();
    old_install(&f.moves);
    write(&f.moves.old_state.join("sessions/a.jsonl"), "{}", 0o600);
    write(&f.moves.old_state.join("sessions/notes.txt"), "mine", 0o600);
    write(
        &f.moves.old_state.join("sessions/c.jsonl.bak"),
        "mine",
        0o600,
    );
    let said = move_it(&f.moves).expect("moves");
    assert_eq!(
        names(&f.moves.old_state.join("sessions")),
        ["c.jsonl.bak", "notes.txt"]
    );
    let old = f.moves.old_state.display().to_string();
    assert!(
        said.iter()
            .any(|l| l.contains(&old) && l.contains("sessions") && l.contains("stays")),
        "{said:?}"
    );
    assert!(f.moves.old_state.is_dir(), "the old folder is not empty");
    assert!(f.moves.state.join("zuis.db").exists());
}

#[test]
fn t22_something_else_in_an_old_folder_keeps_the_folder() {
    let f = fixture();
    old_install(&f.moves);
    write(&f.moves.old_config.join("other.txt"), "mine", 0o600);
    let said = move_it(&f.moves).expect("moves");
    assert_eq!(names(&f.moves.old_config), ["other.txt"]);
    assert!(!f.moves.old_state.exists());
    let old = f.moves.old_config.display().to_string();
    assert!(
        said.iter()
            .any(|l| l.contains(&old) && l.contains("other.txt")),
        "{said:?}"
    );
    assert_eq!(
        said.iter().filter(|l| l.contains("stays")).count(),
        1,
        "only that one: {said:?}"
    );
}

#[test]
fn t22_bot_homes_beside_the_old_folders_are_never_touched() {
    let f = fixture();
    old_install(&f.moves);
    let bots = f
        .moves
        .old_state
        .parent()
        .expect("parent")
        .join("data/zuis/bots/a");
    write(&bots.join("CLAUDE.md"), "home of a", 0o644);
    move_it(&f.moves).expect("moves");
    assert_eq!(
        fs::read_to_string(bots.join("CLAUDE.md")).expect("home"),
        "home of a"
    );
    assert!(!f.moves.state.parent().expect("node").join("bots").exists());
}
