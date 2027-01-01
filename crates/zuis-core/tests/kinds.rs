//! What is true of one agent program comes from its kind, which is picked by
//! what the bot's record says.

mod support;

use std::sync::Arc;

use support::*;
use zuis_core::terminal::{
    AgentKind, KindTable, Launch, LaunchInput, RefusedKey, Screen, StateHint, TerminalAgent,
    builtin_profiles, resolve_profile,
};
use zuis_core::{
    Command, Core, CoreError, ErrorCode, Key, Observed, ProfileName, ProfileSpec, StartMode,
    StatusReason,
};

/// A stand-in that runs as `claude` does, and reads its screen.
struct StandIn;

impl AgentKind for StandIn {
    fn name(&self) -> &'static str {
        "stand-in"
    }

    fn process(&self) -> &'static str {
        "claude"
    }

    fn engine_agent(&self) -> Option<&'static str> {
        Some("claude")
    }

    fn instruction_file(&self) -> &'static str {
        "AGENTS.md"
    }

    fn launch(&self, input: &LaunchInput) -> Result<Launch, CoreError> {
        Ok(Launch {
            argv: input.profile.argv.clone(),
            env: input.profile.env.clone(),
            session: None,
        })
    }

    fn reads_screen(&self, _hint: StateHint) -> bool {
        true
    }

    fn screen_reason(&self, screen: &Screen) -> Option<Observed> {
        let asks = screen.text().contains("trust?");
        asks.then_some(StatusReason::Blocked.into())
    }

    fn refused_keys(&self) -> &'static [RefusedKey] {
        &[RefusedKey {
            key: Key::Enter,
            why: "Enter is not for the stand-in",
        }]
    }
}

fn spec(kind: &str, command: &str) -> ProfileSpec {
    ProfileSpec {
        kind: kind.into(),
        command: command.into(),
        ..ProfileSpec::default()
    }
}

/// Claude Code and the stand-in, both found by the process `claude`, with a bot
/// `a` of the stand-in.
async fn setup() -> (World, Arc<MemoryProfiles>) {
    let mut w = world();
    let kinds: KindTable = kinds().with(Arc::new(StandIn));
    let mut profiles = builtin_profiles(&kinds).expect("profiles");
    let name = ProfileName::new("stand").expect("name");
    let stand = resolve_profile(&name, spec("stand-in", "stand"), &kinds, "/".as_ref());
    profiles.insert(stand.expect("profile"));
    let profiles = Arc::new(MemoryProfiles::new(profiles));
    let agent = TerminalAgent::new(w.runtimes(Arc::new(Saved::everything())), kinds);
    w.core = Core::new(
        w.registry.clone(),
        w.runtimes(Arc::new(Saved::everything())),
        profiles.clone(),
        vec![Arc::new(agent)],
    );
    w.create("a", "stand").await.expect("create");
    (w, profiles)
}

async fn start(w: &World) -> Result<(), CoreError> {
    w.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let command = Command::StartBot {
        bot: name("a"),
        mode: StartMode::Fresh,
        message: None,
        from_bot: None,
    };
    w.run(command).await.map(|_| ())
}

#[tokio::test(start_paused = true)]
async fn the_record_says_the_kind_and_the_command_is_the_kinds_own() {
    let (w, _) = setup().await;
    let view = w.view("a").await;
    assert_eq!(view.binding.kind.0, "stand-in");
    assert_eq!(view.binding.agent.provider(), "terminal");
    start(&w).await.expect("start");
    // Claude Code, found by the same process, would add its flags.
    let spec = w.engine.script().specs.remove(0);
    assert_eq!(spec.argv, ["stand"]);
    // Only the name of the bot, which every start gives (@ref CORE-8).
    assert_eq!(spec.env, [("ZUIS_BOT".to_owned(), "a".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn the_screen_overrides_the_engines_hint() {
    let (w, _) = setup().await;
    w.engine.script().screen = Some("do you trust?".into());
    start(&w).await.expect("start");
    w.engine.set(vec![agent(StateHint::Idle)]);
    assert_eq!(w.view("a").await.reason, StatusReason::Blocked);
    let refused = w.send("a", "hi").await.expect_err("blocked");
    assert_eq!(refused.code, ErrorCode::BotBlocked);
    assert!(w.engine.script().submitted.is_empty());

    // A screen that says nothing leaves the hint.
    w.engine.script().screen = Some("ready".into());
    assert_eq!(w.view("a").await.reason, StatusReason::Ready);
}

#[tokio::test(start_paused = true)]
async fn the_refused_keys_are_the_kinds() {
    let (w, _) = setup().await;
    start(&w).await.expect("start");
    w.engine.set(vec![agent(StateHint::Idle)]);
    w.engine.forget();
    let refused = w
        .keys("a", &[Key::Enter], Some(1))
        .await
        .expect_err("refused");
    assert_eq!(refused.code, ErrorCode::KeyNotAllowed);
    assert_eq!(
        refused.message,
        "Enter is not for the stand-in; nothing was typed"
    );
    assert!(w.engine.writes().is_empty());
    // Ctrl+Z is Claude Code's to refuse, not this kind's.
    w.keys("a", &[Key::Ctrl('z')], Some(1))
        .await
        .expect("typed");
}

#[tokio::test(start_paused = true)]
async fn a_profile_changed_to_another_kind_does_not_start_the_bot() {
    let (w, profiles) = setup().await;
    let name = ProfileName::new("stand").expect("name");
    let changed = spec("claude-code", "claude");
    zuis_core::ProfileStore::create(profiles.as_ref(), &name, changed).expect("changed");
    let refused = start(&w).await.expect_err("refused");
    assert_eq!(refused.code, ErrorCode::ProfileUnknownKind);
    assert!(w.engine.script().specs.is_empty());
}
