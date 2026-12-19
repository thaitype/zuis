//! A Herdr of the test's own: a session with its own home and XDG directories,
//! so no server of the user is touched. It needs `herdr` (on PATH, or in
//! HERDR_BIN) and `python3`.

#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

/// A program that calls itself `claude`, notes what it is given and leaves on
/// `/exit`.
const STAND_IN: &str = r#"#!/usr/bin/env python3
import ctypes, json, os, re, signal, subprocess, sys, tty, uuid
ctypes.CDLL(None).prctl(15, b"claude", 0, 0, 0)
here = os.path.dirname(os.path.abspath(__file__))
with open(here + "/argv", "a") as f:
    f.write(" ".join(sys.argv[1:]) + "\n")
with open(here + "/env", "w") as f:
    view = "CLAUDE_CODE_DISABLE_AGENT_VIEW"
    f.write(view + "=" + os.environ.get(view, "") + "\n")
tty.setraw(0)
# The size the program really has, after each change.
def sized(*_):
    size = os.get_terminal_size(0)
    with open(here + "/size", "w") as f:
        f.write("%dx%d\n" % (size.columns, size.lines))
signal.signal(signal.SIGWINCH, sized)
sized()
os.write(1, b"stand-in ready\r\n> ")
seen = b""
# Like Claude Code: tell the SessionStart hook which conversation this is, and
# save it once something was said in it.
args = sys.argv[1:]
def value(flag):
    return args[args.index(flag) + 1] if flag in args else None
session = value("--session-id") or value("--resume")
def tell(source):
    settings = value("--settings")
    if not settings or os.path.exists(here + "/no-hook"):
        return
    for group in json.loads(settings)["hooks"]["SessionStart"]:
        for hook in group["hooks"]:
            told = json.dumps({"session_id": session, "source": source})
            subprocess.run(["sh", "-c", hook["command"]], input=told.encode(), check=True)
def append(*records):
    config = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude")
    there = config + "/projects/" + re.sub("[^A-Za-z0-9]", "-", os.getcwd())
    os.makedirs(there, exist_ok=True)
    with open(there + "/" + session + ".jsonl", "a") as f:
        for record in records:
            f.write(json.dumps(record) + "\n")
def said(role, text):
    content = text if role == "user" else [{"type": "text", "text": text}]
    return {"type": role, "message": {"content": content}}
def heard(line):
    global session
    if line == "/clear":
        parent, session = session, str(uuid.uuid4())
        append({"type": "derived-from", "sessions": [{"id": parent, "via": "clear"}]},
               said("user", "<command-name>/clear</command-name>"))
        tell("clear")
    elif line and session:
        append(said("user", line), said("assistant", "heard: " + line))
# The screen of Claude Code 2.1.353 when it offers its fullscreen renderer.
if os.path.exists(here + "/dialog"):
    rule = "\u2500" * 100
    screen = ["\x1b]0;\u2733 Claude Code\x07" + rule,
              "  Try the new fullscreen renderer?",
              "",
              "  \u00b7 Flicker-free output: no more flashing during long responses",
              "  \u00b7 Mouse support: click to move your cursor or expand results",
              "  \u00b7 Selected text auto-copies to your clipboard",
              "",
              "  \u276f 1. Yes, try it",
              "    2. Not now",
              "",
              "  enter to confirm \u00b7 esc to cancel"]
    os.write(1, "\r\n".join(screen).encode())
if session:
    tell("resume" if value("--resume") else "startup")
typed = b""
with open(here + "/input", "ab", buffering=0) as log:
    while b"/exit\r" not in seen:
        data = os.read(0, 65536)
        if not data:
            break
        log.write(data)
        seen = (seen + data)[-64:]
        os.write(1, data.replace(b"\r", b"\r\n> "))
        *lines, typed = (typed + data).split(b"\r")
        for line in lines:
            line = re.sub("\x1b\\[[0-9;]*[~A-Za-z]", "", line.decode(errors="replace"))
            if line != "/exit":
                heard(line.strip())
"#;

fn find_herdr() -> PathBuf {
    if let Some(path) = std::env::var_os("HERDR_BIN") {
        let path = PathBuf::from(path);
        assert!(path.is_file(), "HERDR_BIN is not a file");
        return path;
    }
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("herdr"))
        .find(|p| p.is_file())
        .expect("herdr is needed for this test: put it on PATH or set HERDR_BIN")
}

pub struct Herdr {
    dir: tempfile::TempDir,
    pub program: PathBuf,
    pub session: String,
    /// The whole environment of anything the test runs.
    pub env: Vec<(OsString, OsString)>,
}

impl Herdr {
    pub fn new() -> Self {
        let program = find_herdr();
        // Under /tmp: a socket path may only be about 100 bytes long.
        let dir = tempfile::Builder::new()
            .prefix("zt.")
            .tempdir_in("/tmp")
            .expect("dir");
        let base = dir.path().to_owned();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .subsec_nanos();
        let session = format!("zuis-try-{nanos:08x}");

        let mut env: Vec<(OsString, OsString)> = [
            ("PATH", "/usr/local/bin:/usr/bin:/bin"),
            ("TERM", "xterm-256color"),
            ("LANG", "C.UTF-8"),
            ("SHELL", "/bin/bash"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .to_vec();
        for (key, name) in [
            ("HOME", "h"),
            ("XDG_CONFIG_HOME", "c"),
            ("XDG_RUNTIME_DIR", "r"),
            ("XDG_STATE_HOME", "s"),
            ("XDG_DATA_HOME", "d"),
        ] {
            let path = base.join(name);
            fs::create_dir(&path).expect("dir");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("mode");
            env.push((key.into(), path.into()));
        }
        fs::create_dir(base.join("c/herdr")).expect("dir");
        fs::write(
            base.join("c/herdr/config.toml"),
            "[update]\nversion_check = false\nmanifest_check = false\n\
             [terminal]\ndefault_shell = \"/bin/bash\"\n",
        )
        .expect("config");
        Self {
            dir,
            program,
            session,
            env,
        }
    }

    pub fn base(&self) -> &Path {
        self.dir.path()
    }

    /// Writes the stand-in agent and returns its path. It notes its arguments
    /// in `argv` and its input in `input`, next to itself.
    pub fn stand_in(&self) -> PathBuf {
        let path = self.base().join("claude");
        fs::write(&path, STAND_IN).expect("stand-in");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
        path
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["--session", &self.session])
            .args(args)
            .env_clear()
            .envs(self.env.clone());
        command
    }

    /// A server somebody else started, with variables of its own.
    pub fn serve_with(&self, env: &[(&str, &str)]) -> std::process::Child {
        let mut command = self.command(&["server"]);
        command
            .envs(env.iter().copied())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        command.spawn().expect("herdr server")
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("herdr")
    }
}

impl Drop for Herdr {
    fn drop(&mut self) {
        // Ends the server the test started, and with it its panes. No panic
        // here: a test that already failed would abort.
        let _ = self.command(&["server", "stop"]).output();
    }
}
