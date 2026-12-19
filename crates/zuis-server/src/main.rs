//! The zuis daemon.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tokio::signal::unix::{SignalKind, signal};
use zuis_core::DEFAULT_MAX_MESSAGE;
use zuis_server::daemon::{Dirs, Options, prepare};
use zuis_server::http::openapi;

/// Run and talk to agent bots. There is no auth: anyone who can reach the
/// address can drive every bot.
#[derive(Parser)]
#[command(name = "zuisd", version)]
struct Args {
    #[command(subcommand)]
    command: Option<Action>,
    /// Address to serve on.
    #[arg(long, default_value = "127.0.0.1:7420")]
    listen: SocketAddr,
    /// Needed to listen on an address that is not loopback.
    #[arg(long)]
    allow_remote_without_auth: bool,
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
    let options = Options {
        listen: args.listen,
        allow_remote: args.allow_remote_without_auth,
        herdr_session: args.herdr_session,
        herdr_socket: args.herdr_socket,
        start_herdr: !args.no_start_herdr,
        max_message: args.max_message,
        web_dir: args.web_dir,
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
