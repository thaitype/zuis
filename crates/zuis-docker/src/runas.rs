//! The uid the agent runs as in a container, and whether it is the same OS user as zuisd
//! (@ref CORE-12, @ref DOCKER-2). The uid is that of the image's user, read before any container
//! runs and again at each start. The uid a runner sends in `bot.hello` is not used.

use crate::api::Info;
use crate::imageuser::{Part, UserSpec, parse_user};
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
    match parse_user(user) {
        None => ImageUser::Root,
        Some(UserSpec {
            user: Part::Name(n),
            ..
        }) if n == "root" => ImageUser::Root,
        Some(UserSpec {
            user: Part::Id(0), ..
        }) => ImageUser::Root,
        // A number, with no group or a number for it: nothing to look up.
        Some(UserSpec {
            user: Part::Id(uid),
            group: None | Some(Part::Id(_)),
        }) => ImageUser::Uid(uid),
        Some(_) => ImageUser::Named,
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
