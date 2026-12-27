//! How a container is made. The hardening and the mounts are written here and nowhere
//! else (@ref DOCKER-2), as one pure function, so a test can read every field.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use zuis_runner_proto::paths;

/// Where the volume is mounted: the home of the container's user.
pub const HOME: &str = "/home/zuis";

/// The zuis home inside the container (`ZUIS_HOME`): on the volume, under the user's home.
pub fn zuis_home() -> String {
    format!("{HOME}/.zuis")
}
/// The folder of zuisd's runner socket, mounted from the node (the folder, not the socket
/// file: zuisd makes its socket again at each start, and a mounted file would go stale).
pub use zuis_runner_proto::paths::NODE_MOUNT as NODE_DIR;
pub const TOKENS_DIR: &str = "/run/zuis/tokens";
pub const SECRETS_DIR: &str = "/run/secrets";
/// A tmpfs: the sockets of the runner and of Herdr live here, outside the volume.
pub const RUN_DIR: &str = "/run/zuis";

pub struct Plan<'a> {
    pub image: &'a str,
    pub volume: &'a str,
    pub labels: &'a BTreeMap<String, String>,
    /// The host folder that holds zuisd's runner socket and nothing else.
    pub node_dir: PathBuf,
    /// This container's own folders (never a folder that other containers see).
    pub tokens_dir: PathBuf,
    pub secrets_dir: Option<PathBuf>,
    /// The uid and gid of the image's user, for the tmpfs.
    pub image_uid: u32,
    pub image_gid: u32,
    /// The name of the bot's file in `tokens_dir`; the runner reads its token there.
    pub token_file: &'a str,
    /// The bot, which the runner names in its `hello`.
    pub bot: &'a str,
    /// `ZUIS_DOCKER_RUNTIME`, such as `runsc`.
    pub docker_runtime: Option<&'a str>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SpecError {
    /// A host path that the container would get is the Docker socket.
    DockerSocket(PathBuf),
    /// A host path is not absolute.
    NotAbsolute(PathBuf),
}

impl std::fmt::Display for SpecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DockerSocket(p) => {
                write!(f, "{} is a Docker socket and is never mounted", p.display())
            }
            Self::NotAbsolute(p) => write!(f, "{} is not an absolute path", p.display()),
        }
    }
}

impl std::error::Error for SpecError {}

fn bind(host: &std::path::Path, inside: &str, mode: &str) -> Result<String, SpecError> {
    if !host.is_absolute() {
        return Err(SpecError::NotAbsolute(host.to_owned()));
    }
    let name = host.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "docker.sock" || name == "docker.socket" || name == "podman.sock" {
        return Err(SpecError::DockerSocket(host.to_owned()));
    }
    let host = host
        .to_str()
        .ok_or_else(|| SpecError::NotAbsolute(host.to_owned()))?;
    Ok(format!("{host}:{inside}{mode}"))
}

/// The body of `POST /containers/create`. It sets no `User`: the image's own user, which is
/// not root, runs it. No credential is in it: those come only as files.
pub fn container_spec(plan: &Plan<'_>) -> Result<Value, SpecError> {
    let mut binds = vec![
        format!("{}:{HOME}", plan.volume),
        bind(&plan.node_dir, NODE_DIR, ":ro")?,
        bind(&plan.tokens_dir, TOKENS_DIR, ":ro")?,
    ];
    if let Some(secrets) = &plan.secrets_dir {
        binds.push(bind(secrets, SECRETS_DIR, ":ro")?);
    }
    let mut host = json!({
        "Binds": binds,
        "Tmpfs": { RUN_DIR: format!("uid={},gid={},mode=0700", plan.image_uid, plan.image_gid) },
        "CapDrop": ["ALL"],
        "Privileged": false,
        // The runner is the first process; an init passes the stop signal on and reaps.
        "Init": true,
        "SecurityOpt": ["no-new-privileges:true"],
        "PublishAllPorts": false,
        "RestartPolicy": { "Name": "no" },
    });
    if let Some(rt) = plan.docker_runtime {
        host["Runtime"] = json!(rt);
    }
    Ok(json!({
        "Image": plan.image,
        "Labels": plan.labels,
        "Env": [
            format!("{}={}", paths::NODE_URL_VAR, paths::node_url_in_runtime()),
            format!("{}={TOKENS_DIR}/{}", paths::TOKEN_FILE_VAR, plan.token_file),
            format!("ZUIS_BOT={}", plan.bot),
            format!("{}={}", paths::HOME_VAR, zuis_home()),
        ],
        "HostConfig": host,
    }))
}
