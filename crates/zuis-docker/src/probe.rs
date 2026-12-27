//! Asks Docker whether the Docker runtime can be used, and why not when it cannot. zuisd still
//! starts when it cannot: `GET /v1/runtimes` says why, and a create with it is
//! `runtime_unavailable` (@ref DOCKER-1).

use std::time::Duration;

use crate::imageuser::{Resolved, UserCache, image_ids};
use crate::modes::UserNamespace;
use crate::names::Names;
use crate::runas::{run_as, user_namespace};
use crate::socket::{Engine, parse_host};
use zuis_core::RunAs;

/// The newest Engine API version zuis speaks, and the oldest it needs.
const NEWEST: (u32, u32) = (1, 47);
const OLDEST: (u32, u32) = (1, 41);

/// What zuisd reads from its environment (`DOCKER_HOST`, `ZUIS_DOCKER_*`).
#[derive(Debug, Clone, Default)]
pub struct DockerConfig {
    pub host: Option<String>,
    pub prefix: Option<String>,
    /// There is no default: the image is the user's own, built `FROM` the base (@ref DOCKER-4).
    pub image: Option<String>,
    pub docker_runtime: Option<String>,
    pub timeout: Option<Duration>,
}

#[derive(Debug)]
pub struct Ready {
    pub engine: Engine,
    pub names: Names,
    pub image: String,
    pub image_id: String,
    pub run_as: RunAs,
    /// The uid and gid of the image's user, when they are known: the tmpfs and the file modes
    /// use them.
    pub ids: Option<(u32, u32)>,
    pub docker_version: String,
}

fn version(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('.')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// `Err(why)` is the text of `GET /v1/runtimes` and of `runtime_unavailable`.
pub async fn probe(cfg: &DockerConfig, zuisd_uid: u32, users: &UserCache) -> Result<Ready, String> {
    let image = cfg
        .image
        .as_deref()
        .map(str::trim)
        .filter(|i| !i.is_empty())
        .ok_or_else(|| "ZUIS_DOCKER_IMAGE is not set".to_owned())?
        .to_owned();
    let names = Names::new(cfg.prefix.as_deref()).map_err(|e| e.to_string())?;
    let socket = parse_host(cfg.host.as_deref())?;
    let engine = Engine::new(&socket, cfg.timeout.unwrap_or(Duration::from_secs(10)));
    let v = engine.version().await.map_err(|e| e.to_string())?;
    let server = version(&v.api_version)
        .ok_or_else(|| format!("Docker gave the API version {:?}", v.api_version))?;
    if server < OLDEST {
        return Err(format!(
            "Docker's API {} is older than 1.{} that zuis needs",
            v.api_version, OLDEST.1
        ));
    }
    let used = server.min(NEWEST);
    let engine = engine.with_api_version(&format!("{}.{}", used.0, used.1));
    let info = engine.info().await.map_err(|e| e.to_string())?;
    if let Some(rt) = cfg.docker_runtime.as_deref().filter(|r| !r.is_empty())
        && !info.runtimes.contains_key(rt)
    {
        return Err(format!("Docker has no runtime named {rt:?}"));
    }
    let img = engine
        .image_inspect(&image)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("the image {image} is not on this host"))?;
    let ids = match image_ids(&engine, &names, users, &image, &img.id, &img.config.user).await {
        Resolved::Root => {
            return Err(format!(
                "the image {image} runs as root; its user must not be root"
            ));
        }
        Resolved::Ids { uid, gid } => Some((uid, gid)),
        Resolved::Unknown => None,
    };
    let uid = ids.map(|(u, _)| u);
    let ns: UserNamespace = user_namespace(&info);
    Ok(Ready {
        engine,
        names,
        image,
        image_id: img.id,
        run_as: run_as(uid, ns, zuisd_uid),
        ids,
        docker_version: v.version,
    })
}
