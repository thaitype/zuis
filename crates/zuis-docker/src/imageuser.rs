//! The uid and gid of an image's `USER` that is given by name. They are read from the image's own
//! `/etc/passwd` and `/etc/group` with the archive API of a container that is made and never
//! started, so nothing of the image runs (@ref DOCKER-2). A name that cannot be resolved stays
//! unknown, which means the safe file modes.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::names::Names;
use crate::socket::Engine;

/// The most the archive of one file may be: a passwd file is a few KiB.
const MAX_FILE: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Id(u32),
    Name(String),
}

/// `Config.User` as Docker writes it: `user`, `user:group`, a number in either place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSpec {
    pub user: Part,
    pub group: Option<Part>,
}

fn part(s: &str) -> Part {
    s.parse::<u32>()
        .map_or_else(|_| Part::Name(s.to_owned()), Part::Id)
}

/// `None` when nobody is named: the image runs as root.
pub fn parse_user(config_user: &str) -> Option<UserSpec> {
    let text = config_user.trim();
    if text.is_empty() {
        return None;
    }
    let (user, group) = match text.split_once(':') {
        Some((u, g)) => (u, Some(g)),
        None => (text, None),
    };
    Some(UserSpec {
        user: part(user),
        group: group.map(part),
    })
}

/// What an image's user comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    Ids {
        uid: u32,
        gid: u32,
    },
    /// The user is root, by name or by the files.
    Root,
    /// Not known: no such name, no such file, a file that cannot be read.
    Unknown,
}

struct PasswdEntry {
    name: String,
    uid: u32,
    gid: u32,
}

/// `name:x:uid:gid:...`; lines that are not that are skipped.
fn parse_passwd(text: &str) -> Vec<PasswdEntry> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split(':');
            let name = f.next()?.trim();
            let _password = f.next()?;
            let uid = f.next()?.trim().parse().ok()?;
            let gid = f.next()?.trim().parse().ok()?;
            (!name.is_empty() && !name.starts_with('#')).then(|| PasswdEntry {
                name: name.to_owned(),
                uid,
                gid,
            })
        })
        .collect()
}

/// `name:x:gid:members`: the gid of each name.
fn parse_group(text: &str) -> Vec<(String, u32)> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split(':');
            let name = f.next()?.trim();
            let _password = f.next()?;
            let gid = f.next()?.trim().parse().ok()?;
            (!name.is_empty() && !name.starts_with('#')).then(|| (name.to_owned(), gid))
        })
        .collect()
}

/// The ids of `spec` by the two files (each may be missing). The first line with a name wins,
/// as it does for the system.
pub fn resolve(spec: &UserSpec, passwd: Option<&str>, group: Option<&str>) -> Resolved {
    let entries = passwd.map(parse_passwd).unwrap_or_default();
    let (uid, primary) = match &spec.user {
        Part::Id(u) => (*u, entries.iter().find(|e| e.uid == *u).map(|e| e.gid)),
        Part::Name(n) => match entries.iter().find(|e| e.name == *n) {
            Some(e) => (e.uid, Some(e.gid)),
            None => return Resolved::Unknown,
        },
    };
    if uid == 0 {
        return Resolved::Root;
    }
    let gid = match &spec.group {
        None => match (&spec.user, primary) {
            (_, Some(g)) => Some(g),
            // A number alone has the group of the same number, as the runtime has always
            // taken it.
            (Part::Id(u), None) => Some(*u),
            (Part::Name(_), None) => None,
        },
        Some(Part::Id(g)) => Some(*g),
        Some(Part::Name(g)) => group
            .map(parse_group)
            .unwrap_or_default()
            .into_iter()
            .find(|(n, _)| n == g)
            .map(|(_, id)| id),
    };
    match gid {
        Some(gid) => Resolved::Ids { uid, gid },
        None => Resolved::Unknown,
    }
}

/// The content of the first regular file of a tar (what the archive API answers for one path).
pub fn tar_file(tar: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    while at + 512 <= tar.len() {
        let header = &tar[at..at + 512];
        if header.iter().all(|b| *b == 0) {
            return None;
        }
        let size_field = std::str::from_utf8(&header[124..136]).ok()?;
        let size =
            usize::from_str_radix(size_field.trim_matches(|c| c == '\0' || c == ' '), 8).ok()?;
        let kind = header[156];
        let data = at + 512;
        if size > MAX_FILE || data + size > tar.len() {
            return None;
        }
        match kind {
            b'0' | 0 => return Some(tar[data..data + size].to_vec()),
            // Extended headers come before the entry they describe.
            b'x' | b'g' | b'L' | b'K' => {}
            // A link or a folder is not the file.
            _ => return None,
        }
        at = data + size.div_ceil(512) * 512;
    }
    None
}

/// What was asked of one image, kept by its id: an image built again under the same name has
/// another id and is asked again.
#[derive(Default)]
pub struct UserCache {
    seen: Mutex<HashMap<String, Resolved>>,
}

impl UserCache {
    pub fn get(&self, image_id: &str) -> Option<Resolved> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(image_id)
            .copied()
    }

    fn put(&self, image_id: &str, what: Resolved) {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(image_id.to_owned(), what);
    }
}

/// The ids of an image's user: a number needs no look-up, a name is read from the image.
pub async fn image_ids(
    engine: &Engine,
    names: &Names,
    cache: &UserCache,
    image: &str,
    image_id: &str,
    config_user: &str,
) -> Resolved {
    let Some(spec) = parse_user(config_user) else {
        return Resolved::Root;
    };
    match &spec {
        UserSpec {
            user: Part::Id(0), ..
        } => Resolved::Root,
        UserSpec {
            user: Part::Name(n),
            ..
        } if n == "root" => Resolved::Root,
        UserSpec {
            user: Part::Id(uid),
            group: None,
        } => Resolved::Ids {
            uid: *uid,
            gid: *uid,
        },
        UserSpec {
            user: Part::Id(uid),
            group: Some(Part::Id(gid)),
        } => Resolved::Ids {
            uid: *uid,
            gid: *gid,
        },
        _ => resolve_in_image(engine, names, cache, image, image_id, &spec).await,
    }
}

/// Reads the image's two files and resolves `spec`. A container is made from the image and
/// never started, and it is removed on every path. Anything that goes wrong is `Unknown`.
pub async fn resolve_in_image(
    engine: &Engine,
    names: &Names,
    cache: &UserCache,
    image: &str,
    image_id: &str,
    spec: &UserSpec,
) -> Resolved {
    if let Some(known) = cache.get(image_id) {
        return known;
    }
    let answer = read_files(engine, names, image)
        .await
        .map_or(Resolved::Unknown, |(passwd, group)| {
            resolve(spec, passwd.as_deref(), group.as_deref())
        });
    cache.put(image_id, answer);
    answer
}

async fn read_files(
    engine: &Engine,
    names: &Names,
    image: &str,
) -> Result<(Option<String>, Option<String>), crate::socket::DockerError> {
    let name = names.new_probe();
    let id = engine
        .container_create(&name, &probe_spec(names, image))
        .await?;
    let read = async {
        let passwd = engine.container_archive(&id, "/etc/passwd").await?;
        let group = engine.container_archive(&id, "/etc/group").await?;
        let text = |tar: Option<Vec<u8>>| {
            tar.as_deref()
                .and_then(tar_file)
                .and_then(|b| String::from_utf8(b).ok())
        };
        Ok((text(passwd), text(group)))
    }
    .await;
    // Gone whatever happened above; a failure here only leaves one stopped container, and the
    // error of the read is the one to tell.
    let _ = engine.container_remove(&id).await;
    read
}

/// The body of the probe container: no network, nothing to run, the prefix's labels.
pub fn probe_spec(names: &Names, image: &str) -> serde_json::Value {
    serde_json::json!({
        "Image": image,
        "Entrypoint": ["/nonexistent"],
        "NetworkDisabled": true,
        "Labels": { crate::names::LABEL_PREFIX: names.prefix(), "zuis.probe": "1" },
        "HostConfig": { "NetworkMode": "none" },
    })
}
