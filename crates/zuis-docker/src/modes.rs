//! The modes of the folders and files that zuisd makes for one container (tokens and
//! credentials). The container's user must be able to read them, and nobody else on the
//! host may: `node/state` stays `0700`, which keeps other host users out of the folder.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserNamespace {
    None,
    UsernsRemap,
    Rootless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    pub dir: u32,
    pub file: u32,
}

/// `0700`/`0600` only when the container's user is certainly the host's user of zuisd: no user
/// namespace and the same uid. Otherwise `0755`/`0644`, since with `userns-remap` or rootless
/// Docker the host uid differs even when the numbers match.
pub fn mount_modes(ns: UserNamespace, image_uid: Option<u32>, zuisd_uid: u32) -> Modes {
    if ns == UserNamespace::None && image_uid == Some(zuisd_uid) {
        Modes {
            dir: 0o700,
            file: 0o600,
        }
    } else {
        Modes {
            dir: 0o755,
            file: 0o644,
        }
    }
}
