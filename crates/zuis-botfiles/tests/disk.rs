//! What a bot may reach on a disk, and what it may not.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use zuis_botfiles::DiskFiles;
use zuis_core::files::{BotFiles, FileType, FilesError, MAX_READ};

struct Disk {
    dir: TempDir,
    files: DiskFiles,
}

impl Disk {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().canonicalize().expect("root");
        for folder in ["bot", "config", "logs", "outside"] {
            fs::create_dir(root.join(folder)).expect("folder");
        }
        let files = DiskFiles::new([root.join("bot"), root.join("config")], root.join("logs"));
        Self { dir, files }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().canonicalize().expect("root").join(path)
    }

    fn put(&self, path: &str, bytes: &[u8]) -> PathBuf {
        let path = self.at(path);
        fs::write(&path, bytes).expect("write");
        path
    }
}

#[tokio::test]
async fn it_reads_a_part_of_a_file() {
    let d = Disk::new();
    let path = d.put("bot/a.txt", b"0123456789");
    assert_eq!(d.files.read(&path, 2, 4).await.unwrap(), b"2345");
    assert_eq!(d.files.read(&path, 8, 100).await.unwrap(), b"89");
    assert_eq!(d.files.read(&path, 10, 5).await.unwrap(), b"");
    assert_eq!(d.files.read(&path, 99, 5).await.unwrap(), b"");
}

#[tokio::test]
async fn it_refuses_to_read_more_than_the_cap_at_once() {
    let d = Disk::new();
    let path = d.put("bot/a.txt", b"x");
    let err = d.files.read(&path, 0, MAX_READ + 1).await.unwrap_err();
    assert!(matches!(err, FilesError::TooLarge { .. }), "{err:?}");
    // At the cap it is allowed, and a small file allocates what it has.
    assert_eq!(d.files.read(&path, 0, MAX_READ).await.unwrap(), b"x");
}

#[tokio::test]
async fn a_missing_file_is_not_found_and_not_an_io_error() {
    let d = Disk::new();
    let missing = d.at("bot/none");
    assert_eq!(
        d.files.stat(&missing).await.unwrap_err(),
        FilesError::NotFound
    );
    assert_eq!(
        d.files.read(&missing, 0, 1).await.unwrap_err(),
        FilesError::NotFound
    );
    assert_eq!(
        d.files.list(&missing).await.unwrap_err(),
        FilesError::NotFound
    );
}

#[tokio::test]
async fn a_path_outside_the_roots_is_denied_for_every_call() {
    let d = Disk::new();
    let secret = d.put("outside/secret", b"s");
    for path in [
        secret.clone(),
        d.at("bot/../outside/secret"),
        PathBuf::from("/etc/passwd"),
    ] {
        assert!(
            matches!(d.files.read(&path, 0, 1).await, Err(FilesError::Denied(_))),
            "{path:?}"
        );
        assert!(
            matches!(d.files.stat(&path).await, Err(FilesError::Denied(_))),
            "{path:?}"
        );
        assert!(
            matches!(d.files.realpath(&path).await, Err(FilesError::Denied(_))),
            "{path:?}"
        );
    }
    assert!(matches!(
        d.files.list(&d.at("outside")).await,
        Err(FilesError::Denied(_))
    ));
    assert!(matches!(
        d.files.read(Path::new("bot/a"), 0, 1).await,
        Err(FilesError::Denied(_))
    ));
}

#[tokio::test]
async fn a_link_that_leads_out_is_refused_and_a_link_that_stays_is_followed() {
    let d = Disk::new();
    let secret = d.put("outside/secret", b"s");
    symlink(&secret, d.at("bot/out")).expect("link");
    symlink(d.at("outside"), d.at("bot/outdir")).expect("link");
    let inside = d.put("bot/in.txt", b"in");
    symlink(&inside, d.at("bot/alias")).expect("link");

    assert!(matches!(
        d.files.read(&d.at("bot/out"), 0, 1).await,
        Err(FilesError::Denied(_))
    ));
    assert!(matches!(
        d.files.read(&d.at("bot/outdir/secret"), 0, 1).await,
        Err(FilesError::Denied(_))
    ));
    assert!(matches!(
        d.files.list(&d.at("bot/outdir")).await,
        Err(FilesError::Denied(_))
    ));
    assert_eq!(d.files.read(&d.at("bot/alias"), 0, 9).await.unwrap(), b"in");
    assert_eq!(d.files.realpath(&d.at("bot/alias")).await.unwrap(), inside);
}

#[tokio::test]
async fn stat_answers_for_a_link_itself_even_when_it_leads_out() {
    let d = Disk::new();
    symlink(d.put("outside/secret", b"s"), d.at("bot/out")).expect("link");
    let stat = d.files.stat(&d.at("bot/out")).await.unwrap();
    assert_eq!(stat.kind, FileType::Link);
    // A dangling one too.
    symlink(d.at("bot/none"), d.at("bot/dangling")).expect("link");
    assert_eq!(
        d.files.stat(&d.at("bot/dangling")).await.unwrap().kind,
        FileType::Link
    );
}

#[tokio::test]
async fn stat_and_list_tell_the_kind_the_size_and_the_time() {
    let d = Disk::new();
    let file = d.put("bot/f", b"abc");
    fs::create_dir(d.at("bot/sub")).expect("sub");
    let stat = d.files.stat(&file).await.unwrap();
    assert_eq!((stat.kind, stat.size), (FileType::File, 3));
    assert_eq!(
        stat.modified,
        fs::metadata(&file).unwrap().modified().unwrap()
    );
    assert_eq!(
        d.files.stat(&d.at("bot/sub")).await.unwrap().kind,
        FileType::Folder
    );

    let mut entries = d.files.list(&d.at("bot")).await.unwrap();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = entries
        .iter()
        .map(|e| (e.name.as_str(), e.stat.kind))
        .collect();
    assert_eq!(names, [("f", FileType::File), ("sub", FileType::Folder)]);
}

#[tokio::test]
async fn a_pipe_is_not_opened() {
    let d = Disk::new();
    let pipe = d.at("bot/pipe");
    let c = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    // It must answer at once, with an error, and not wait for a writer.
    let read = tokio::time::timeout(std::time::Duration::from_secs(2), d.files.read(&pipe, 0, 1))
        .await
        .expect("it did not wait");
    assert!(matches!(read, Err(FilesError::Io(_))), "{read:?}");
}

#[tokio::test]
async fn the_hook_log_is_emptied_in_a_folder_of_0700_as_a_file_of_0600() {
    let d = Disk::new();
    let log = d.at("logs/label.jsonl");
    fs::write(&log, "old\n").unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
    fs::set_permissions(d.at("logs"), fs::Permissions::from_mode(0o755)).unwrap();
    d.files.clear_hook_log(&log).await.unwrap();
    assert_eq!(fs::read(&log).unwrap(), b"");
    assert_eq!(fs::metadata(&log).unwrap().mode() & 0o777, 0o600);
    // A folder that was not made by us is not changed, only one that is made.
    let fresh = DiskFiles::new([], d.at("logs/new"));
    fresh
        .clear_hook_log(&d.at("logs/new/x.jsonl"))
        .await
        .unwrap();
    assert_eq!(
        fs::metadata(d.at("logs/new")).unwrap().mode() & 0o777,
        0o700
    );
}

#[tokio::test]
async fn only_a_file_in_the_folder_of_the_hook_logs_is_emptied() {
    let d = Disk::new();
    let mine = d.put("bot/keep", b"keep");
    for path in [
        mine.clone(),
        d.at("logs/../bot/keep"),
        d.at("logs/sub/x"),
        d.at("outside/x"),
    ] {
        assert!(
            matches!(
                d.files.clear_hook_log(&path).await,
                Err(FilesError::Denied(_))
            ),
            "{path:?}"
        );
    }
    assert_eq!(fs::read(&mine).unwrap(), b"keep");
    // A link in the folder is not followed: the file it names stays.
    symlink(&mine, d.at("logs/link")).unwrap();
    assert!(d.files.clear_hook_log(&d.at("logs/link")).await.is_err());
    assert_eq!(fs::read(&mine).unwrap(), b"keep");
}

#[tokio::test]
async fn a_local_path_is_given_only_for_what_may_be_reached() {
    let d = Disk::new();
    let inside = d.put("bot/db.sqlite", b"x");
    assert_eq!(d.files.local_path(&inside), Some(inside));
    assert_eq!(d.files.local_path(&d.at("outside/x")), None);
    symlink(d.put("outside/s", b"s"), d.at("bot/out")).unwrap();
    assert_eq!(d.files.local_path(&d.at("bot/out")), None);
}
