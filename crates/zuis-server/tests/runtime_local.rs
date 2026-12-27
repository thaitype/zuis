//! The Local runtime: what it makes, keeps, hands out and removes (@ref CORE-11, @ref CORE-12,
//! @ref CORE-13).

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::Arc;

use support::{FakeEngine, MemoryHomes, MemoryProfiles, name, world};
use zuis_claude::slug;
use zuis_core::terminal::{
    BotLabel, ConfigDir, EngineKind, Host, TerminalAgent, TerminalEngine, builtin_profiles,
};
use zuis_core::{
    AgentBinding, BotRef, BotRegistry, Command, CommandOutput, Core, FilesError, RunnerToken,
    Runtime, StartContext, Window,
};
use zuis_server::local::LocalRuntime;

fn kind() -> EngineKind {
    TerminalEngine::kind(&FakeEngine::default())
}

fn local(engine: &Arc<FakeEngine>, logs: &Path) -> LocalRuntime {
    LocalRuntime::new(
        vec![engine.clone()],
        Arc::new(MemoryHomes::default()),
        logs.to_owned(),
    )
}

fn bot_ref<'a>(
    name: &'a zuis_core::BotName,
    label: &'a BotLabel,
    home: &'a Path,
    config: Option<&'a Path>,
) -> BotRef<'a> {
    BotRef {
        bot: name,
        label,
        engine: kind(),
        home,
        config_dir: config,
        boxed: None,
    }
}

fn tree(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(path) = todo.pop() {
        all.push(path.clone());
        if path.is_dir() {
            todo.extend(
                fs::read_dir(&path)
                    .expect("dir")
                    .map(|e| e.expect("entry").path()),
            );
        }
    }
    all.sort();
    all
}

/// The body of the test below, which runs in a program of its own so that what
/// it prints can be seen.
#[test]
fn the_token_is_ignored_when_it_runs_in_a_program_of_its_own() {
    if std::env::var_os("ZUIS_TEST_CHILD").is_none() {
        return;
    }
    let dir = tempfile::tempdir().expect("dir");
    let logs = dir.path().join("logs");
    fs::create_dir_all(&logs).expect("logs");
    let before = tree(dir.path());
    let engine = Arc::new(FakeEngine::default());
    let runtime = local(&engine, &logs);
    let bot = name("a");
    let label = BotLabel("zuis-a-12345678".into());
    let home = dir.path().join("home");
    let token = RunnerToken::new("a-secret-token-that-must-not-show");
    let context = StartContext {
        runner_token: Some(token),
        profile: None,
        ..StartContext::default()
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(runtime.start(&bot_ref(&bot, &label, &home, None), &context))
        .expect("start");
    assert_eq!(tree(dir.path()), before, "a file was left");
    assert!(!format!("{context:?}").contains("a-secret-token"));
}

/// A start with a runner token, which a runtime with a runner uses, leaves no
/// file here and prints nothing: the token is for another runtime.
#[test]
fn a_local_start_given_a_runner_token_leaves_no_file_and_prints_nothing() {
    if std::env::var_os("ZUIS_TEST_CHILD").is_some() {
        return;
    }
    let run = Process::new(std::env::current_exe().expect("exe"))
        .args([
            "--exact",
            "the_token_is_ignored_when_it_runs_in_a_program_of_its_own",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("ZUIS_TEST_CHILD", "1")
        .output()
        .expect("run");
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (out, err) = (said(&run.stdout), said(&run.stderr));
    assert!(run.status.success(), "{out}{err}");
    assert!(!out.contains("a-secret-token") && !err.contains("a-secret-token"));
    // Only what the test program itself says of the test.
    let extra: Vec<_> = out
        .lines()
        .chain(err.lines())
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("running ")
                && !l.starts_with("test ")
                && !l.starts_with("test result")
        })
        .collect();
    assert!(extra.is_empty(), "printed: {extra:?}");
}

#[tokio::test]
async fn destroy_removes_the_hook_log_of_the_bot_and_no_other() {
    let dir = tempfile::tempdir().expect("dir");
    let logs = dir.path().join("logs");
    fs::create_dir_all(&logs).expect("logs");
    let (mine, other) = (
        logs.join("zuis-a-12345678.jsonl"),
        logs.join("zuis-b-87654321.jsonl"),
    );
    fs::write(&mine, "x\n").expect("log");
    fs::write(&other, "y\n").expect("log");
    let engine = Arc::new(FakeEngine::default());
    let runtime = local(&engine, &logs);
    let (bot, label) = (name("a"), BotLabel("zuis-a-12345678".into()));
    let home = dir.path().join("home");
    let at = bot_ref(&bot, &label, &home, None);
    assert_eq!(runtime.destroy(&at).await.expect("destroy"), None);
    assert!(!mine.exists());
    assert!(other.exists());
    // A bot that never had a log is gone as well.
    assert_eq!(runtime.destroy(&at).await.expect("again"), None);
}

// @proves local.file-roots
#[tokio::test]
async fn the_files_of_a_bot_reach_its_home_and_config_directory_and_nothing_else() {
    let dir = tempfile::tempdir().expect("dir");
    let base = dir.path().canonicalize().expect("base");
    let (home, config, elsewhere) = (base.join("home"), base.join("config"), base.join("else"));
    for d in [&home, &config, &elsewhere, &base.join("logs")] {
        fs::create_dir_all(d).expect("dir");
    }
    fs::write(home.join("in"), "1").expect("file");
    fs::write(config.join("in"), "2").expect("file");
    fs::write(elsewhere.join("out"), "3").expect("file");
    let engine = Arc::new(FakeEngine::default());
    let runtime = local(&engine, &base.join("logs"));
    let (bot, label) = (name("a"), BotLabel("zuis-a-12345678".into()));
    let files = runtime
        .files(&bot_ref(&bot, &label, &home, Some(&config)))
        .await
        .expect("files");
    assert_eq!(
        files.read(&home.join("in"), 0, 10).await.expect("home"),
        b"1"
    );
    assert_eq!(
        files.read(&config.join("in"), 0, 10).await.expect("config"),
        b"2"
    );
    let denied = files.read(&elsewhere.join("out"), 0, 10).await;
    assert!(matches!(denied, Err(FilesError::Denied(_))), "{denied:?}");
    // Another bot is another reach: it does not see these.
    let (other, label) = (name("b"), BotLabel("zuis-b-87654321".into()));
    let theirs = base.join("theirs");
    fs::create_dir_all(&theirs).expect("dir");
    let files = runtime
        .files(&bot_ref(&other, &label, &theirs, None))
        .await
        .expect("files");
    let denied = files.read(&home.join("in"), 0, 10).await;
    assert!(matches!(denied, Err(FilesError::Denied(_))), "{denied:?}");
}

/// The home of a bot may be a link: Claude Code names the folder of a bot's
/// conversations after the resolved path, so the agent resolves it once.
#[tokio::test]
async fn a_bot_whose_home_is_a_link_is_read_in_the_folder_of_the_resolved_path() {
    let dir = tempfile::tempdir().expect("dir");
    let base = dir.path().canonicalize().expect("base");
    let (real, config) = (base.join("real"), base.join("config"));
    fs::create_dir_all(&real).expect("home");
    std::os::unix::fs::symlink(&real, base.join("link")).expect("link");
    let id = "0aa35928-0c6e-4b3b-b033-d066bf6c28ce";
    let project = config
        .join("projects")
        .join(slug(real.to_str().expect("utf8")).expect("slug"));
    fs::create_dir_all(&project).expect("project");
    let record = serde_json::json!({ "type": "user", "message": { "content": "hello" } });
    fs::write(project.join(format!("{id}.jsonl")), format!("{record}\n")).expect("file");

    let mut w = world();
    let kinds = support::kinds();
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let runtimes = Arc::new(zuis_core::RuntimeSet::new(vec![Arc::new(
        LocalRuntime::new(vec![w.engine.clone()], w.homes.clone(), base.join("logs")),
    )]));
    let agent = TerminalAgent::new(runtimes.clone(), kinds).with_host(Host {
        user_home: base.clone(),
        env: Vec::new(),
    });
    w.core = Core::new(
        w.registry.clone(),
        runtimes,
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    w.started("a").await;
    let mut binding = w.record("a");
    binding.home = base.join("link");
    let AgentBinding::Terminal(terminal) = &mut binding.agent else {
        panic!("not a terminal bot");
    };
    terminal.agent_session = Some(id.into());
    terminal.config_dir = Some(ConfigDir {
        path: config.to_string_lossy().into_owned(),
        explicit: true,
    });
    w.registry.save(&binding).expect("save");
    let got = w
        .run(Command::GetTranscript {
            bot: name("a"),
            window: Window::default(),
        })
        .await
        .expect("transcript");
    let CommandOutput::Transcript(found) = got else {
        panic!("not a transcript");
    };
    assert_eq!(found.total, 1);
}

// @proves local.says-so
#[test]
fn what_a_local_runtime_says_of_itself() {
    let engine = Arc::new(FakeEngine::default());
    let runtime = local(&engine, Path::new("/srv/logs"));
    assert_eq!(runtime.name().as_str(), "local");
    assert!(!runtime.sandboxed());
    assert_eq!(runtime.run_as().same_user, Some(true));
    assert_eq!(runtime.engine_kind(), Some(TerminalEngine::kind(&*engine)));
}
