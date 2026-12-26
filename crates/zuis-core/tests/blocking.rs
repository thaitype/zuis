//! A slow read of one bot's files must not hold up another bot (R2a).
//!
//! The runtime is one thread. If the core waits for a read in a way that holds
//! the thread, every other bot waits for it, so the test measures from a common
//! start. A read that blocks a thread of its own is the files' to avoid.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use support::*;
use zuis_core::terminal::{Host, TerminalAgent, builtin_profiles};
use zuis_core::{Command, CommandOutput, Core};

const SLOW: Duration = Duration::from_millis(400);

async fn get(w: &World, bot: &str, since: Instant) -> Duration {
    let output = w.run(Command::GetBot { bot: name(bot) }).await;
    assert!(matches!(output, Ok(CommandOutput::Bot(_))), "{output:?}");
    since.elapsed()
}

#[tokio::test(flavor = "current_thread")]
async fn a_slow_read_of_one_bots_log_does_not_hold_up_another_bot() {
    let mut w = world();
    let files = Arc::new(Saved::everything());
    *files.slow.lock().expect("lock") = Some(("zuis-slow-".into(), SLOW));
    let kinds = kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds)
        .with_files(files)
        .with_host(Host {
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
