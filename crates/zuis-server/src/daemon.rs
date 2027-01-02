//! Putting `zuisd` together from its options and directories (@ref SERVER-3).

use std::ffi::OsString;
use std::io;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::oneshot;
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{Host, KindTable, TerminalAgent, TerminalEngine};
use zuis_core::{BotRegistry, Core, DEFAULT_MAX_MESSAGE, MAX_MESSAGE_CAP, RuntimeSet, SendQueue};
use zuis_grok::Grok;
use zuis_herdr::{ENGINE, HerdrConfig, HerdrEngine};

use crate::auth::config::{AuthConfig, ConfigError, OidcConfig, PublicUrl, SecretSource};
use crate::auth::files::{FileError, read_secret_file, write_url_file};
use crate::auth::oidc::Oidc;
use crate::auth::oidc::idp::{FILE as JWKS_FILE, Idp, Pacing, Settings as IdpSettings, keep_fresh};
use crate::auth::{Auth, start_local};
use crate::config::{ConfigError as ProfilesError, load_profiles, load_tries_per_minute};
use crate::home::HomeDirs;
use crate::http::{App, HostRule, Ui, router};
use crate::local::LocalRuntime;
use crate::logs::Logs;
use crate::migrate::{MoveError, Moves, move_files};
use crate::queue::Queue;
use crate::registry::{ProfileBase, RegistryError, SqliteRegistry};

/// Longer than the longest command, a start.
const DRAIN: Duration = Duration::from_secs(35);

#[derive(Debug, Clone)]
pub struct Options {
    pub listen: SocketAddr,
    /// The auth variables, read once (@ref SERVER-9).
    pub auth: AuthConfig,
    pub herdr_session: String,
    /// Talk to this socket and never start a server.
    pub herdr_socket: Option<PathBuf>,
    pub start_herdr: bool,
    pub max_message: usize,
    /// The size of `zuis.db` above which each new message logs a warning; 0 is
    /// off (`ZUIS_LOGS_WARN_SIZE`, @ref SERVER-9).
    pub logs_warn_size: u64,
    /// Serve the web UI from here, not the one built into the program.
    pub web_dir: Option<PathBuf>,
    /// `DOCKER_HOST` and `ZUIS_DOCKER_*` (@ref SERVER-9).
    pub docker: zuis_docker::DockerConfig,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 7420)),
            auth: AuthConfig::default(),
            herdr_session: "default".into(),
            herdr_socket: None,
            start_herdr: true,
            max_message: DEFAULT_MAX_MESSAGE,
            logs_warn_size: DEFAULT_LOGS_WARN_SIZE,
            web_dir: None,
            docker: zuis_docker::DockerConfig::default(),
        }
    }
}

/// 1 GiB.
pub const DEFAULT_LOGS_WARN_SIZE: u64 = 1 << 30;

/// `ZUIS_LOGS_WARN_SIZE`: a whole number with an optional `K`, `M` or `G`
/// (times 1024; `KB`, `KiB` and the like read the same, in any case). `None`
/// reads as the default.
pub fn logs_warn_size(value: Option<&str>) -> Result<u64, StartError> {
    let Some(text) = value else {
        return Ok(DEFAULT_LOGS_WARN_SIZE);
    };
    parse_size(text).ok_or_else(|| StartError::Variable {
        name: "ZUIS_LOGS_WARN_SIZE",
        reason: format!("{text:?} is not a whole number with an optional K, M or G"),
    })
}

fn parse_size(text: &str) -> Option<u64> {
    let digits = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let times: u64 = match unit.to_ascii_lowercase().as_str() {
        "" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        _ => return None,
    };
    number.parse::<u64>().ok()?.checked_mul(times)
}

/// Where zuisd keeps things (@ref SERVER-3): under `ZUIS_HOME`, and the socket of
/// Herdr under `XDG_CONFIG_HOME`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    pub user_home: PathBuf,
    /// `ZUIS_HOME`, or `~/.zuis`.
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`: it places the socket of Herdr (@ref HERDR-3) and nothing
    /// else of zuisd.
    pub config_home: PathBuf,
    /// `node/config`: `config.toml`.
    pub config: PathBuf,
    /// `node/state`: the database, the lock, the keys, the client file.
    pub state: PathBuf,
    /// `node/bots`: the homes of new bots.
    pub bots: PathBuf,
    /// Where 0.5 kept its files, to be moved into the two above.
    pub old: Moves,
    /// The config directory variables of zuisd itself, which its bots get too.
    pub config_dirs: Vec<(String, String)>,
}

impl Dirs {
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Result<Self, StartError> {
        let absolute = |name| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let user_home = absolute("HOME").ok_or(StartError::NoHome)?;
        let home = match var("ZUIS_HOME") {
            None => user_home.join(".zuis"),
            Some(path) if Path::new(&path).is_absolute() => PathBuf::from(path),
            Some(path) => {
                return Err(StartError::Variable {
                    name: "ZUIS_HOME",
                    reason: format!("{path:?} is not an absolute path"),
                });
            }
        };
        let node = home.join("node");
        let state = node.join("state");
        // The rules of 0.5: a relative path is ignored.
        let base =
            |name, fallback: &str| absolute(name).unwrap_or_else(|| user_home.join(fallback));
        let config_home = base("XDG_CONFIG_HOME", ".config");
        let old = Moves {
            old_config: config_home.join("zuis"),
            old_state: base("XDG_STATE_HOME", ".local/state").join("zuis"),
            config: node.join("config"),
            state: state.clone(),
        };
        let config_dirs = kinds()
            .iter()
            .filter_map(|kind| {
                let name = kind.config_dir()?.var;
                Some((name.to_owned(), var(name)?.into_string().ok()?))
            })
            .collect();
        Ok(Self {
            home,
            config_home,
            config: node.join("config"),
            state,
            bots: node.join("bots"),
            old,
            config_dirs,
            user_home,
        })
    }
}

/// `ZUIS_URL` and `ZUIS_HOME` for the bots (@ref CORE-8): where this zuisd answers,
/// and its home.
pub fn bot_env(address: SocketAddr, home: &Path) -> Vec<(String, String)> {
    vec![
        ("ZUIS_URL".to_owned(), machine_url(address)),
        ("ZUIS_HOME".to_owned(), home.display().to_string()),
    ]
}

/// Where this zuisd answers, as the machine itself reaches it. An address that
/// takes any local one is reached by the loopback of its kind.
fn machine_url(address: SocketAddr) -> String {
    let host = match address.ip() {
        std::net::IpAddr::V4(ip) if ip.is_unspecified() => "127.0.0.1".to_owned(),
        std::net::IpAddr::V6(ip) if ip.is_unspecified() => "[::1]".to_owned(),
        std::net::IpAddr::V4(ip) => ip.to_string(),
        std::net::IpAddr::V6(ip) => format!("[{ip}]"),
    };
    format!("http://{host}:{}", address.port())
}

/// The kinds of agent this zuisd knows.
fn kinds() -> KindTable {
    KindTable::new(vec![Arc::new(ClaudeCode::new()), Arc::new(Grok::new())])
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("cannot read the queue: {0}")]
    Queue(String),
    #[error("HOME is not set to an absolute path")]
    NoHome,
    #[error("{name}: {reason}")]
    Variable { name: &'static str, reason: String },
    #[error("moving the files of 0.5: {0}")]
    Move(#[from] MoveError),
    #[error(transparent)]
    Auth(#[from] ConfigError),
    #[error("invalid Herdr session name {0:?}")]
    Session(String),
    #[error(transparent)]
    AddressFile(#[from] FileError),
    #[error("no index.html in --web-dir {0:?}")]
    WebDir(PathBuf),
    #[error("--max-message must be 1 to {MAX_MESSAGE_CAP}")]
    MaxMessage,
    #[error(transparent)]
    Config(#[from] ProfilesError),
    #[error(transparent)]
    State(#[from] RegistryError),
    #[error(transparent)]
    Runner(#[from] crate::runner::ListenError),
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

/// What zuisd says of a runtime at every start (@ref CORE-12), in the words of the
/// line `docker` has for its own user.
pub fn runtime_line(facts: &zuis_core::RuntimeFacts) -> String {
    use zuis_core::Availability;
    let can = match &facts.availability {
        Availability::Available => "available".to_owned(),
        Availability::Unavailable(why) => format!("unavailable ({why})"),
    };
    let sandbox = if facts.sandboxed {
        "sandboxed"
    } else {
        "not sandboxed"
    };
    let uid = facts
        .run_as
        .uid
        .map_or_else(|| "unknown".to_owned(), |u| u.to_string());
    let same = match facts.run_as.same_user {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    format!(
        "runtime {}: {can}, {sandbox}, bots run as uid {uid}, user namespace {}, same user as zuisd: {same}",
        facts.name,
        zuis_docker::namespace_name(facts.run_as.user_namespace)
    )
}

pub struct Daemon {
    pub address: SocketAddr,
    /// How long a shutdown waits for what is running.
    pub drain: Duration,
    listener: TcpListener,
    app: Arc<App>,
    /// The socket of runners, and what serves it.
    runners: Runners,
    hub: Arc<crate::runner::RunnerHub>,
}

struct Runners {
    listener: Option<crate::runner::RunnerListener>,
    hub: Arc<crate::runner::RunnerHub>,
    tokens: Arc<crate::tokens::RunnerTokenStore>,
}

/// The identity provider: its secret is read, the keys of the JWKS file are
/// loaded, and one fetch is tried. A provider that does not answer does not stop
/// zuisd: it is tried again in the background (@ref SERVER-7).
async fn start_oidc(
    config: &OidcConfig,
    public: &PublicUrl,
    state: &Path,
) -> Result<Arc<Oidc>, StartError> {
    let secret = match &config.secret {
        SecretSource::Plain(secret) => secret.clone(),
        SecretSource::File(path) => read_secret_file(Path::new(path)).map_err(|e| {
            StartError::Auth(ConfigError {
                variable: "ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE".into(),
                reason: e.to_string(),
            })
        })?,
    };
    let idp = Arc::new(Idp::new(
        IdpSettings {
            issuer: config.issuer.clone(),
            client_id: config.client_id.clone(),
            client_secret: secret,
            audience: config.audience.clone(),
            redirect_uri: format!("{}/v1/auth/oidc/callback", public.text),
        },
        Some(state.join(JWKS_FILE)),
    ));
    idp.load_file();
    let answered = match idp.refresh().await {
        Ok(()) => true,
        Err(e) => {
            eprintln!(
                "zuisd: warning: the identity provider does not answer ({e}); the local ways \
                 work, and zuisd tries again"
            );
            false
        }
    };
    tokio::spawn(keep_fresh(Arc::clone(&idp), answered, Pacing::default()));
    Ok(Arc::new(Oidc::new(idp)))
}

/// Does everything that can refuse to start. An engine that is not there does
/// not: it may come later.
pub async fn prepare(options: &Options, dirs: &Dirs) -> Result<Daemon, StartError> {
    prepare_as(options, dirs, rustix::process::geteuid().as_raw()).await
}

/// For tests: what the core gets in place of the engine and the queue.
#[doc(hidden)]
pub struct Wrap {
    pub engine: fn(Arc<dyn TerminalEngine>) -> Arc<dyn TerminalEngine>,
    pub queue: fn(Arc<dyn SendQueue>) -> Arc<dyn SendQueue>,
}

impl Default for Wrap {
    fn default() -> Self {
        Self {
            engine: |engine| engine,
            queue: |queue| queue,
        }
    }
}

/// [`prepare`] for a zuisd that runs as `owner`: the user whose folders it may
/// make private.
pub async fn prepare_as(options: &Options, dirs: &Dirs, owner: u32) -> Result<Daemon, StartError> {
    prepare_wrapped(options, dirs, owner, Wrap::default()).await
}

#[doc(hidden)]
pub async fn prepare_wrapped(
    options: &Options,
    dirs: &Dirs,
    owner: u32,
    wrap: Wrap,
) -> Result<Daemon, StartError> {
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
    move_files(&dirs.old, &mut |line| eprintln!("zuisd: {line}"))?;
    let kinds = kinds();
    let config_file = dirs.config.join("config.toml");
    let profiles = load_profiles(&config_file, &kinds, &dirs.user_home)?;
    let tries_per_minute = load_tries_per_minute(&config_file)?;
    let base = ProfileBase {
        fixed: profiles,
        kinds: kinds.clone(),
        user_home: dirs.user_home.clone(),
    };
    let registry = Arc::new(SqliteRegistry::open(&dirs.state, &[ENGINE], base).await?);
    // The key and the client are made even with auth off, so that turning it
    // on needs nothing else.
    let local = start_local(&registry.db(), &dirs.state).await?;
    for note in &local.notes {
        eprintln!("zuisd: {note}");
    }
    let homes = HomeDirs {
        base: dirs.bots.clone(),
        user_home: Some(dirs.user_home.clone()),
        protected: vec![dirs.config.clone(), dirs.state.clone()],
    };
    for binding in BotRegistry::list(&*registry) {
        if !homes.allowed(&binding.home) {
            eprintln!(
                "zuisd: warning: the home of bot {} ({}) holds or lies inside what zuisd keeps \
                 secret, so the bot can read it; make the bot again with another home",
                binding.bot,
                binding.home.display()
            );
        }
    }
    let mut auth = if options.auth.enabled {
        Auth::on(local.key, registry.db())
    } else {
        Auth::off(registry.db())
    }
    .with_state(dirs.state.clone())
    .with_insecure_http(options.auth.allow_insecure_http)
    .with_local(options.auth.local)
    .with_tries_per_minute(tries_per_minute);
    if let (true, Some(config), Some(public)) = (
        options.auth.enabled,
        &options.auth.oidc,
        &options.auth.public_url,
    ) {
        auth = auth.with_oidc(start_oidc(config, public, &dirs.state).await?);
    }
    // While no password is set, a browser needs this code to set one.
    let code = auth
        .start_setup(std::time::Instant::now())
        .await
        .map_err(|e| {
            StartError::Auth(ConfigError {
                variable: "setup code".into(),
                reason: e.message,
            })
        })?;
    if let Some(code) = code {
        eprintln!(
            "zuisd: no password is set. The setup code is {code}; it works once, for 30 minutes"
        );
    }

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
    let hub = crate::runner::RunnerHub::new(crate::runner::Timing::default());
    // The socket of runners needs a private state folder. One that can be made
    // so is; one that cannot leaves zuisd without the socket, and every runtime
    // with a runner says why. Local bots work as before.
    let runner_listener =
        match crate::runner::RunnerListener::tighten(&dirs.state, owner).and_then(|note| {
            crate::runner::RunnerListener::bind(&dirs.state).map(|listener| (note, listener))
        }) {
            Ok((note, listener)) => {
                if let Some(note) = note {
                    eprintln!("zuisd: {note}");
                }
                Some(listener)
            }
            Err(why) => {
                let why = format!("{why}, so no runner can connect");
                eprintln!("zuisd: runtimes with a runner are unavailable: {why}");
                hub.set_off(why);
                None
            }
        };
    let tokens = Arc::new(registry.runner_tokens());
    let address = listener.local_addr().map_err(listen)?;
    // With auth off too: `zuis` needs only `ZUIS_HOME` (@ref SERVER-11).
    // A folder that could not be made private above stays as it is, and zuisd
    // starts without the file.
    if std::fs::metadata(&dirs.state).is_ok_and(|m| m.permissions().mode() & 0o077 == 0) {
        for note in write_url_file(&dirs.state, &machine_url(address))? {
            eprintln!("zuisd: {note}");
        }
    } else {
        eprintln!(
            "zuisd: {} is open to others, so the address of zuisd is not written in it",
            dirs.state.display()
        );
    }

    let logs = Arc::new(Logs::new(registry.db(), options.logs_warn_size));
    let local_runtime = LocalRuntime::new(
        vec![(wrap.engine)(engine.clone())],
        Arc::new(homes),
        dirs.state.join("sessions"),
    );
    // Docker that does not answer, or no image, make the runtime unavailable; zuisd starts.
    let docker_runtime = zuis_docker::DockerRuntime::new(
        options.docker.clone(),
        rustix::process::geteuid().as_raw(),
        dirs.state.clone(),
        hub.clone(),
    )
    .await;
    let runtimes = Arc::new(RuntimeSet::new(vec![
        Arc::new(local_runtime),
        Arc::new(docker_runtime),
    ]));
    // One line per runtime, always, at the normal level: how a node is set up decides what it
    // says (@ref CORE-12).
    for facts in runtimes.facts() {
        eprintln!("zuisd: {}", runtime_line(&facts));
    }
    let settings = registry.clone();
    let queue_db = registry.db();
    let core = Core::new(
        registry.clone(),
        runtimes.clone(),
        registry,
        vec![Arc::new(
            TerminalAgent::new(runtimes, kinds)
                .with_host(Host {
                    user_home: dirs.user_home.clone(),
                    env: dirs.config_dirs.clone(),
                })
                .with_defaults(bot_env(address, &dirs.home))
                .with_settings(settings.clone())
                .with_runner_tokens(tokens.clone()),
        )],
    )
    .with_max_message(options.max_message)
    .with_send_log(logs.clone())
    .with_settings(settings)
    .with_queue((wrap.queue)(Arc::new(Queue::new(queue_db))))
    .with_say(|line| eprintln!("zuisd: {line}"));
    let public = options.auth.public_url.as_ref();
    let hosts = if options.auth.enabled {
        HostRule::any()
    } else {
        HostRule::loopback(address.port())
    };
    let app = Arc::new(
        App::new(core, vec![engine], hosts, auth, logs)
            .with_public_url(public.map(|p| p.text.clone()))
            .with_ui(ui),
    );
    hub.set_sender(app.clone());
    // Before any request: what was being typed when zuisd ended is uncertain.
    app.start_queue()
        .await
        .map_err(|e| StartError::Queue(e.message))?;
    Ok(Daemon {
        address,
        drain: DRAIN,
        listener,
        app,
        hub: hub.clone(),
        runners: Runners {
            listener: runner_listener,
            hub,
            tokens,
        },
    })
}

impl Daemon {
    /// The runners' side of this node. It says why there is none, if so.
    pub fn runner_hub(&self) -> Arc<crate::runner::RunnerHub> {
        self.hub.clone()
    }

    /// Serves until `shutdown` resolves, then lets running commands finish so
    /// that what they did is stored.
    pub async fn serve(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> io::Result<()> {
        let (stopping, stopped) = oneshot::channel();
        let app = Arc::clone(&self.app);
        let Runners {
            listener,
            hub,
            tokens,
        } = self.runners;
        let runners = listener.map(|listener| tokio::spawn(listener.serve(hub, tokens)));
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
        if let Some(runners) = runners {
            runners.abort();
        }
        if !self.app.drain(self.drain).await {
            eprintln!("zuisd: gave up waiting for a running command");
        }
        Ok(())
    }
}
