//! Putting `zuisd` together from its options and directories (SERVER-3).

use std::ffi::OsString;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::oneshot;
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{Host, KindTable, TerminalAgent, TerminalEngine};
use zuis_core::{Core, DEFAULT_MAX_MESSAGE, MAX_MESSAGE_CAP};
use zuis_grok::Grok;
use zuis_herdr::{ENGINE, HerdrConfig, HerdrEngine};

use crate::config::{ConfigError, load_profiles};
use crate::home::HomeDirs;
use crate::http::{App, HostRule, Ui, router};
use crate::registry::{ProfileBase, RegistryError, SqliteRegistry};

/// Longer than the longest command, a start.
const DRAIN: Duration = Duration::from_secs(35);

#[derive(Debug, Clone)]
pub struct Options {
    pub listen: SocketAddr,
    pub allow_remote: bool,
    pub herdr_session: String,
    /// Talk to this socket and never start a server.
    pub herdr_socket: Option<PathBuf>,
    pub start_herdr: bool,
    pub max_message: usize,
    /// Serve the web UI from here, not the one built into the program.
    pub web_dir: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 7420)),
            allow_remote: false,
            herdr_session: "default".into(),
            herdr_socket: None,
            start_herdr: true,
            max_message: DEFAULT_MAX_MESSAGE,
            web_dir: None,
        }
    }
}

/// Where zuisd keeps things, after the XDG base directory rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    pub user_home: PathBuf,
    pub config_home: PathBuf,
    /// The database, the lock and the Herdr log.
    pub state: PathBuf,
    /// The homes of bots.
    pub bots: PathBuf,
    /// The config directory variables of zuisd itself, which its bots get too.
    pub config_dirs: Vec<(String, String)>,
}

impl Dirs {
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Result<Self, StartError> {
        // The XDG rules say to ignore a relative path.
        let absolute = |name| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let user_home = absolute("HOME").ok_or(StartError::NoHome)?;
        let base =
            |name, fallback: &str| absolute(name).unwrap_or_else(|| user_home.join(fallback));
        let state = base("XDG_STATE_HOME", ".local/state").join("zuis");
        let config_dirs = kinds(&state)
            .iter()
            .filter_map(|kind| {
                let name = kind.config_dir()?.var;
                Some((name.to_owned(), var(name)?.into_string().ok()?))
            })
            .collect();
        Ok(Self {
            config_home: base("XDG_CONFIG_HOME", ".config"),
            state,
            bots: base("XDG_DATA_HOME", ".local/share").join("zuis/bots"),
            config_dirs,
            user_home,
        })
    }
}

/// The kinds of agent this zuisd knows.
fn kinds(state: &Path) -> KindTable {
    KindTable::new(vec![
        Arc::new(ClaudeCode::new(state.join("sessions"))),
        Arc::new(Grok::new()),
    ])
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("HOME is not set to an absolute path")]
    NoHome,
    #[error(
        "{0} is not a loopback address and there is no auth; \
         pass --allow-remote-without-auth to listen there all the same"
    )]
    Remote(SocketAddr),
    #[error("invalid Herdr session name {0:?}")]
    Session(String),
    #[error("no index.html in --web-dir {0:?}")]
    WebDir(PathBuf),
    #[error("--max-message must be 1 to {MAX_MESSAGE_CAP}")]
    MaxMessage,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    State(#[from] RegistryError),
    #[error("cannot listen on {address}: {source}")]
    Listen {
        address: SocketAddr,
        source: io::Error,
    },
}

fn herdr_config(options: &Options, dirs: &Dirs) -> Result<HerdrConfig, StartError> {
    if let Some(socket) = &options.herdr_socket {
        return Ok(HerdrConfig::socket(socket.clone()));
    }
    let name = &options.herdr_session;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    // It becomes a directory name and an argument.
    if !name.chars().all(plain) || !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err(StartError::Session(name.clone()));
    }
    let config = HerdrConfig::session(name, &dirs.config_home, dirs.state.join("herdr.log"));
    Ok(if options.start_herdr {
        config
    } else {
        config.without_spawn()
    })
}

pub struct Daemon {
    pub address: SocketAddr,
    /// How long a shutdown waits for what is running.
    pub drain: Duration,
    listener: TcpListener,
    app: Arc<App>,
}

/// Does everything that can refuse to start. An engine that is not there does
/// not: it may come later.
pub async fn prepare(options: &Options, dirs: &Dirs) -> Result<Daemon, StartError> {
    if !options.listen.ip().is_loopback() && !options.allow_remote {
        return Err(StartError::Remote(options.listen));
    }
    if !(1..=MAX_MESSAGE_CAP).contains(&options.max_message) {
        return Err(StartError::MaxMessage);
    }
    let ui = match &options.web_dir {
        Some(dir) if !dir.join("index.html").is_file() => {
            return Err(StartError::WebDir(dir.clone()));
        }
        Some(dir) => Ui::Dir(dir.clone()),
        None => Ui::BuiltIn,
    };
    let herdr = herdr_config(options, dirs)?;
    let kinds = kinds(&dirs.state);
    let profiles = load_profiles(
        &dirs.config_home.join("zuis/config.toml"),
        &kinds,
        &dirs.user_home,
    )?;
    let base = ProfileBase {
        fixed: profiles,
        kinds: kinds.clone(),
        user_home: dirs.user_home.clone(),
    };
    let registry = Arc::new(SqliteRegistry::open(&dirs.state, &[ENGINE], base).await?);

    let engine = Arc::new(HerdrEngine::new(herdr));
    match engine.check().await {
        Ok(info) => eprintln!("zuisd: herdr {}", info.version),
        Err(e) => eprintln!("zuisd: herdr not reachable yet: {e}"),
    }

    let listen = |source| StartError::Listen {
        address: options.listen,
        source,
    };
    let listener = TcpListener::bind(options.listen).await.map_err(listen)?;
    let address = listener.local_addr().map_err(listen)?;

    let core = Core::new(
        registry.clone(),
        Arc::new(HomeDirs {
            base: dirs.bots.clone(),
        }),
        registry,
        vec![Arc::new(
            TerminalAgent::new(vec![engine.clone()], kinds).with_host(Host {
                user_home: dirs.user_home.clone(),
                env: dirs.config_dirs.clone(),
            }),
        )],
    )
    .with_max_message(options.max_message);
    let remote = !address.ip().is_loopback();
    let hosts = HostRule::new(address.ip(), address.port(), remote);
    Ok(Daemon {
        address,
        drain: DRAIN,
        listener,
        app: Arc::new(App::new(core, vec![engine], hosts).with_ui(ui)),
    })
}

impl Daemon {
    /// Serves until `shutdown` resolves, then lets running commands finish so
    /// that what they did is stored.
    pub async fn serve(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> io::Result<()> {
        let (stopping, stopped) = oneshot::channel();
        let app = Arc::clone(&self.app);
        let server = axum::serve(self.listener, router(Arc::clone(&self.app)))
            .with_graceful_shutdown(async move {
                shutdown.await;
                app.close_sockets();
                let _ = stopping.send(());
            });
        // A client that never finishes its request must not hold zuisd open.
        let give_up = async {
            match stopped.await {
                Ok(()) => tokio::time::sleep(self.drain).await,
                Err(_) => std::future::pending().await,
            }
        };
        tokio::select! {
            served = server.into_future() => served?,
            () = give_up => {}
        }
        if !self.app.drain(self.drain).await {
            eprintln!("zuisd: gave up waiting for a running command");
        }
        Ok(())
    }
}
