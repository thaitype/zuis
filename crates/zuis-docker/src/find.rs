//! Finding what zuisd made for a bot, by Docker labels every time (@ref CORE-11). A name that is
//! stored is a shortcut: it is checked, and dropped when it is wrong. Nothing without our labels
//! and our prefix is ever returned, so nothing else is ever touched.

use crate::names::Names;
use crate::socket::{DockerError, Engine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundContainer {
    pub id: String,
    pub name: String,
    pub running: bool,
    /// The id of the image it was made from.
    pub image_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundBox {
    /// The name of the box, from the volume or the container.
    pub box_name: Option<String>,
    pub container: Option<FoundContainer>,
    pub volume: Option<String>,
}

pub async fn find(
    engine: &Engine,
    names: &Names,
    label: &str,
    stored: Option<&str>,
) -> Result<FoundBox, DockerError> {
    let mut container = None;
    if let Some(name) = stored
        && names.is_box(name)
        && let Some(c) = engine.container_inspect(name).await?
        && names.owns(&c.config.labels, Some(label))
    {
        container = Some(FoundContainer {
            id: c.id,
            name: c.name.trim_start_matches('/').to_owned(),
            running: c.state.running,
            image_id: c.image,
        });
    }
    if container.is_none() {
        let list = engine.container_list(&names.filter(Some(label))).await?;
        let mut ours = list
            .into_iter()
            .filter(|c| names.owns(&c.labels, Some(label)));
        container = ours.next().map(|c| FoundContainer {
            name: c
                .names
                .first()
                .map(|n| n.trim_start_matches('/').to_owned())
                .unwrap_or_default(),
            running: c.state == "running",
            id: c.id,
            image_id: c.image_id,
        });
        if ours.next().is_some() {
            return Err(DockerError::Malformed(format!(
                "more than one container carries the label of the bot {label}"
            )));
        }
    }
    let volumes = engine.volume_list(&names.filter(Some(label))).await?;
    let volume = volumes
        .into_iter()
        .find(|v| names.owns(&v.labels, Some(label)))
        .map(|v| v.name);
    let box_name = volume
        .clone()
        .or_else(|| container.as_ref().map(|c| c.name.clone()));
    Ok(FoundBox {
        box_name,
        container,
        volume,
    })
}
