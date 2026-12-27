//! The small part of the Docker Engine API that zuisd uses. Types read only the fields we
//! need and ignore the rest, so a newer Docker does not break them. Fields used exist
//! since API 1.41.

use std::collections::{BTreeMap, HashMap};

use http::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::socket::{DockerError, Engine, Reply};

const NO_BODY: Option<&()> = None;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct VersionInfo {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub api_version: String,
    #[serde(default, rename = "MinAPIVersion")]
    pub min_api_version: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Info {
    #[serde(default)]
    pub security_options: Vec<String>,
    #[serde(default)]
    pub runtimes: HashMap<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ImageInfo {
    pub id: String,
    #[serde(default)]
    pub config: ImageConfig,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ImageConfig {
    #[serde(default)]
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct VolumeInfo {
    pub name: String,
    #[serde(default)]
    pub labels: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ContainerSummary {
    pub id: String,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub labels: Option<BTreeMap<String, String>>,
    #[serde(default, rename = "ImageID")]
    pub image_id: String,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ContainerInspect {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The id of the image the container was made from.
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub config: ContainerConfig,
    #[serde(default)]
    pub state: ContainerState,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ContainerConfig {
    #[serde(default)]
    pub labels: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ContainerState {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub running: bool,
}

fn read<T: for<'de> Deserialize<'de>>(reply: &Reply) -> Result<T, DockerError> {
    serde_json::from_slice(&reply.body).map_err(|e| DockerError::Malformed(e.to_string()))
}

fn fail(reply: &Reply) -> DockerError {
    #[derive(Deserialize)]
    struct Msg {
        message: String,
    }
    let message = serde_json::from_slice::<Msg>(&reply.body)
        .map(|m| m.message)
        .unwrap_or_else(|_| {
            String::from_utf8_lossy(&reply.body)
                .chars()
                .take(200)
                .collect()
        });
    DockerError::Status {
        status: reply.status,
        message,
    }
}

/// The `filters` query value: every label must match (`key` or `key=value`).
pub fn label_filter(labels: &[String]) -> String {
    json!({ "label": labels }).to_string()
}

impl Engine {
    pub async fn version(&self) -> Result<VersionInfo, DockerError> {
        let r = self.call(Method::GET, "/version", &[], NO_BODY).await?;
        if r.status != 200 {
            return Err(fail(&r));
        }
        read(&r)
    }

    pub async fn info(&self) -> Result<Info, DockerError> {
        let r = self.call(Method::GET, "/info", &[], NO_BODY).await?;
        if r.status != 200 {
            return Err(fail(&r));
        }
        read(&r)
    }

    /// `None` when Docker has no such image.
    pub async fn image_inspect(&self, name: &str) -> Result<Option<ImageInfo>, DockerError> {
        let r = self
            .call(
                Method::GET,
                &format!("/images/{}/json", crate::socket::encode(name)),
                &[],
                NO_BODY,
            )
            .await?;
        match r.status {
            200 => read(&r).map(Some),
            404 => Ok(None),
            _ => Err(fail(&r)),
        }
    }

    pub async fn volume_create(
        &self,
        name: &str,
        labels: &BTreeMap<String, String>,
    ) -> Result<(), DockerError> {
        let body = json!({ "Name": name, "Labels": labels });
        let r = self
            .call(Method::POST, "/volumes/create", &[], Some(&body))
            .await?;
        if r.status == 201 || r.status == 200 {
            Ok(())
        } else {
            Err(fail(&r))
        }
    }

    pub async fn volume_list(&self, filters: &str) -> Result<Vec<VolumeInfo>, DockerError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct List {
            #[serde(default)]
            volumes: Option<Vec<VolumeInfo>>,
        }
        let r = self
            .call(Method::GET, "/volumes", &[("filters", filters)], NO_BODY)
            .await?;
        if r.status != 200 {
            return Err(fail(&r));
        }
        Ok(read::<List>(&r)?.volumes.unwrap_or_default())
    }

    /// Removes a volume. A volume that is already gone is not an error.
    pub async fn volume_remove(&self, name: &str) -> Result<(), DockerError> {
        let r = self
            .call(
                Method::DELETE,
                &format!("/volumes/{}", crate::socket::encode(name)),
                &[],
                NO_BODY,
            )
            .await?;
        match r.status {
            204 | 404 => Ok(()),
            _ => Err(fail(&r)),
        }
    }

    pub async fn container_create(&self, name: &str, body: &Value) -> Result<String, DockerError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Created {
            id: String,
        }
        let r = self
            .call(
                Method::POST,
                "/containers/create",
                &[("name", name)],
                Some(body),
            )
            .await?;
        if r.status != 201 {
            return Err(fail(&r));
        }
        Ok(read::<Created>(&r)?.id)
    }

    /// Runs `cmd` in a running container and returns its exit code. Nothing is attached: only
    /// the code is read.
    pub async fn container_exec(&self, id: &str, cmd: &[&str]) -> Result<i64, DockerError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Made {
            id: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct State {
            #[serde(default)]
            running: bool,
            #[serde(default)]
            exit_code: Option<i64>,
        }
        let made = self
            .call(
                Method::POST,
                &format!("/containers/{id}/exec"),
                &[],
                Some(&json!({ "Cmd": cmd, "AttachStdout": false, "AttachStderr": false })),
            )
            .await?;
        if made.status != 201 {
            return Err(fail(&made));
        }
        let exec = read::<Made>(&made)?.id;
        let started = self
            .call(
                Method::POST,
                &format!("/exec/{exec}/start"),
                &[],
                Some(&json!({ "Detach": true })),
            )
            .await?;
        if started.status != 200 {
            return Err(fail(&started));
        }
        for _ in 0..100 {
            let r = self
                .call(Method::GET, &format!("/exec/{exec}/json"), &[], NO_BODY)
                .await?;
            if r.status != 200 {
                return Err(fail(&r));
            }
            let state = read::<State>(&r)?;
            if !state.running
                && let Some(code) = state.exit_code
            {
                return Ok(code);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(DockerError::Malformed(
            "the command did not end in 5 s".into(),
        ))
    }

    pub async fn container_start(&self, id: &str) -> Result<(), DockerError> {
        let r = self
            .call(
                Method::POST,
                &format!("/containers/{id}/start"),
                &[],
                NO_BODY,
            )
            .await?;
        // 304: already started.
        if matches!(r.status, 204 | 304) {
            Ok(())
        } else {
            Err(fail(&r))
        }
    }

    pub async fn container_stop(&self, id: &str, seconds: u32) -> Result<(), DockerError> {
        let t = seconds.to_string();
        let slow =
            self.with_timeout(self.timeout() + std::time::Duration::from_secs(seconds.into()));
        let r = slow
            .call(
                Method::POST,
                &format!("/containers/{id}/stop"),
                &[("t", &t)],
                NO_BODY,
            )
            .await?;
        // 304: already stopped; 404: gone.
        if matches!(r.status, 204 | 304 | 404) {
            Ok(())
        } else {
            Err(fail(&r))
        }
    }

    /// The tar of one path in a container's file system, which need not run. `None` when
    /// the path is not there.
    pub async fn container_archive(
        &self,
        id: &str,
        path: &str,
    ) -> Result<Option<Vec<u8>>, DockerError> {
        let r = self
            .call(
                Method::GET,
                &format!("/containers/{id}/archive"),
                &[("path", path)],
                NO_BODY,
            )
            .await?;
        match r.status {
            200 => Ok(Some(r.body.to_vec())),
            404 => Ok(None),
            _ => Err(fail(&r)),
        }
    }

    pub async fn container_remove(&self, id: &str) -> Result<(), DockerError> {
        let r = self
            .call(
                Method::DELETE,
                &format!("/containers/{id}"),
                &[("force", "true")],
                NO_BODY,
            )
            .await?;
        if matches!(r.status, 204 | 404) {
            Ok(())
        } else {
            Err(fail(&r))
        }
    }

    pub async fn container_inspect(
        &self,
        id: &str,
    ) -> Result<Option<ContainerInspect>, DockerError> {
        let r = self
            .call(Method::GET, &format!("/containers/{id}/json"), &[], NO_BODY)
            .await?;
        match r.status {
            200 => read(&r).map(Some),
            404 => Ok(None),
            _ => Err(fail(&r)),
        }
    }

    /// Every container, running or not, that has all the labels in `filters`.
    pub async fn container_list(
        &self,
        filters: &str,
    ) -> Result<Vec<ContainerSummary>, DockerError> {
        let r = self
            .call(
                Method::GET,
                "/containers/json",
                &[("all", "true"), ("filters", filters)],
                NO_BODY,
            )
            .await?;
        if r.status != 200 {
            return Err(fail(&r));
        }
        read(&r)
    }
}
