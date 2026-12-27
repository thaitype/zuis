//! Every look the Claude Code store takes at a bot goes through the files it is
//! given (@ref CORE-13 `BotFiles`), and files that cannot be reached are an error and
//! not an empty answer.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zuis_botfiles::DiskFiles;
use zuis_claude::{ClaudeCode, slug};
use zuis_core::terminal::{AgentKind, Where};
use zuis_core::{BotFiles, Entry, ErrorCode, FilesError, Stat, Window};

const VIRTUAL: &str = "/zuis-virtual";
const ID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

/// Files whose paths are made up: `/zuis-virtual/x` is `x` under the real
/// folder, so a read that skips these files finds nothing. It counts the calls
/// it is given, by name.
struct Virtual {
    real: PathBuf,
    inner: DiskFiles,
    calls: Mutex<Vec<&'static str>>,
}

impl Virtual {
    fn new(real: &Path) -> Self {
        let real = real.canonicalize().expect("real");
        Self {
            inner: DiskFiles::new([real.clone()], real.join("logs")),
            real,
            calls: Mutex::default(),
        }
    }

    fn on_disk(&self, path: &Path) -> Result<PathBuf, FilesError> {
        let rest = path
            .strip_prefix(VIRTUAL)
            .map_err(|_| FilesError::Denied(path.display().to_string()))?;
        Ok(self.real.join(rest))
    }

    fn made_up(&self, path: &Path) -> PathBuf {
        Path::new(VIRTUAL).join(path.strip_prefix(&self.real).unwrap_or(path))
    }

    fn called(&self, name: &'static str) {
        self.calls.lock().expect("calls").push(name);
    }

    fn count(&self, name: &str) -> usize {
        self.calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|c| **c == name)
            .count()
    }
}

#[async_trait::async_trait]
impl BotFiles for Virtual {
    async fn realpath(&self, p: &Path) -> Result<PathBuf, FilesError> {
        self.called("realpath");
        Ok(self.made_up(&self.inner.realpath(&self.on_disk(p)?).await?))
    }
    async fn stat(&self, p: &Path) -> Result<Stat, FilesError> {
        self.called("stat");
        self.inner.stat(&self.on_disk(p)?).await
    }
    async fn list(&self, p: &Path) -> Result<Vec<Entry>, FilesError> {
        self.called("list");
        self.inner.list(&self.on_disk(p)?).await
    }
    async fn read(&self, p: &Path, o: u64, m: u64) -> Result<Vec<u8>, FilesError> {
        self.called("read");
        self.inner.read(&self.on_disk(p)?, o, m).await
    }
    async fn clear_hook_log(&self, p: &Path) -> Result<(), FilesError> {
        self.called("clear_hook_log");
        self.inner.clear_hook_log(&self.on_disk(p)?).await
    }
}

/// Files that cannot be reached, as when a runner is not connected.
struct Unreachable;

#[async_trait::async_trait]
impl BotFiles for Unreachable {
    async fn realpath(&self, _: &Path) -> Result<PathBuf, FilesError> {
        Err(FilesError::Unavailable("down".into()))
    }
    async fn stat(&self, _: &Path) -> Result<Stat, FilesError> {
        Err(FilesError::Unavailable("down".into()))
    }
    async fn list(&self, _: &Path) -> Result<Vec<Entry>, FilesError> {
        Err(FilesError::Unavailable("down".into()))
    }
    async fn read(&self, _: &Path, _: u64, _: u64) -> Result<Vec<u8>, FilesError> {
        Err(FilesError::Unavailable("down".into()))
    }
    async fn clear_hook_log(&self, _: &Path) -> Result<(), FilesError> {
        Err(FilesError::Unavailable("down".into()))
    }
}

fn line(text: &str) -> String {
    let record = serde_json::json!({ "type": "user", "message": { "content": text } });
    format!("{record}\n")
}

#[tokio::test]
async fn every_call_of_the_claude_store_goes_through_the_files() {
    let dir = tempfile::tempdir().expect("dir");
    let files = Virtual::new(dir.path());
    let home = Path::new(VIRTUAL).join("home");
    let config = Path::new(VIRTUAL).join("claude");
    assert!(!home.exists(), "the paths are made up");
    let project = files
        .real
        .join("claude/projects")
        .join(slug(home.to_str().expect("utf8")).expect("slug"));
    std::fs::create_dir_all(&project).expect("project");
    std::fs::create_dir_all(files.real.join("home")).expect("home");
    std::fs::write(project.join(format!("{ID}.jsonl")), line("a question")).expect("write");
    let at = Where {
        config_dir: Some(&config),
        home: &home,
        files: &files,
    };
    let kind = ClaudeCode::new();
    let store = kind.sessions().expect("sessions");
    assert!(store.exists(at, ID).await);
    let listed: Vec<_> = store.list(at).await.into_iter().map(|s| s.id).collect();
    assert_eq!(listed, [ID]);
    let read = store
        .transcript(at, ID, Window::default())
        .await
        .expect("read");
    assert_eq!(read.total, 1);
    assert!(store.stamp(at, ID).await.is_some());
    // The hook log too: the path is the one the runtime names.
    let log = Path::new(VIRTUAL).join("logs/zuis-bot-1.jsonl");
    let hook = store.hook_log().expect("hook log");
    hook.clear(&files, &log).await.expect("clear");
    assert_eq!(hook.read(&files, &log).await.as_deref(), Some(""));
    // The home is given resolved: the agent asks for its realpath once.
    for call in ["stat", "list", "read", "clear_hook_log"] {
        assert!(files.count(call) > 0, "no {call} went through the files");
    }
}

#[tokio::test]
async fn a_transcript_that_cannot_be_reached_is_an_error_and_not_an_empty_one() {
    let home = Path::new(VIRTUAL).join("home");
    let config = Path::new(VIRTUAL).join("claude");
    let at = Where {
        config_dir: Some(&config),
        home: &home,
        files: &Unreachable,
    };
    let kind = ClaudeCode::new();
    let store = kind.sessions().expect("sessions");
    let error = store
        .transcript(at, ID, Window::default())
        .await
        .expect_err("unreachable");
    assert_eq!(error.code, ErrorCode::TranscriptUnreadable);
    assert!(!store.exists(at, ID).await);
    assert!(store.list(at).await.is_empty());
}
