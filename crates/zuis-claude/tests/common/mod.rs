//! Real files in a temporary folder, read through a wrapper that counts what
//! the reader asks of them.

#![allow(dead_code)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;
use zuis_claude::{ClaudeCode, ClaudeSessions, SessionFiles, slug};
use zuis_core::terminal::{AgentKind, Where};
use zuis_core::{CoreError, Timestamp, Transcript, Window};

/// What one read of a file may ask for at most, as the reader's chunk is.
pub const CHUNK: usize = 1024 * 1024;
pub const ID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
pub const LABEL: &str = "zuis-bot-12345678";

#[derive(Default, Clone, Copy, Debug)]
pub struct Counts {
    pub reads: u64,
    pub bytes: u64,
    pub largest: usize,
    pub log_reads: u64,
    pub log_bytes: u64,
}

struct Counting {
    inner: ClaudeSessions,
    counts: Mutex<Counts>,
    /// Written to the file the next time it is read, after its size was said.
    grow: Mutex<Option<(PathBuf, Vec<u8>)>>,
}

impl Counting {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SessionFiles for Counting {
    fn exists(&self, c: &Path, h: &Path, id: &str) -> bool {
        self.inner.exists(c, h, id)
    }

    fn read(&self, c: &Path, h: &Path, id: &str) -> Option<String> {
        self.inner.read(c, h, id)
    }

    fn present(&self, c: &Path, h: &Path, id: &str) -> bool {
        self.inner.present(c, h, id)
    }

    fn stamp(&self, c: &Path, h: &Path, id: &str) -> Option<(u64, SystemTime)> {
        self.inner.stamp(c, h, id)
    }

    fn head(&self, c: &Path, h: &Path, id: &str) -> Option<String> {
        self.inner.head(c, h, id)
    }

    fn list(&self, c: &Path, h: &Path) -> Vec<(String, Timestamp)> {
        self.inner.list(c, h)
    }

    fn read_at(
        &self,
        c: &Path,
        h: &Path,
        id: &str,
        offset: u64,
        max: usize,
    ) -> io::Result<Vec<u8>> {
        if let Some((path, bytes)) = self.grow.lock().expect("lock").take() {
            let mut file = OpenOptions::new().append(true).open(path)?;
            file.write_all(&bytes)?;
        }
        let bytes = self.inner.read_at(c, h, id, offset, max)?;
        let mut counts = self.counts();
        counts.reads += 1;
        counts.bytes += bytes.len() as u64;
        counts.largest = counts.largest.max(bytes.len());
        Ok(bytes)
    }

    fn log_path(&self, label: &str) -> Option<PathBuf> {
        self.inner.log_path(label)
    }

    fn clear_log(&self, label: &str) -> io::Result<()> {
        self.inner.clear_log(label)
    }

    fn log(&self, label: &str) -> Option<String> {
        self.inner.log(label)
    }

    fn log_stamp(&self, label: &str) -> Option<(u64, SystemTime)> {
        self.inner.log_stamp(label)
    }

    fn log_read_at(&self, label: &str, offset: u64, max: usize) -> io::Result<Vec<u8>> {
        let bytes = self.inner.log_read_at(label, offset, max)?;
        let mut counts = self.counts();
        counts.log_reads += 1;
        counts.log_bytes += bytes.len() as u64;
        Ok(bytes)
    }

    fn remove_log(&self, label: &str) {
        self.inner.remove_log(label);
    }
}

pub struct Transcripts {
    dir: TempDir,
    home: PathBuf,
    config: PathBuf,
    file: PathBuf,
    log: PathBuf,
    files: Arc<Counting>,
    kind: ClaudeCode,
    clock: Mutex<u64>,
}

impl Transcripts {
    pub fn new() -> Self {
        let dir = tempfile::tempdir_in(
            std::env::var_os("TMPDIR").map_or_else(std::env::temp_dir, Into::into),
        )
        .expect("dir");
        let home = dir.path().join("home");
        fs::create_dir_all(&home).expect("home");
        let home = home.canonicalize().expect("home");
        let config = dir.path().join("claude");
        let project = config
            .join("projects")
            .join(slug(home.to_str().expect("utf8")).expect("slug"));
        fs::create_dir_all(&project).expect("project");
        let logs = dir.path().join("logs");
        let files = Arc::new(Counting {
            inner: ClaudeSessions { logs: logs.clone() },
            counts: Mutex::default(),
            grow: Mutex::default(),
        });
        let log = logs.join(format!("{LABEL}.jsonl"));
        let kind = ClaudeCode::with_files(files.clone());
        Self {
            file: project.join(format!("{ID}.jsonl")),
            dir,
            home,
            config,
            log,
            files,
            kind,
            clock: Mutex::new(0),
        }
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// A time that is later than the last one given, whatever the clock of
    /// the file system is.
    fn touch(&self, path: &Path) {
        let mut clock = self.clock.lock().expect("lock");
        *clock += 1;
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + *clock);
        File::options()
            .write(true)
            .open(path)
            .expect("open")
            .set_modified(at)
            .expect("time");
    }

    pub fn transcript_path(&self) -> &Path {
        &self.file
    }

    pub fn write(&self, raw: &str) {
        self.write_bytes(raw.as_bytes());
    }

    pub fn write_bytes(&self, raw: &[u8]) {
        fs::write(&self.file, raw).expect("write");
        self.touch(&self.file);
    }

    pub fn append(&self, raw: &str) {
        self.append_bytes(raw.as_bytes());
    }

    pub fn append_bytes(&self, raw: &[u8]) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.file)
            .expect("open");
        file.write_all(raw).expect("append");
        self.touch(&self.file);
    }

    /// A new file in the old one's place.
    pub fn replace(&self, raw: &str) {
        let other = self.file.with_extension("new");
        fs::write(&other, raw).expect("write");
        fs::rename(&other, &self.file).expect("rename");
        self.touch(&self.file);
    }

    pub fn grow_on_next_read(&self, bytes: Vec<u8>) {
        *self.files.grow.lock().expect("lock") = Some((self.file.clone(), bytes));
    }

    pub async fn read(&self, window: Window) -> Result<Transcript, CoreError> {
        let at = Where {
            config_dir: Some(&self.config),
            home: &self.home,
        };
        self.kind
            .sessions()
            .expect("sessions")
            .transcript(at, ID, window)
            .await
    }

    pub fn counts(&self) -> Counts {
        *self.files.counts()
    }

    pub fn reset(&self) {
        *self.files.counts() = Counts::default();
    }

    pub async fn clear_log(&self) {
        let store = self.kind.sessions().expect("sessions");
        store
            .hook_log()
            .expect("hook log")
            .clear(LABEL)
            .await
            .expect("clear");
    }

    pub fn log_append(&self, text: &str) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .expect("open");
        file.write_all(text.as_bytes()).expect("append");
        self.touch(&self.log);
    }

    pub fn replace_log(&self, text: &str) {
        let other = self.log.with_extension("new");
        fs::write(&other, text).expect("write");
        fs::rename(&other, &self.log).expect("rename");
        self.touch(&self.log);
    }

    pub async fn hook_text(&self) -> Option<String> {
        let store = self.kind.sessions().expect("sessions");
        store.hook_log().expect("hook log").read(LABEL).await
    }
}

/// One record of a person's message.
pub fn user(text: &str) -> String {
    let record = serde_json::json!({ "type": "user", "message": { "content": text } });
    format!("{record}\n")
}
