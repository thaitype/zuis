//! A slow read of one bot's files must not hold up another bot (R2a).
//!
//! The runtime is one thread. If a store or a hook-log read blocks it, every
//! other bot waits for it, so the test measures from a common start.

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use support::*;
use zuis_claude::SessionFiles;
use zuis_core::terminal::{Host, TerminalAgent, builtin_profiles};
use zuis_core::{Command, CommandOutput, Core};

const SLOW: Duration = Duration::from_millis(400);

/// Reads the hook log of the bot named `slow` in 400 ms, on the thread that asks.
struct SlowLog {
    slow: String,
}

impl SessionFiles for SlowLog {
    fn exists(&self, _: &Path, _: &Path, _: &str) -> bool {
        true
    }

    fn log_path(&self, label: &str) -> Option<PathBuf> {
        Some(format!("/srv/state/{label}.jsonl").into())
    }

    fn log(&self, label: &str) -> Option<String> {
        if label.contains(&self.slow) {
            std::thread::sleep(SLOW);
        }
        Some(String::new())
    }
}

async fn get(w: &World, bot: &str, since: Instant) -> Duration {
    let output = w.run(Command::GetBot { bot: name(bot) }).await;
    assert!(matches!(output, Ok(CommandOutput::Bot(_))), "{output:?}");
    since.elapsed()
}

#[tokio::test(flavor = "current_thread")]
async fn a_slow_read_of_one_bots_log_does_not_hold_up_another_bot() {
    let mut w = world();
    let files = Arc::new(SlowLog {
        slow: "zuis-slow-".into(),
    });
    let kinds = kinds_with(files);
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds).with_host(Host {
        user_home: "/srv/u".into(),
        env: Vec::new(),
    });
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    w.started("slow").await;
    w.started("fast").await;

    let since = Instant::now();
    let (_slow, fast) = tokio::join!(get(&w, "slow", since), get(&w, "fast", since));

    assert!(
        fast < SLOW / 2,
        "the other bot waited {fast:?} for a read it does not make"
    );
}
