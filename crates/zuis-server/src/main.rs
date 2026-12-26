//! The zuis daemon.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tokio::signal::unix::{SignalKind, signal};
use zuis_core::DEFAULT_MAX_MESSAGE;
use zuis_server::auth::config::parse;
use zuis_server::daemon::{Dirs, Options, logs_warn_size, prepare};
use zuis_server::http::openapi;

/// Run and talk to agent bots. Every call needs a token, unless `ZUIS_AUTH=false`
/// on a loopback address (the `ZUIS_AUTH_*` variables).
#[derive(Parser)]
#[command(name = "zuisd", version)]
struct Args {
    #[command(subcommand)]
    command: Option<Action>,
    /// Address to serve on.
    #[arg(long, default_value = "127.0.0.1:7420")]
    listen: SocketAddr,
    /// Herdr session that holds the bots.
    #[arg(long, default_value = "default")]
    herdr_session: String,
    /// Herdr API socket to use instead. No server is started for it.
    #[arg(long, conflicts_with = "herdr_session")]
    herdr_socket: Option<PathBuf>,
    /// Never start a Herdr server.
    #[arg(long)]
    no_start_herdr: bool,
    /// Largest message in bytes.
    #[arg(long, default_value_t = DEFAULT_MAX_MESSAGE)]
    max_message: usize,
    /// Serve the web UI from this directory, not the one built into zuisd.
    #[arg(long)]
    web_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Action {
    /// Print the OpenAPI document.
    Openapi,
}

async fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let vars = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value)))
        .filter(|(name, _)| name.starts_with("ZUIS_"))
        .map(|(name, value)| (name, value.to_string_lossy().into_owned()));
    let auth = parse(vars, args.listen)?;
    for warning in &auth.warnings {
        eprintln!("zuisd: warning: {warning}");
    }
    let options = Options {
        auth: auth.config,
        listen: args.listen,
        herdr_session: args.herdr_session,
        herdr_socket: args.herdr_socket,
        start_herdr: !args.no_start_herdr,
        max_message: args.max_message,
        logs_warn_size: logs_warn_size(std::env::var("ZUIS_LOGS_WARN_SIZE").ok().as_deref())?,
        web_dir: args.web_dir,
        docker: zuis_docker::DockerConfig {
            host: std::env::var("DOCKER_HOST").ok(),
            prefix: std::env::var("ZUIS_DOCKER_PREFIX").ok(),
            image: std::env::var("ZUIS_DOCKER_IMAGE").ok(),
            docker_runtime: std::env::var("ZUIS_DOCKER_RUNTIME").ok(),
            timeout: None,
        },
    };
    let dirs = Dirs::from_env(|name| std::env::var_os(name))?;
    let daemon = prepare(&options, &dirs).await?;
    // Set up before saying we listen, so a signal sent right after is caught.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    println!("zuisd listening on http://{}", daemon.address);
    daemon
        .serve(async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
        })
        .await?;
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    if let Some(Action::Openapi) = args.command {
        print!("{}", openapi());
        return ExitCode::SUCCESS;
    }
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("zuisd: {e}");
            ExitCode::FAILURE
        }
    }
}
