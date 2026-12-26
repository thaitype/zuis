//! What zuisd itself keeps about one container in its box folder (`node/state/boxes/<box>`):
//! the instruction file of the bot, which the runner needs at the first start, and a marker that
//! the bot was started once. A missing container with the marker is `gone`; without it the bot
//! was never started.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const INSTRUCTION: &str = "instruction-file";
const STARTED: &str = "started";

#[derive(Debug, Clone)]
pub struct BoxState {
    dir: PathBuf,
}

impl BoxState {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let path = self.dir.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
    }

    pub fn set_instruction_file(&self, name: &str) -> std::io::Result<()> {
        self.write(INSTRUCTION, name)
    }

    pub fn instruction_file(&self) -> Option<String> {
        fs::read_to_string(self.dir.join(INSTRUCTION))
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn mark_started(&self) -> std::io::Result<()> {
        self.write(STARTED, "")
    }

    pub fn was_started(&self) -> bool {
        Path::new(&self.dir.join(STARTED)).exists()
    }
}
