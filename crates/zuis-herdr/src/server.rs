//! Starting a Herdr server (HERDR-3). zuis never stops one: stopping it ends
//! every agent inside.

use std::ffi::OsString;
use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;

use crate::config::HerdrConfig;

/// The environment a server gets when none is given: ours without the variables
/// Herdr sets in its panes, which would point the new server's clients at the
/// pane zuisd was started from. Panes inherit what is left.
pub(crate) fn inherited(
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    vars.filter(|(key, _)| !key.to_string_lossy().starts_with("HERDR_"))
        .collect()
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
    let env = config
        .env
        .clone()
        .unwrap_or_else(|| inherited(std::env::vars_os()));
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
mod tests {
    use super::*;

    #[test]
    fn t16_a_server_does_not_get_the_pane_variables() {
        let vars = ["HERDR_ENV", "HERDR_SOCKET_PATH", "PATH", "MY_HERDR_X"]
            .map(|k| (OsString::from(k), OsString::from("1")));
        let kept: Vec<_> = inherited(vars.into_iter())
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(kept, ["PATH", "MY_HERDR_X"]);
    }
}
