//! The uid the agent runs as in a container, and whether it is the same OS user as zuisd
//! (CORE-11). Read from the image's user before any container exists; the runner's own uid
//! replaces it after `bot.hello`.

use crate::api::Info;
use zuis_core::{RunAs, UserNamespace};

/// The name of a user namespace, as `GET /v1/runtimes` and the log line say it.
pub fn namespace_name(ns: UserNamespace) -> &'static str {
    match ns {
        UserNamespace::None => "none",
        UserNamespace::UsernsRemap => "userns-remap",
        UserNamespace::Rootless => "rootless",
    }
}

/// From Docker's own info: `name=userns` is a remapped user namespace, `name=rootless` rootless.
pub fn user_namespace(info: &Info) -> UserNamespace {
    let has = |what: &str| {
        info.security_options
            .iter()
            .any(|o| o.split(',').any(|p| p == what))
    };
    if has("name=rootless") {
        UserNamespace::Rootless
    } else if has("name=userns") {
        UserNamespace::UsernsRemap
    } else {
        UserNamespace::None
    }
}

/// What the image's `Config.User` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageUser {
    /// Root: empty, `root`, or uid 0. Refused.
    Root,
    Uid(u32),
    /// A name that only the container can turn into a number.
    Named,
}

pub fn image_user(user: &str) -> ImageUser {
    let first = user.split(':').next().unwrap_or("").trim();
    match first {
        "" | "root" => ImageUser::Root,
        n => match n.parse::<u32>() {
            Ok(0) => ImageUser::Root,
            Ok(uid) => ImageUser::Uid(uid),
            Err(_) => ImageUser::Named,
        },
    }
}

/// `same_user` for `docker`: with no user namespace, true when the uid equals zuisd's; with
/// `userns-remap`, false; with rootless Docker, unknown.
pub fn run_as(uid: Option<u32>, ns: UserNamespace, zuisd_uid: u32) -> RunAs {
    let same_user = match ns {
        UserNamespace::None => uid.map(|u| u == zuisd_uid),
        UserNamespace::UsernsRemap => Some(false),
        UserNamespace::Rootless => None,
    };
    RunAs {
        uid,
        same_user,
        user_namespace: ns,
    }
}

/// The line zuisd logs at every start (CORE-11).
pub fn log_line(r: &RunAs) -> String {
    let uid = r
        .uid
        .map_or_else(|| "unknown".to_owned(), |u| u.to_string());
    let same = match r.same_user {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    format!(
        "docker: bots run as uid {uid} in the container, user namespace {}, same user as zuisd: {same}",
        namespace_name(r.user_namespace)
    )
}
