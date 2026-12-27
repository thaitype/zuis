//! A runtime with a runner is given a new token at every start, and a bot that
//! is removed has no token (@ref RUNNER-1).

mod support;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use support::*;
use zuis_core::terminal::{EngineError, StateHint};
use zuis_core::{
    BotRef, Command, CoreError, ErrorCode, NewBot, ProfileName, Provisioned, RunAs, RunnerToken,
    RunnerTokens, Runtime, RuntimeName, RuntimeSet, RuntimeStatus, StartContext, StartMode,
};

/// A runtime like the Local one of the tests, under another name and with a runner.
struct Boxed {
    inner: Arc<TestLocal>,
    has_runner: bool,
    /// The token each start was given.
    given: Mutex<Vec<Option<String>>>,
}

#[async_trait]
impl Runtime for Boxed {
    fn name(&self) -> RuntimeName {
        RuntimeName::new("boxed")
    }
    fn sandboxed(&self) -> bool {
        true
    }
    fn run_as(&self) -> RunAs {
        self.inner.run_as()
    }
    fn has_runner(&self) -> bool {
        self.has_runner
    }
    fn engine_kind(&self) -> Option<zuis_core::terminal::EngineKind> {
        self.inner.engine_kind()
    }
    async fn provision(&self, new: &NewBot<'_>) -> Result<Provisioned, CoreError> {
        self.inner.provision(new).await
    }
    async fn start(&self, bot: &BotRef<'_>, ctx: &StartContext) -> Result<(), CoreError> {
        self.given
            .lock()
            .unwrap()
            .push(ctx.runner_token.as_ref().map(|t| t.expose().to_owned()));
        self.inner.start(bot, ctx).await
    }
    async fn stop(&self, bot: &BotRef<'_>) -> Result<(), CoreError> {
        self.inner.stop(bot).await
    }
    async fn destroy(&self, bot: &BotRef<'_>) -> Result<Option<zuis_core::Leftover>, CoreError> {
        self.inner.destroy(bot).await
    }
    async fn status(&self, bot: &BotRef<'_>) -> RuntimeStatus {
        self.inner.status(bot).await
    }
    async fn engine(
        &self,
        bot: &BotRef<'_>,
    ) -> Result<Arc<dyn zuis_core::terminal::TerminalEngine>, EngineError> {
        self.inner.engine(bot).await
    }
    async fn files(&self, bot: &BotRef<'_>) -> Result<Arc<dyn zuis_core::BotFiles>, EngineError> {
        self.inner.files(bot).await
    }
    async fn sessions(
        &self,
        bot: &BotRef<'_>,
        kind: &Arc<dyn zuis_core::terminal::AgentKind>,
    ) -> Result<Option<Arc<dyn zuis_core::terminal::SessionStore>>, EngineError> {
        self.inner.sessions(bot, kind).await
    }
    fn hook_log_dir(&self, bot: &BotRef<'_>) -> std::path::PathBuf {
        self.inner.hook_log_dir(bot)
    }
}

#[derive(Default)]
struct Tokens {
    made: Mutex<u32>,
    voided: Mutex<Vec<String>>,
}

#[async_trait]
impl RunnerTokens for Tokens {
    async fn issue(&self, bot: &zuis_core::BotName) -> Result<RunnerToken, CoreError> {
        let mut made = self.made.lock().unwrap();
        *made += 1;
        Ok(RunnerToken::new(format!("token-{bot}-{made}")))
    }
    async fn void(&self, bot: &zuis_core::BotName) {
        self.voided.lock().unwrap().push(bot.to_string());
    }
}

struct Rig {
    w: World,
    boxed: Arc<Boxed>,
    local: Arc<TestLocal>,
    tokens: Arc<Tokens>,
}

fn rig(has_runner: bool, with_store: bool) -> Rig {
    let tokens = Arc::new(Tokens::default());
    let parts: Mutex<Option<(Arc<Boxed>, Arc<TestLocal>)>> = Mutex::default();
    let w = world_over(
        |engine, homes| {
            let (_, local) = local_set(engine, homes.clone(), Arc::new(Saved::everything()));
            let boxed = Arc::new(Boxed {
                inner: local.clone(),
                has_runner,
                given: Mutex::default(),
            });
            *parts.lock().unwrap() = Some((boxed.clone(), local.clone()));
            Arc::new(RuntimeSet::new(vec![local, boxed]))
        },
        with_store.then(|| tokens.clone() as Arc<dyn RunnerTokens>),
    );
    let (boxed, local) = parts.lock().unwrap().take().unwrap();
    Rig {
        w,
        boxed,
        local,
        tokens,
    }
}

async fn create(r: &Rig, bot: &str, runtime: &str) {
    r.w.run(Command::CreateBot {
        bot: name(bot),
        profile: ProfileName::new("claude").unwrap(),
        home: None,
        runtime: Some(RuntimeName::new(runtime)),
    })
    .await
    .unwrap();
}

async fn start(r: &Rig, bot: &str) -> Result<(), CoreError> {
    r.w.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    r.w.run(Command::StartBot {
        bot: name(bot),
        mode: StartMode::Fresh,
        message: None,
        from_bot: None,
    })
    .await
    .map(drop)
}

#[tokio::test(start_paused = true)]
async fn a_runtime_with_a_runner_is_given_a_new_token_at_every_start() {
    let r = rig(true, true);
    create(&r, "alice", "boxed").await;
    start(&r, "alice").await.unwrap();
    r.w.run(Command::StopBot { bot: name("alice") })
        .await
        .unwrap();
    start(&r, "alice").await.unwrap();
    let given = r.boxed.given.lock().unwrap().clone();
    assert_eq!(
        given,
        [
            Some("token-alice-1".to_owned()),
            Some("token-alice-2".to_owned())
        ]
    );
    assert_eq!(*r.tokens.made.lock().unwrap(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_runtime_without_a_runner_is_given_none_and_none_is_made() {
    let r = rig(false, true);
    create(&r, "alice", "boxed").await;
    start(&r, "alice").await.unwrap();
    assert_eq!(*r.boxed.given.lock().unwrap(), [None]);
    assert_eq!(*r.tokens.made.lock().unwrap(), 0);
    // The Local runtime of a node is such a runtime.
    create(&r, "bob", "local").await;
    start(&r, "bob").await.unwrap();
    assert_eq!(*r.tokens.made.lock().unwrap(), 0);
    assert!(r.local.destroyed.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_runner_without_a_store_for_its_tokens_is_not_started() {
    let r = rig(true, false);
    create(&r, "alice", "boxed").await;
    let error = start(&r, "alice").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(r.boxed.given.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_removed_bot_has_its_token_voided() {
    let r = rig(true, true);
    create(&r, "alice", "boxed").await;
    start(&r, "alice").await.unwrap();
    r.w.run(Command::StopBot { bot: name("alice") })
        .await
        .unwrap();
    r.w.run(Command::RemoveBot {
        bot: name("alice"),
        force: false,
    })
    .await
    .unwrap();
    assert_eq!(*r.tokens.voided.lock().unwrap(), ["alice"]);
}

/// The token is not in what a start or a runtime prints.
#[test]
fn a_token_is_never_in_its_debug_text() {
    let token = RunnerToken::new("super-secret-value");
    assert!(!format!("{token:?}").contains("super-secret"));
    let ctx = StartContext {
        runner_token: Some(token),
        profile: None,
        ..StartContext::default()
    };
    assert!(!format!("{ctx:?}").contains("super-secret"));
}
