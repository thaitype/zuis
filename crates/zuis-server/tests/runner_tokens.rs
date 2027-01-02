//! The tokens of runners: one for each bot, made at each start, kept as a hash.

use std::path::Path;
use std::sync::Arc;

use zuis_claude::ClaudeCode;
use zuis_core::terminal::{
    BotLabel, ConfigDir, EngineKind, KindTable, TerminalBinding, builtin_profiles,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, KindName, Lifecycle, ProfileName, RunnerTokens,
    Timestamp,
};
use zuis_server::registry::{ProfileBase, SqliteRegistry};
use zuis_server::tokens::RunnerTokenStore;
use zuis_store::{Db, SqliteDb, Stmt};

const ENGINES: &[EngineKind] = &[EngineKind("herdr")];

fn name(s: &str) -> BotName {
    BotName::new(s).expect("name")
}

fn binding(bot: &str) -> Binding {
    Binding {
        bot: name(bot),
        profile: ProfileName::new("claude").expect("profile"),
        home: "/srv/bots/x".into(),
        kind: KindName("claude-code".into()),
        agent: AgentBinding::Terminal(TerminalBinding {
            engine: ENGINES[0],
            label: BotLabel(format!("zuis-{bot}-0a1b2c3d")),
            expect_process: "claude".into(),
            config_dir: Some(ConfigDir {
                path: "/srv/claude".into(),
                explicit: true,
            }),
            agent_session: None,
        }),
        runtime: zuis_core::RuntimeName::new("docker"),
        boxed: Some("box".into()),
        lifecycle: Lifecycle::Started,
        while_working: Default::default(),
        can_steer: None,
        agent_seen: false,
        started_at: None,
        epoch: 1,
        created_at: Timestamp::from_unix_timestamp(1_800_000_000).expect("time"),
        last_active_at: None,
    }
}

async fn open(dir: &Path) -> SqliteRegistry {
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let base = ProfileBase {
        fixed: builtin_profiles(&kinds).expect("profiles"),
        kinds,
        user_home: "/srv/user".into(),
    };
    SqliteRegistry::open(dir, ENGINES, base)
        .await
        .expect("open")
}

async fn rows(dir: &Path, sql: &str) -> Vec<zuis_store::Row> {
    SqliteDb::open(&dir.join("zuis.db"))
        .expect("database")
        .query(Stmt::new(sql))
        .await
        .expect("rows")
}

struct Rig {
    dir: tempfile::TempDir,
    registry: SqliteRegistry,
    store: RunnerTokenStore,
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().expect("dir");
    let registry = open(dir.path()).await;
    for bot in ["alice", "bob"] {
        registry.save(&binding(bot)).expect("save");
    }
    let store = registry.runner_tokens();
    Rig {
        dir,
        registry,
        store,
    }
}

#[tokio::test]
async fn a_token_is_32_random_bytes_and_finds_its_bot() {
    let r = rig().await;
    let a = r.store.issue(&name("alice")).await.unwrap();
    let b = r.store.issue(&name("bob")).await.unwrap();
    assert_eq!(a.expose().len(), 64);
    assert!(a.expose().bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a.expose(), b.expose());
    assert_eq!(r.store.bot_of(a.expose()).await, Some(name("alice")));
    // The token of another bot opens nothing of this one.
    assert_eq!(r.store.bot_of(b.expose()).await, Some(name("bob")));
    for wrong in [
        "",
        "x",
        &"0".repeat(64),
        &a.expose().to_uppercase(),
        &format!("{} ", a.expose()),
    ] {
        assert_eq!(r.store.bot_of(wrong).await, None, "{wrong:?}");
    }
}

/// A new token at every start; the one of the start before is refused from then on.
#[tokio::test]
async fn a_new_token_replaces_the_old_one_which_is_refused_from_then_on() {
    let r = rig().await;
    let old = r.store.issue(&name("alice")).await.unwrap();
    let new = r.store.issue(&name("alice")).await.unwrap();
    assert_ne!(old.expose(), new.expose());
    assert_eq!(r.store.bot_of(old.expose()).await, None);
    assert_eq!(r.store.bot_of(new.expose()).await, Some(name("alice")));
    assert_eq!(
        rows(r.dir.path(), "SELECT * FROM runner_tokens")
            .await
            .len(),
        1
    );
}

/// Only the hash is kept: the database holds no token.
// @proves node-socket.token-hidden
#[tokio::test]
async fn only_the_sha256_is_kept() {
    use sha2::{Digest, Sha256};
    let r = rig().await;
    let token = r.store.issue(&name("alice")).await.unwrap();
    // The database file, as it is on disk.
    drop(r.registry);
    for file in ["zuis.db", "zuis.db-wal"] {
        if let Ok(bytes) = std::fs::read(r.dir.path().join(file)) {
            let hay = String::from_utf8_lossy(&bytes);
            assert!(!hay.contains(token.expose()), "{file} holds the token");
        }
    }
    let kept = rows(r.dir.path(), "SELECT sha256, made_at FROM runner_tokens").await;
    assert_eq!(kept.len(), 1);
    let want = Sha256::digest(token.expose().as_bytes());
    let got = match kept[0].get("sha256") {
        Ok(zuis_store::Value::Blob(b)) => b.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(got, want.to_vec());
}

// @proves node-socket.token-voided
#[tokio::test]
async fn a_token_is_void_when_the_bot_is_removed_and_survives_a_restart() {
    let r = rig().await;
    let a = r.store.issue(&name("alice")).await.unwrap();
    let b = r.store.issue(&name("bob")).await.unwrap();
    r.store.void(&name("alice")).await;
    assert_eq!(r.store.bot_of(a.expose()).await, None);
    assert_eq!(r.store.bot_of(b.expose()).await, Some(name("bob")));
    // Removing the bot takes its row with it, whatever the caller did.
    r.registry.remove(&name("bob")).unwrap();
    assert_eq!(r.store.bot_of(b.expose()).await, None);
    assert!(
        rows(r.dir.path(), "SELECT * FROM runner_tokens")
            .await
            .is_empty()
    );
    // A token outlives the registry that made it.
    let c = r.store.issue(&name("alice")).await.unwrap();
    let Rig {
        dir,
        registry,
        store,
    } = r;
    drop((registry, store));
    let again = open(dir.path()).await.runner_tokens();
    assert_eq!(again.bot_of(c.expose()).await, Some(name("alice")));
}

/// The token is not in what is printed, and not in an error.
// @proves node-socket.token-hidden
#[tokio::test]
async fn a_token_is_never_printed_or_in_an_error() {
    let r = rig().await;
    let token = r.store.issue(&name("alice")).await.unwrap();
    assert!(!format!("{:?}", r.store).contains(token.expose()));
    assert!(!format!("{token:?}").contains(token.expose()));
    // A bot that is not there: the error says what failed, not a token.
    let error = r.store.issue(&name("nobody")).await.unwrap_err();
    let text = format!("{error:?} {}", error.message);
    let hex_run = text
        .as_bytes()
        .windows(32)
        .any(|w| w.iter().all(u8::is_ascii_hexdigit));
    assert!(!hex_run, "{text}");
}
