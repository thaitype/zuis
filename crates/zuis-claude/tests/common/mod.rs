//! Real files in a temporary folder, read through a wrapper that counts what
//! the reader asks of them.

#![allow(dead_code)]

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use tempfile::TempDir;
use zuis_botfiles::DiskFiles;
use zuis_claude::{ClaudeCode, slug};
use zuis_core::files::{BotFiles, Entry, FilesError, Stat};
use zuis_core::terminal::{AgentKind, Where};
use zuis_core::{CoreError, Transcript, Window};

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
    inner: DiskFiles,
    /// The hook logs are counted apart from the transcripts.
    logs: PathBuf,
    counts: Mutex<Counts>,
    /// Written to the file the next time it is read, after its size was said.
    grow: Mutex<Option<(PathBuf, Vec<u8>)>>,
}

impl Counting {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl BotFiles for Counting {
    async fn realpath(&self, path: &Path) -> Result<PathBuf, FilesError> {
        self.inner.realpath(path).await
    }

    async fn stat(&self, path: &Path) -> Result<Stat, FilesError> {
        self.inner.stat(path).await
    }

    async fn list(&self, path: &Path) -> Result<Vec<Entry>, FilesError> {
        self.inner.list(path).await
    }

    async fn read(&self, path: &Path, offset: u64, max: u64) -> Result<Vec<u8>, FilesError> {
        let log = path.starts_with(&self.logs);
        if !log && let Some((file, bytes)) = self.grow.lock().expect("lock").take() {
            let mut file = OpenOptions::new()
                .append(true)
                .open(file)
                .map_err(|e| FilesError::Io(e.to_string()))?;
            file.write_all(&bytes)
                .map_err(|e| FilesError::Io(e.to_string()))?;
        }
        let bytes = self.inner.read(path, offset, max).await?;
        let mut counts = self.counts();
        if log {
            counts.log_reads += 1;
            counts.log_bytes += bytes.len() as u64;
        } else {
            counts.reads += 1;
            counts.bytes += bytes.len() as u64;
            counts.largest = counts.largest.max(bytes.len());
        }
        Ok(bytes)
    }

    async fn clear_hook_log(&self, path: &Path) -> Result<(), FilesError> {
        self.inner.clear_hook_log(path).await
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
            inner: DiskFiles::new([dir.path().to_owned()], logs.clone()),
            logs: logs.clone(),
            counts: Mutex::default(),
            grow: Mutex::default(),
        });
        let log = logs.join(format!("{LABEL}.jsonl"));
        let kind = ClaudeCode::new(logs.clone());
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

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn config(&self) -> &Path {
        &self.config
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
            files: &*self.files,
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
            .clear(&*self.files, LABEL)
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
        store
            .hook_log()
            .expect("hook log")
            .read(&*self.files, LABEL)
            .await
    }
}

/// One record of a person's message.
pub fn user(text: &str) -> String {
    let record = serde_json::json!({ "type": "user", "message": { "content": text } });
    format!("{record}\n")
}
