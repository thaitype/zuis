use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use zuis_server::auth::files::*;

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_signing_key_is_made_once_with_mode_0600_and_then_kept() {
    let dir = tempfile::tempdir().unwrap();
    let first = signing_key(dir.path()).unwrap();
    assert_eq!(first.len(), 32);
    assert_eq!(mode(&dir.path().join(KEY_FILE)), 0o600);
    assert_eq!(signing_key(dir.path()).unwrap(), first);
}

#[test]
fn a_key_that_is_short_or_a_link_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(KEY_FILE);
    fs::write(&path, b"short").unwrap();
    assert!(signing_key(dir.path()).unwrap_err().0.contains("5 bytes"));
    assert_eq!(fs::read(&path).unwrap(), b"short");
    fs::remove_file(&path).unwrap();
    let target = dir.path().join("elsewhere");
    fs::write(&target, [7u8; 32]).unwrap();
    symlink(&target, &path).unwrap();
    assert!(
        signing_key(dir.path())
            .unwrap_err()
            .0
            .contains("not a plain file")
    );
}

#[test]
fn the_client_file_has_two_lines_and_mode_0600_in_a_0700_directory() {
    let home = tempfile::tempdir().unwrap();
    assert!(!client_file_exists(home.path()).unwrap());
    write_client_file(home.path(), "local", "s3cret").unwrap();
    let file = client_file(home.path());
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "client_id=local\nclient_secret=s3cret\n"
    );
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(file.parent().unwrap()), 0o700);
    assert!(client_file_exists(home.path()).unwrap());
    // A second write replaces it and leaves no temporary file.
    write_client_file(home.path(), "local", "other").unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains("other"));
    let names: Vec<_> = fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["client"]);
}

#[test]
fn a_directory_of_ours_that_is_open_is_tightened_and_said_once() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("state");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    let said = write_client_file(&dir, "local", "s").unwrap();
    assert_eq!(said.len(), 1);
    assert!(
        said[0].contains("755") && said[0].contains("700"),
        "{said:?}"
    );
    assert_eq!(mode(&dir), 0o700);
    assert!(write_client_file(&dir, "local", "s").unwrap().is_empty());
}

#[test]
fn a_link_is_refused_as_the_file_and_as_the_directory() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("state");
    fs::create_dir(&dir).unwrap();
    let target = home.path().join("target");
    fs::write(&target, "keep").unwrap();
    symlink(&target, dir.join("client")).unwrap();
    let e = write_client_file(&dir, "local", "s").unwrap_err();
    assert!(e.0.contains("is a link"), "{e}");
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "keep",
        "nothing written through it"
    );
    assert!(client_file_exists(&dir).unwrap(), "a link counts as there");

    let other = tempfile::tempdir().unwrap();
    let real = other.path().join("real");
    fs::create_dir(&real).unwrap();
    let linked = other.path().join("state");
    symlink(&real, &linked).unwrap();
    let e = write_client_file(&linked, "local", "s").unwrap_err();
    assert!(e.0.contains("is a link"), "{e}");
    assert!(fs::read_dir(&real).unwrap().next().is_none());
}

#[test]
fn t54_a_secret_file_is_read_when_it_is_a_plain_file_that_only_we_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret");
    let write = |text: &str, mode: u32| {
        let _ = fs::remove_file(&path);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    };
    write("s3cret-value\nsecond line\n", 0o600);
    assert_eq!(read_secret_file(&path).unwrap(), "s3cret-value");
    write("s3cret-value\r\n", 0o400);
    assert_eq!(read_secret_file(&path).unwrap(), "s3cret-value");
    // Others can read it, or the group can.
    for mode in [0o644, 0o640, 0o604, 0o660] {
        write("s3cret-value\n", mode);
        let e = read_secret_file(&path).unwrap_err().to_string();
        assert!(e.contains("others can read"), "{mode:o}: {e}");
    }
    // Nothing in it.
    write("\n", 0o600);
    assert!(
        read_secret_file(&path)
            .unwrap_err()
            .to_string()
            .contains("empty")
    );
    // A link, also to a good file; a directory; a file that is not there.
    write("s3cret-value\n", 0o600);
    let link = dir.path().join("link");
    symlink(&path, &link).unwrap();
    assert!(
        read_secret_file(&link)
            .unwrap_err()
            .to_string()
            .contains("not a plain file")
    );
    assert!(read_secret_file(dir.path()).is_err());
    assert!(read_secret_file(&dir.path().join("none")).is_err());
}
