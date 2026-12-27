//! What zuisd names and labels in Docker. `ZUIS_DOCKER_PREFIX` names only what zuisd
//! makes; the image is the user's (@ref DOCKER-1, @ref DOCKER-4). Nothing without these labels is
//! touched.

use std::collections::BTreeMap;

pub const LABEL_BOX: &str = "zuis.box";
pub const LABEL_BOT: &str = "zuis.bot";
pub const LABEL_LABEL: &str = "zuis.label";
/// Which zuisd made it: a test zuisd and a real one on one Docker never see each other's.
pub const LABEL_PREFIX: &str = "zuis.prefix";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error(
    "ZUIS_DOCKER_PREFIX {0:?} is not valid: lowercase letters, digits, `_`, `.` or `-`, ending in `-`"
)]
pub struct NamesError(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    prefix: String,
}

impl Names {
    /// The prefix replaces the leading `zuis-` of the names; the default is `zuis-`.
    pub fn new(prefix: Option<&str>) -> Result<Self, NamesError> {
        let prefix = prefix
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .unwrap_or("zuis-");
        let ok = prefix.ends_with('-')
            && prefix.len() <= 40
            && prefix.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && prefix.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-')
            });
        if ok {
            Ok(Self {
                prefix: prefix.to_owned(),
            })
        } else {
            Err(NamesError(prefix.to_owned()))
        }
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// A new name for a container and its volume: `<prefix>box-<8 hex digits>`.
    pub fn new_box(&self) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        format!("{}box-{}", self.prefix, &id[..8])
    }

    /// A name for the container that only reads the files of an image: `<prefix>probe-<8 hex>`.
    pub fn new_probe(&self) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        format!("{}probe-{}", self.prefix, &id[..8])
    }

    /// Whether `name` has the shape of a box name of this prefix.
    pub fn is_box(&self, name: &str) -> bool {
        name.strip_prefix(&format!("{}box-", self.prefix))
            .is_some_and(|h| h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()))
    }

    pub fn labels(&self, box_name: &str, bot: &str, label: &str) -> BTreeMap<String, String> {
        BTreeMap::from([
            (LABEL_BOX.to_owned(), box_name.to_owned()),
            (LABEL_BOT.to_owned(), bot.to_owned()),
            (LABEL_LABEL.to_owned(), label.to_owned()),
            (LABEL_PREFIX.to_owned(), self.prefix.clone()),
        ])
    }

    /// The filters that find what this zuisd made: its prefix, and a bot when given.
    pub fn filter(&self, label: Option<&str>) -> String {
        let mut f = vec![
            LABEL_BOX.to_owned(),
            format!("{LABEL_PREFIX}={}", self.prefix),
        ];
        if let Some(l) = label {
            f.push(format!("{LABEL_LABEL}={l}"));
        }
        crate::api::label_filter(&f)
    }

    /// Whether a thing found by Docker really is ours: all four labels, this prefix, and
    /// (when given) this bot's label. The filters are asked, and this is checked again.
    pub fn owns(&self, labels: &Option<BTreeMap<String, String>>, label: Option<&str>) -> bool {
        let Some(l) = labels else { return false };
        l.contains_key(LABEL_BOX)
            && l.contains_key(LABEL_BOT)
            && l.get(LABEL_PREFIX).is_some_and(|p| *p == self.prefix)
            && label.is_none_or(|x| l.get(LABEL_LABEL).is_some_and(|y| y == x))
    }
}
