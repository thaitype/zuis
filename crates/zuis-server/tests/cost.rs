//! What a look at 50 started bots costs, with real files: `cargo test -p zuis-server
//! --test cost -- --ignored --nocapture`. It measures; it asserts only that the
//! answers are right.

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use support::*;
use zuis_botfiles::DiskFiles;
use zuis_claude::slug;
use zuis_core::terminal::{ConfigDir, Host, TerminalAgent, builtin_profiles};
use zuis_core::{AgentBinding, BotRegistry, Command, CommandOutput, Core, Window};

const BOTS: usize = 50;
const TURNS: usize = 2000;
const SESSION: &str = "00000000-0000-4000-8000-000000000001";

#[tokio::test]
#[ignore = "a measurement"]
async fn a_list_of_50_bots_with_transcripts_and_hook_logs() {
    let dir = tempfile::tempdir_in(
        std::env::var_os("TMPDIR").map_or_else(std::env::temp_dir, Into::into),
    )
    .expect("dir");
    let logs = dir.path().join("logs");
    fs::create_dir_all(&logs).expect("logs");
    let files = Arc::new(DiskFiles::new([PathBuf::from("/")], logs.clone()));
    let mut w = world();
    let kinds = support::kinds_for(&logs);
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let agent = TerminalAgent::new(vec![w.engine.clone()], kinds)
        .with_files(files)
        .with_host(Host {
            user_home: dir.path().join("u"),
            env: Vec::new(),
        });
    w.core = Core::new(
        w.registry.clone(),
        w.homes.clone(),
        Arc::new(MemoryProfiles::new(profiles)),
        vec![Arc::new(agent)],
    );
    let config = dir.path().join("claude");
    let line = format!(
        "{}\n",
        serde_json::json!({ "type": "user", "message": { "content": "m".repeat(1000) } })
    );
    let mut size = 0;
    for n in 0..BOTS {
        let bot = format!("bot{n:02}");
        w.started(&bot).await;
        let home = dir.path().join("homes").join(&bot);
        fs::create_dir_all(&home).expect("home");
        let home = home.canonicalize().expect("home");
        let project = config
            .join("projects")
            .join(slug(home.to_str().expect("utf8")).expect("slug"));
        fs::create_dir_all(&project).expect("project");
        let mut file = std::io::BufWriter::new(
            fs::File::create(project.join(format!("{SESSION}.jsonl"))).expect("create"),
        );
        for _ in 0..TURNS {
            file.write_all(line.as_bytes()).expect("write");
            size += line.len();
        }
        file.flush().expect("flush");
        let mut binding = w.record(&bot);
        binding.home = home;
        let AgentBinding::Terminal(terminal) = &mut binding.agent else {
            panic!("not a terminal bot");
        };
        terminal.agent_session = Some(SESSION.to_owned());
        terminal.config_dir = Some(ConfigDir {
            path: config.to_string_lossy().into_owned(),
            explicit: true,
        });
        let log = logs.join(format!("{}.jsonl", terminal.label.0));
        let record = format!("{{\"session_id\":\"{SESSION}\"}}\n");
        fs::write(log, record.repeat(500)).expect("log");
        w.registry.save(&binding).expect("save");
    }
    eprintln!("{BOTS} bots, {} MiB of transcripts", size >> 20);

    let list = || async {
        let began = Instant::now();
        let out = w
            .run(Command::ListBots {
                query: None,
                after: None,
                limit: 50,
            })
            .await
            .expect("list");
        assert!(matches!(out, CommandOutput::Bots { ref items, .. } if items.len() == BOTS));
        began.elapsed()
    };
    let newest = || async {
        let began = Instant::now();
        for n in 0..BOTS {
            let out = w
                .run(Command::GetTranscript {
                    bot: name(&format!("bot{n:02}")),
                    window: Window {
                        limit: Some(20),
                        offset: 0,
                        since: None,
                    },
                })
                .await
                .expect("transcript");
            assert!(matches!(out, CommandOutput::Transcript(ref t) if t.total == TURNS));
        }
        began.elapsed()
    };
    eprintln!("list of {BOTS}: first {:?}", list().await);
    let again: Vec<_> = vec![list().await, list().await, list().await];
    eprintln!("list of {BOTS}: then {again:?}");
    eprintln!("newest 20 turns of {BOTS} bots: first {:?}", newest().await);
    let again: Vec<_> = vec![newest().await, newest().await, newest().await];
    eprintln!("newest 20 turns of {BOTS} bots: then {again:?}");
}
