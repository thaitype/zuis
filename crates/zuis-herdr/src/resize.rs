//! The size of a pane. The socket API cannot set it, so this is the one thing
//! done with the `herdr` command (measured on 0.9.5).

use std::process::Stdio;

use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use zuis_core::PaneSize;
use zuis_core::terminal::EngineError;

use crate::config::HerdrConfig;
use crate::server::inherited;

/// The last line of `terminal session control`.
#[derive(Deserialize)]
struct Closed {
    #[serde(rename = "type")]
    kind: String,
    reason: String,
}

/// Takes control of the terminal at `size` and lets go at once; the size stays.
pub(crate) async fn once(
    config: &HerdrConfig,
    terminal: &str,
    size: PaneSize,
) -> Result<(), EngineError> {
    let mut env = config
        .env
        .clone()
        .unwrap_or_else(|| inherited(std::env::vars_os()));
    env.retain(|(key, _)| key != "HERDR_SOCKET_PATH");
    env.push(("HERDR_SOCKET_PATH".into(), config.socket.clone().into()));
    let (cols, rows) = (size.cols.to_string(), size.rows.to_string());
    let mut child = Command::new(&config.program)
        .args(["terminal", "session", "control", terminal])
        .args(["--cols", &cols, "--rows", &rows])
        .env_clear()
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| EngineError::Unavailable(format!("cannot run herdr: {e}")))?;
    let stdin = child.stdin.take();
    let answered = async {
        if let Some(mut stdin) = stdin {
            // It may have left already; what it printed says why.
            let _ = stdin.write_all(b"{\"type\":\"terminal.release\"}\n").await;
        }
        child.wait_with_output().await
    };
    let output = tokio::time::timeout(config.timeout, answered)
        .await
        .map_err(|_| EngineError::Timeout)?
        .map_err(|_| EngineError::Lost)?;
    // It exits with 0 also when it refused, so only the closing line counts.
    let closed = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Closed>(line).ok())
        .find(|line| line.kind == "terminal.closed");
    match closed {
        Some(closed) if closed.reason == "detached" => Ok(()),
        Some(closed) => Err(EngineError::Rejected {
            code: "resize_refused".into(),
            message: closed.reason,
        }),
        None => {
            let said = String::from_utf8_lossy(&output.stderr);
            let said = said.lines().next().unwrap_or("it said nothing");
            Err(EngineError::Rejected {
                code: "resize_failed".into(),
                message: format!("herdr did not resize: {said}"),
            })
        }
    }
}
