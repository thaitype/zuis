//! A session file that is there and cannot be read is told apart from one that
//! was never written.

use std::path::PathBuf;

use zuis_botfiles::DiskFiles;
use zuis_claude::{ClaudeCode, slug};
use zuis_core::terminal::{AgentKind, Where};
use zuis_core::{ErrorCode, Window};

#[test]
fn a_missing_file_has_no_turns_and_an_unreadable_one_is_an_error() {
    let dir = tempfile::tempdir().expect("dir");
    let home = dir.path().join("home");
    let config: PathBuf = dir.path().join("claude");
    std::fs::create_dir_all(&home).expect("home");
    let home = home.canonicalize().expect("home");
    let project = config
        .join("projects")
        .join(slug(home.to_str().expect("utf8")).expect("slug"));
    std::fs::create_dir_all(&project).expect("project");
    let kind = ClaudeCode::new(dir.path().join("logs"));
    let store = kind.sessions().expect("sessions");
    let disk = DiskFiles::new([dir.path().to_owned()], dir.path().join("logs"));
    let at = Where {
        config_dir: Some(&config),
        home: &home,
        files: &disk,
    };
    let id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let read = || {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(store.transcript(at, id, Window::default()))
    };

    assert_eq!(read().expect("nothing yet").total, 0);
    // In the file's place, something that is not one.
    std::fs::create_dir(project.join(format!("{id}.jsonl"))).expect("dir");
    let refused = read().expect_err("unreadable");
    assert_eq!(refused.code, ErrorCode::TranscriptUnreadable);
}
