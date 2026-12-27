//! Starting a Herdr server (@ref HERDR-3). zuis never stops one: stopping it ends
//! every agent inside.

use std::ffi::OsString;
use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;

use crate::config::HerdrConfig;

/// The variables no `herdr` process of ours gets: those Herdr sets in its panes,
/// which would point the new server's clients at the pane zuisd was started
/// from, and the auth ones, so no secret reaches a bot (@ref HERDR-3, @ref SERVER-5).
/// `ZUIS_BOT` is withheld as well, by its whole name.
const WITHHELD: [&str; 3] = ["HERDR_", "ZUIS_AUTH_", "ZUIS_CLIENT_"];

/// `ZUIS_BOT` is the name of one bot, and zuis sets it at each start. One that
/// zuisd got from the bot it runs in must not reach the panes of the others.
const WITHHELD_EXACT: [&str; 1] = ["ZUIS_BOT"];

/// `vars` without the withheld ones. Panes inherit what is left.
pub(crate) fn inherited(
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    vars.filter(|(key, _)| {
        let key = key.to_string_lossy();
        !WITHHELD.iter().any(|prefix| key.starts_with(prefix)) && !WITHHELD_EXACT.contains(&&*key)
    })
    .collect()
}

/// The environment of a `herdr` process: the one the caller gave or ours, and
/// either way without the withheld variables.
pub(crate) fn environment(config: &HerdrConfig) -> Vec<(OsString, OsString)> {
    match &config.env {
        Some(given) => inherited(given.iter().cloned()),
        None => inherited(std::env::vars_os()),
    }
}

/// Starts `herdr --session <name> server` in its own OS session, so it lives on
/// after zuisd and its terminal are gone.
pub(crate) fn spawn(config: &HerdrConfig, session: &str) -> io::Result<()> {
    if let Some(dir) = config.log.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&config.log)?;
    let env = environment(config);
    let mut command = Command::new(&config.program);
    command
        .args(["--session", session, "server"])
        .env_clear()
        .envs(env)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // SAFETY: the closure runs in the child between fork and exec, where only
    // async-signal-safe calls are allowed. setsid is one, and reading the
    // error number does not allocate.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let mut child = command.spawn()?;
    // Reaps it if it exits while we live, as a second server does at once.
    thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/server.rs"]
mod tests;
