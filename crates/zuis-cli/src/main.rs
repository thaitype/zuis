//! The zuis command line. It does nothing zuisd does not: each command is a
//! request or two to its HTTP API.
//!
//! Exit codes: 0 done, 1 zuisd refused, 2 bad arguments, 3 zuisd not reached,
//! 4 a message or keys may or may not have arrived.

mod output;
mod run;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Run and talk to agent bots through zuisd.
#[derive(Parser)]
#[command(name = "zuis", version)]
pub struct Args {
    /// Address of zuisd.
    #[arg(
        long,
        global = true,
        env = "ZUIS_URL",
        default_value = "http://127.0.0.1:7420"
    )]
    pub url: String,
    /// Print what zuisd answers, as JSON.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Action,
}

#[derive(Subcommand)]
pub enum Action {
    /// Make a new bot with a home of its own.
    Create {
        name: String,
        #[arg(long)]
        profile: String,
        /// An empty or missing directory. The default is chosen by zuisd.
        #[arg(long)]
        home: Option<std::path::PathBuf>,
    },
    /// Start the agent of a bot.
    Start {
        name: String,
        /// Resume the conversation of the last start.
        #[arg(long = "continue")]
        resume: bool,
    },
    /// Stop the agent of a bot.
    Stop { name: String },
    /// Forget a bot. Its home is kept.
    Rm {
        name: String,
        /// Stop it first if it is running.
        #[arg(long)]
        force: bool,
    },
    /// List bots.
    Ls {
        /// Only names that contain this.
        #[arg(long)]
        search: Option<String>,
    },
    /// Type a message to a bot and submit it.
    Send {
        name: String,
        /// The message, or `-` to read it from standard input.
        text: String,
    },
    /// Show the screen of a bot.
    Peek {
        name: String,
        /// Number of lines.
        #[arg(short = 'n', default_value_t = 80)]
        lines: u16,
    },
    /// Press keys: Enter, Escape, Tab, Up, Down, Left, Right, Backspace, C-c,
    /// C-d or single characters.
    Keys {
        name: String,
        #[arg(required = true)]
        keys: Vec<String>,
        /// Refuse if the bot was started again since this epoch. The default
        /// is the epoch it has now.
        #[arg(long)]
        epoch: Option<u32>,
    },
    /// List the profiles a bot can be made from.
    Profiles,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // clap itself exits with 2 on bad arguments.
    ExitCode::from(run::run(Args::parse()).await)
}
