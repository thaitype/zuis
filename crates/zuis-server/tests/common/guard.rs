//! No Herdr server or `zuisd` of a test outlives its run.
//!
//! A test's temporary folder under `/tmp` holds a record, `owner`: the run that
//! made it, its Herdr session and each `zuisd` (or browser) it started. SIGINT, SIGTERM and
//! SIGHUP stop what the record names and remove the folder. Nothing can run
//! after SIGKILL, so the next run does it for every folder whose run is dead.
//! A server is reached only through the config home inside that folder, never
//! by the name of its session alone. `web/e2e/cleanup.mjs` reads and writes the
//! same record.

#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, Once, PoisonError};
use std::thread;
use std::time::Duration;

use tokio::signal::unix::{SignalKind, signal};

const RECORD: &str = "owner";

/// The folders of this run that are still in use.
static LIVE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub fn find_herdr() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("HERDR_BIN") {
        return Some(PathBuf::from(path)).filter(|p| p.is_file());
    }
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("herdr"))
        .find(|p| p.is_file())
}

/// Takes `dir`, a folder under `/tmp` named `zt.*`, into the care of this run.
/// `home` and `config` are the Herdr server's `HOME` and `XDG_CONFIG_HOME`,
/// relative to `dir`. Call it before anything is started.
pub fn own(dir: &Path, session: &str, home: &str, config: &str) {
    static START: Once = Once::new();
    START.call_once(|| {
        watch_signals();
        sweep();
    });
    let pid = std::process::id();
    let started = look(pid).map(|(_, started)| started).unwrap_or_default();
    fs::write(
        dir.join(RECORD),
        format!("run {pid} {started}\nsession {session}\nhome {home}\nconfig {config}\n"),
    )
    .expect("record");
    live().push(dir.to_owned());
}

/// Notes a process that has to end before `dir` goes, such as its `zuisd`.
pub fn child(dir: &Path, pid: u32) {
    let started = look(pid).map(|(_, started)| started).unwrap_or_default();
    let mut record = fs::OpenOptions::new()
        .append(true)
        .open(dir.join(RECORD))
        .expect("record");
    writeln!(record, "child {pid} {started}").expect("record");
}

/// Stops what runs for `dir`. The folder itself is the caller's to remove.
pub fn release(dir: &Path) {
    let mut live = live();
    stop(dir);
    live.retain(|d| d != dir);
}

fn live() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    LIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The state and the start time of a process. `None` when there is no such
/// process. With the start time, a pid used again is not taken for the old one.
fn look(pid: u32) -> Option<(String, String)> {
    let out = Command::new("ps")
        .args(["-o", "stat=,lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .expect("ps");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut words = text.split_whitespace();
    let state = words.next()?.to_owned();
    Some((state, words.collect::<Vec<_>>().join(" ")))
}

/// Whether the process a line of the record names still runs.
fn runs(pid: u32, started: &str) -> bool {
    look(pid).is_some_and(|(state, now)| !state.starts_with('Z') && now == started)
}

struct Record {
    run: (u32, String),
    session: String,
    home: PathBuf,
    config: PathBuf,
    children: Vec<(u32, String)>,
}

fn read(dir: &Path) -> Option<Record> {
    let text = fs::read_to_string(dir.join(RECORD)).ok()?;
    let process = |value: &str| {
        let (pid, started) = value.split_once(' ')?;
        Some((pid.parse::<u32>().ok()?, started.to_owned()))
    };
    let inside = |value: &str| {
        let path = Path::new(value);
        let plain = path.components().all(|c| matches!(c, Component::Normal(_)));
        (plain && !value.is_empty()).then(|| dir.join(path))
    };
    let (mut run, mut session, mut home, mut config) = (None, None, None, None);
    let mut children = Vec::new();
    for line in text.lines() {
        let (key, value) = line.split_once(' ')?;
        match key {
            "run" => run = process(value),
            "session" => session = Some(value.to_owned()),
            "home" => home = inside(value),
            "config" => config = inside(value),
            "child" => children.extend(process(value)),
            _ => return None,
        }
    }
    Some(Record {
        run: run?,
        session: session?,
        home: home?,
        config: config?,
        children,
    })
}

/// Stops the noted processes and then the Herdr server of `dir`. True when no server
/// answers any more, so the folder may go.
fn stop(dir: &Path) -> bool {
    let Some(record) = read(dir) else {
        return false;
    };
    for (pid, started) in &record.children {
        for (how, waits) in [("-TERM", 100), ("-KILL", 20)] {
            if !runs(*pid, started) {
                break;
            }
            let _ = Command::new("kill").args([how, &pid.to_string()]).status();
            for _ in 0..waits {
                if !runs(*pid, started) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let Some(program) = find_herdr() else {
        return false;
    };
    let herdr = |args: &[&str]| {
        Command::new(&program)
            .args(["--session", &record.session])
            .args(args)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &record.home)
            .env("XDG_CONFIG_HOME", &record.config)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if herdr(&["server", "stop"]) {
        return true;
    }
    // A server that was only just started may not listen yet.
    thread::sleep(Duration::from_millis(500));
    herdr(&["server", "stop"]) || !herdr(&["workspace", "list"])
}

/// Cleans up after runs that ended without doing so.
fn sweep() {
    let me = rustix::process::getuid().as_raw();
    for entry in fs::read_dir("/tmp").into_iter().flatten().flatten() {
        let dir = entry.path();
        if !entry.file_name().to_string_lossy().starts_with("zt.") {
            continue;
        }
        // Only a real folder of this user: a link is not followed.
        let ours = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir() && m.uid() == me);
        let dead = ours && read(&dir).is_some_and(|r| !runs(r.run.0, &r.run.1));
        if dead && stop(&dir) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

/// A signal the run was told to ignore, as `nohup` does, stays ignored.
fn ignored(number: i32) -> bool {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix("SigIgn:"))
        .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
        .is_some_and(|mask| mask & (1 << (number - 1)) != 0)
}

fn watch_signals() {
    let (ready, watching) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let (tell, mut told) = tokio::sync::mpsc::channel(1);
            for kind in [
                SignalKind::hangup(),
                SignalKind::interrupt(),
                SignalKind::terminate(),
            ] {
                let number = kind.as_raw_value();
                if ignored(number) {
                    continue;
                }
                let mut stream = signal(kind).expect("signal");
                let tell = tell.clone();
                tokio::spawn(async move {
                    stream.recv().await;
                    let _ = tell.send(number).await;
                });
            }
            ready.send(()).expect("ready");
            let Some(number) = told.recv().await else {
                return;
            };
            // Held to the end, so that no test starts anything new.
            let live = live();
            for dir in live.iter() {
                if stop(dir) {
                    let _ = fs::remove_dir_all(dir);
                }
            }
            std::process::exit(128 + number);
        });
    });
    watching.recv().expect("signals");
}
