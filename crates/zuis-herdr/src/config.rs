use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Which Herdr server to talk to, and how to start it.
#[derive(Debug, Clone)]
pub struct HerdrConfig {
    pub(crate) socket: PathBuf,
    /// The session to start a server for; `None` never starts one.
    pub(crate) spawn: Option<String>,
    pub(crate) program: PathBuf,
    #[allow(dead_code)] // used once servers are started
    pub(crate) log: PathBuf,
    pub(crate) env: Option<Vec<(OsString, OsString)>>,
    pub(crate) timeout: Duration,
    pub(crate) shell_wait: Duration,
}

impl HerdrConfig {
    fn new(socket: PathBuf, spawn: Option<String>, log: PathBuf) -> Self {
        Self {
            socket,
            spawn,
            program: "herdr".into(),
            log,
            env: None,
            timeout: Duration::from_secs(5),
            shell_wait: Duration::from_secs(5),
        }
    }

    /// A named session under `config_home` (`$XDG_CONFIG_HOME`), started when
    /// needed, with its output in `log`.
    pub fn session(name: &str, config_home: &Path, log: PathBuf) -> Self {
        let herdr = config_home.join("herdr");
        // Herdr keeps the session called "default" at the top level.
        let dir = match name {
            "default" => herdr,
            _ => herdr.join("sessions").join(name),
        };
        Self::new(dir.join("herdr.sock"), Some(name.to_owned()), log)
    }

    /// A server somebody else runs. It is never started from here, because a
    /// socket path does not say which session it belongs to.
    pub fn socket(path: PathBuf) -> Self {
        Self::new(path, None, PathBuf::new())
    }

    /// Leaves starting the server to the user.
    pub fn without_spawn(mut self) -> Self {
        self.spawn = None;
        self
    }

    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = program;
        self
    }

    /// Replaces the whole environment of a started server. Its panes inherit it.
    pub fn with_env(mut self, env: Vec<(OsString, OsString)>) -> Self {
        self.env = Some(env);
        self
    }

    /// How long to wait for one answer.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// How long a new pane may take to show its shell.
    pub fn with_shell_wait(mut self, wait: Duration) -> Self {
        self.shell_wait = wait;
        self
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket
    }
}
