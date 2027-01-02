//! Running the `zuis` binary.

#![allow(dead_code)]

use std::io::Write;
use std::process::{Command, Stdio};

pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

pub async fn zuis(url: &str, args: &[&str], input: &str) -> Ran {
    zuis_env(url, args, input, &[]).await
}

/// With these variables, and no others.
pub async fn zuis_env(url: &str, args: &[&str], input: &str, env: &[(&str, &str)]) -> Ran {
    let mut all = vec!["--url", url];
    all.extend_from_slice(args);
    zuis_bare(&all, input, env).await
}

/// With exactly these arguments, so that no address is given.
pub async fn zuis_bare(args: &[&str], input: &str, env: &[(&str, &str)]) -> Ran {
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let input = input.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_zuis"))
            .args(args)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("zuis");
        let mut stdin = child.stdin.take().expect("stdin");
        // It may leave without reading.
        let _ = stdin.write_all(input.as_bytes());
        drop(stdin);
        let output = child.wait_with_output().expect("wait");
        Ran {
            code: output.status.code().expect("code"),
            out: String::from_utf8(output.stdout).expect("utf8"),
            err: String::from_utf8(output.stderr).expect("utf8"),
        }
    })
    .await
    .expect("join")
}

/// A `zuis` that keeps running, with its output piped, for `--follow`.
pub fn spawn(url: &str, args: &[&str], env: &[(&str, &str)]) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_zuis"))
        .args(["--url", url])
        .args(args)
        .env_clear()
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("zuis")
}
