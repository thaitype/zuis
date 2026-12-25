//! The two secrets zuisd keeps on disk outside the database (SERVER-3,
//! SERVER-5): the signing key and the client file.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::crypto::{hex, random};

pub const KEY_FILE: &str = "token-key";
const KEY_LEN: usize = 32;

fn io_error(path: &Path, source: io::Error) -> FileError {
    FileError(format!("{}: {source}", path.display()))
}

#[derive(Debug)]
pub struct FileError(pub String);

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FileError {}

/// The signing key in `state`: 32 random bytes, made at the first start and
/// kept. A file that is a link, or is not 32 bytes, is refused rather than
/// replaced, since replacing it would end every token.
pub fn signing_key(state: &Path) -> Result<Vec<u8>, FileError> {
    let path = state.join(KEY_FILE);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            Err(FileError(format!("{}: not a plain file", path.display())))
        }
        Ok(_) => {
            let mut key = Vec::new();
            File::open(&path)
                .and_then(|mut f| f.read_to_end(&mut key))
                .map_err(|e| io_error(&path, e))?;
            if key.len() != KEY_LEN {
                return Err(FileError(format!(
                    "{}: holds {} bytes, not {KEY_LEN}; remove it to end every token and make a new one",
                    path.display(),
                    key.len()
                )));
            }
            Ok(key)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = random(KEY_LEN).map_err(|e| io_error(&path, e))?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .map_err(|e| io_error(&path, e))?;
            file.write_all(&key)
                .and_then(|()| file.sync_all())
                .map_err(|e| io_error(&path, e))?;
            Ok(key)
        }
        Err(e) => Err(io_error(&path, e)),
    }
}

/// Where the client file is, under the config home.
pub fn client_file(config_home: &Path) -> PathBuf {
    config_home.join("zuis/client")
}

/// Whether the client file is there. A link counts as there: it is refused
/// when written.
pub fn client_file_exists(config_home: &Path) -> Result<bool, FileError> {
    let path = client_file(config_home);
    match fs::symlink_metadata(&path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_error(&path, e)),
    }
}

/// Makes sure `dir` is ours and closed to others. A new one is made with mode
/// 0700. One of ours that is too open is tightened, and `said` is told once.
/// A link, or a directory of another user, is refused.
fn private_dir(dir: &Path, said: &mut Vec<String>) -> Result<(), FileError> {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| io_error(dir, e))?;
            // The parents of a new directory follow the umask; this one is closed.
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                .map_err(|e| io_error(dir, e))
        }
        Err(e) => Err(io_error(dir, e)),
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(FileError(format!("{}: is a link", dir.display())))
        }
        Ok(meta) if !meta.is_dir() => {
            Err(FileError(format!("{}: is not a directory", dir.display())))
        }
        Ok(meta) if meta.uid() != rustix::process::geteuid().as_raw() => Err(FileError(format!(
            "{}: belongs to another user",
            dir.display()
        ))),
        Ok(meta) => {
            if meta.mode() & 0o077 != 0 {
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                    .map_err(|e| io_error(dir, e))?;
                said.push(format!(
                    "{} was open to others (mode {:03o}); it is now 700",
                    dir.display(),
                    meta.mode() & 0o777
                ));
            }
            Ok(())
        }
    }
}

/// Writes the client file: a temporary file made with `O_EXCL` and mode 0600,
/// then a rename. Returns what to tell the user. Refuses a file that is a link.
pub fn write_client_file(
    config_home: &Path,
    id: &str,
    secret: &str,
) -> Result<Vec<String>, FileError> {
    let path = client_file(config_home);
    let dir = path.parent().unwrap_or(config_home);
    let mut said = Vec::new();
    private_dir(dir, &mut said)?;
    if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(FileError(format!("{}: is a link", path.display())));
    }
    let suffix = hex(&random(8).map_err(|e| io_error(&path, e))?);
    let temp = dir.join(format!("client.{suffix}.tmp"));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(format!("client_id={id}\nclient_secret={secret}\n").as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, &path)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&temp);
        return Err(io_error(&path, e));
    }
    Ok(said)
}

/// A secret from a file: the first line, without its line end. A file that is
/// a link, that is not a plain file, or that others can read is refused.
pub fn read_secret_file(path: &Path) -> Result<String, FileError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
    if !meta.file_type().is_file() {
        return Err(FileError(format!(
            "{}: not a plain file (a link is refused)",
            path.display()
        )));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(FileError(format!(
            "{}: others can read it; make it mode 0600",
            path.display()
        )));
    }
    let text = fs::read_to_string(path).map_err(|e| io_error(path, e))?;
    let secret = text.lines().next().unwrap_or_default().trim_end();
    if secret.is_empty() {
        return Err(FileError(format!("{}: it is empty", path.display())));
    }
    Ok(secret.to_owned())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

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
        let dir = home.path().join("zuis");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let said = write_client_file(home.path(), "local", "s").unwrap();
        assert_eq!(said.len(), 1);
        assert!(
            said[0].contains("755") && said[0].contains("700"),
            "{said:?}"
        );
        assert_eq!(mode(&dir), 0o700);
        assert!(
            write_client_file(home.path(), "local", "s")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_link_is_refused_as_the_file_and_as_the_directory() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("zuis");
        fs::create_dir(&dir).unwrap();
        let target = home.path().join("target");
        fs::write(&target, "keep").unwrap();
        symlink(&target, dir.join("client")).unwrap();
        let e = write_client_file(home.path(), "local", "s").unwrap_err();
        assert!(e.0.contains("is a link"), "{e}");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "keep",
            "nothing written through it"
        );
        assert!(
            client_file_exists(home.path()).unwrap(),
            "a link counts as there"
        );

        let other = tempfile::tempdir().unwrap();
        let real = other.path().join("real");
        fs::create_dir(&real).unwrap();
        symlink(&real, other.path().join("zuis")).unwrap();
        let e = write_client_file(other.path(), "local", "s").unwrap_err();
        assert!(e.0.contains("is a link"), "{e}");
        assert!(fs::read_dir(&real).unwrap().next().is_none());
    }

    #[test]
    fn a_directory_of_another_user_is_refused() {
        // `/` is the only directory every test machine has that root owns; the
        // test is a no-op when it runs as root.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let mut said = Vec::new();
        let e = private_dir(Path::new("/"), &mut said).unwrap_err();
        assert!(e.0.contains("another user"), "{e}");
        assert!(said.is_empty());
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
}
