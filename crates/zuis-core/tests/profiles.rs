//! Making and removing profiles through the core.

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use support::*;
use zuis_core::terminal::{TerminalAgent, builtin_profiles};
use zuis_core::{
    BotName, Command, Core, CoreError, HomeMaker, ProfileName, ProfileSpec, ProfileStore,
};

/// Making a home takes until the test says so.
struct SlowHomes {
    making: mpsc::Sender<()>,
    go_on: std::sync::Mutex<mpsc::Receiver<()>>,
}

impl HomeMaker for SlowHomes {
    fn create(&self, _: &BotName, _: Option<PathBuf>, _: &str) -> Result<PathBuf, CoreError> {
        self.making.send(()).expect("test");
        let go_on = self.go_on.lock().expect("lock");
        go_on.recv_timeout(Duration::from_secs(10)).expect("test");
        Ok("/srv/bots/a".into())
    }
}

/// A profile must not be removed while a bot is being made from it: the bot is
/// not recorded yet, so nothing would show that it is in use.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_profile_is_not_removed_while_a_bot_is_made_from_it() {
    let w = world();
    let kinds = kinds();
    let profiles = Arc::new(MemoryProfiles::new(
        builtin_profiles(&kinds).expect("profiles"),
    ));
    let mine = ProfileName::new("mine").expect("name");
    let spec = ProfileSpec {
        kind: "claude-code".into(),
        command: "claude".into(),
        ..ProfileSpec::default()
    };
    profiles.create(&mine, spec).expect("profile");
    let (making, made) = mpsc::channel();
    let (go, go_on) = mpsc::channel();
    let homes = SlowHomes {
        making,
        go_on: go_on.into(),
    };
    let runtimes = local_set(&w.engine, Arc::new(homes), Arc::new(Saved::everything())).0;
    let agent = TerminalAgent::new(runtimes.clone(), kinds);
    let core = Arc::new(Core::new(
        w.registry.clone(),
        runtimes,
        profiles.clone(),
        vec![Arc::new(agent)],
    ));
    let context = zuis_core::Context {
        caller: zuis_core::Caller::Local,
    };

    let creating = {
        let core = core.clone();
        let command = Command::CreateBot {
            bot: name("a"),
            profile: mine.clone(),
            home: None,
            runtime: None,
        };
        {
            let context = context.clone();
            tokio::spawn(async move { core.execute(&context, command).await })
        }
    };
    made.recv_timeout(Duration::from_secs(10)).expect("making");
    let removing = {
        let command = Command::RemoveProfile {
            profile: mine.clone(),
        };
        tokio::spawn(async move { core.execute(&context, command).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(profiles.get(&mine).is_some(), "removed under the bot");
    go.send(()).expect("go on");
    creating.await.expect("task").expect("created");
    removing.await.expect("task").expect("removed after");
}
