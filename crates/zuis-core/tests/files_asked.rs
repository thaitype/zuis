//! What the agent asks of the files of a bot, and how often (@ref CORE-13 `BotFiles`).

mod support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use support::*;
use zuis_core::terminal::{Host, TerminalAgent, builtin_profiles};
use zuis_core::{BotFiles, BotRegistry, Command, CommandOutput, Core, Entry, FilesError, Stat};

/// The files of the tests, which count what is asked.
#[derive(Default)]
struct Counting {
    inner: Saved,
    realpaths: Mutex<HashMap<PathBuf, usize>>,
}

#[async_trait::async_trait]
impl BotFiles for Counting {
    async fn realpath(&self, path: &Path) -> Result<PathBuf, FilesError> {
        *self
            .realpaths
            .lock()
            .expect("lock")
            .entry(path.to_owned())
            .or_default() += 1;
        self.inner.realpath(path).await
    }
    async fn stat(&self, path: &Path) -> Result<Stat, FilesError> {
        self.inner.stat(path).await
    }
    async fn list(&self, path: &Path) -> Result<Vec<Entry>, FilesError> {
        self.inner.list(path).await
    }
    async fn read(&self, path: &Path, offset: u64, max: u64) -> Result<Vec<u8>, FilesError> {
        self.inner.read(path, offset, max).await
    }
    async fn clear_hook_log(&self, path: &Path) -> Result<(), FilesError> {
        self.inner.clear_hook_log(path).await
    }
}

/// A look at the list of bots, again and again as a screen does, asks for the
/// resolved home of each bot once: a home does not move, and for a bot in a box
/// each ask would be a message to the runner.
#[tokio::test]
async fn a_poll_of_50_ticks_resolves_the_home_of_each_bot_once() {
    let files = Arc::new(Counting::default());
    files
        .inner
        .any
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let mut w = world();
    let kinds = kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let runtimes = w.runtimes(files.clone());
    let agent = TerminalAgent::new(runtimes.clone(), kinds).with_host(Host {
        user_home: "/srv/u".into(),
        env: Vec::new(),
    });
    w.core = Core::new(
        w.registry.clone(),
        runtimes,
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    let bots = ["a", "b", "c", "d", "e"];
    for bot in bots {
        w.started(bot).await;
        let mut binding = w.record(bot);
        binding.home = Path::new("/srv/bots").join(bot);
        let zuis_core::AgentBinding::Terminal(terminal) = &mut binding.agent else {
            panic!("not a terminal bot");
        };
        terminal.agent_session = Some("00000000-0000-4000-8000-000000000001".into());
        terminal.config_dir = Some(zuis_core::terminal::ConfigDir {
            path: "/srv/claude".into(),
            explicit: true,
        });
        w.registry.save(&binding).expect("save");
    }
    for _ in 0..50 {
        let list = Command::ListBots {
            query: None,
            after: None,
            limit: 50,
        };
        let out = w.run(list).await.expect("list");
        assert!(matches!(out, CommandOutput::Bots { ref items, .. } if items.len() == bots.len()));
    }
    let asked = files.realpaths.lock().expect("lock");
    for bot in bots {
        let home = Path::new("/srv/bots").join(bot);
        assert_eq!(asked.get(&home).copied(), Some(1), "{bot}");
    }
}
