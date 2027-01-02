//! The zuis command line. It does nothing zuisd does not: each command is a
//! request or two to its HTTP API.
//!
//! Exit codes: @ref CLI-1.

mod address;
mod output;
mod prompt;
mod run;
mod token;
mod unix;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Run and talk to agent bots through zuisd.
#[derive(Parser)]
#[command(name = "zuis", version)]
pub struct Args {
    /// Address of zuisd. Without it: the one zuisd wrote in its home
    /// (ZUIS_HOME), else http://127.0.0.1:7420.
    #[arg(long, global = true, env = "ZUIS_URL")]
    pub url: Option<String>,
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
        /// Where the bot runs. `local` is this machine, as you, with no sandbox.
        #[arg(long, value_parser = ["local", "docker"], default_value = "local")]
        runtime: String,
    },
    /// Start the agent of a bot.
    Start {
        name: String,
        /// Sent once the agent is ready, or `-` to read it from standard input.
        message: Option<String>,
        /// Resume the conversation of the last start.
        #[arg(long = "continue", conflicts_with = "session")]
        resume: bool,
        /// Resume this conversation of the bot's home.
        #[arg(long, value_name = "ID")]
        session: Option<String>,
    },
    /// Stop the agent of a bot.
    Stop { name: String },
    /// End the turn under way, with the key of the bot's agent. The agent
    /// stays, and what waits for the bot is still typed.
    Interrupt { name: String },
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
        #[command(flatten)]
        how: How,
    },
    /// Print the send log: the messages sent to bots, the newest last.
    Logs {
        /// Only messages to this bot.
        #[arg(long)]
        bot: Option<String>,
        /// Only messages from this bot.
        #[arg(long)]
        from_bot: Option<String>,
        /// Only these kinds of sender: person, program and bot, joined by commas.
        #[arg(long, value_name = "KINDS")]
        sender: Option<String>,
        /// How many rows, 1 to 1000. The default is 50.
        #[arg(short = 'n', value_name = "ROWS")]
        rows: Option<u32>,
        /// Then keep printing new messages, until stopped.
        #[arg(long)]
        follow: bool,
    },
    /// The messages that wait for a bot until it is ready.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Queue {
        #[arg(required = true)]
        name: Option<String>,
        #[command(subcommand)]
        action: Option<QueueAction>,
    },
    /// Show the screen of a bot.
    Peek {
        name: String,
        /// Number of lines.
        #[arg(short = 'n', default_value_t = 80)]
        lines: u16,
    },
    /// Press keys: Enter, Escape, Tab, BackTab (Shift+Tab), Up, Down, Left,
    /// Right, Backspace, Delete, Home, End, PageUp, PageDown, Insert, F1 to
    /// F12, C-a to C-z, M-x (Alt, also with Enter, Backspace and the arrows)
    /// or single characters.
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
    /// What a bot needs to know about zuis: messages, bots, logs. It needs no
    /// zuisd and no token.
    Guide {
        /// A topic; none lists them.
        topic: Option<String>,
    },
    /// How zuisd authenticates.
    #[command(subcommand)]
    Auth(AuthAction),
    /// Machine clients of zuisd, such as scripts and this command.
    #[command(subcommand)]
    Client(ClientAction),
}

/// How a message reaches a bot that works. With none, as the bot was started.
#[derive(clap::Args)]
#[group(multiple = false)]
pub struct How {
    /// Wait until the bot is ready.
    #[arg(long)]
    queue: bool,
    /// Type it into the turn under way, where the bot can take that.
    #[arg(long)]
    steer: bool,
    /// Stop the turn under way and type it.
    #[arg(long)]
    now: bool,
}

impl How {
    pub fn mode(&self) -> Option<&'static str> {
        [
            (self.queue, "queue"),
            (self.steer, "steer"),
            (self.now, "now"),
        ]
        .into_iter()
        .find_map(|(set, mode)| set.then_some(mode))
    }
}

#[derive(Subcommand)]
pub enum QueueAction {
    /// Delete a waiting message, or with --all every one.
    Rm {
        name: String,
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        id: Option<i64>,
        #[arg(long)]
        all: bool,
    },
    /// Move a waiting message before another, or without --before to the end.
    Move {
        name: String,
        id: i64,
        #[arg(long, value_name = "ID")]
        before: Option<i64>,
    },
}

#[derive(Subcommand)]
pub enum AuthAction {
    /// Whether auth is on, which ways, and which client this is.
    Status,
    /// Get a new setup code from zuisd: it sets a new password in the browser.
    SetupCode,
    /// Change the instance password. The current and the new one are read from
    /// standard input, one line each, or from files.
    Password {
        /// A file whose first line is the current password.
        #[arg(long, value_name = "FILE")]
        current_file: Option<std::path::PathBuf>,
        /// A file whose first line is the new password.
        #[arg(long, value_name = "FILE")]
        new_file: Option<std::path::PathBuf>,
    },
    /// End every browser session.
    SignOutAll,
    /// Print the audit log, newest first.
    Log {
        /// How many rows, 1 to 1000. The default is 50.
        #[arg(short = 'n', value_name = "ROWS")]
        rows: Option<u32>,
    },
}

#[derive(Subcommand)]
pub enum ClientAction {
    /// Make a client. Its secret is shown once.
    Add {
        /// 1 to 32 characters of a-z, 0-9 and -, starting with a letter.
        name: String,
    },
    /// List clients, without their secrets.
    Ls,
    /// Turn a client off. Its tokens stop working.
    Disable { name: String },
    /// Turn a client on.
    Enable { name: String },
    /// Give a client a new secret, shown once. Its old tokens stop working.
    Rotate { name: String },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // clap itself exits with 2 on bad arguments.
    ExitCode::from(run::run(Args::parse()).await)
}
