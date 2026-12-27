//! The Herdr server of the runtime. Its sockets live under the runtime
//! folder, which is a tmpfs, and never under the home, which is the volume
//! (@ref DOCKER-2). Herdr puts them in `<config>/herdr/sessions/<name>/`, so that
//! folder is a link into the runtime folder; its config stays where it is.

use std::io;
use std::os::unix::fs::{DirBuilderExt, symlink};
use std::path::Path;

use zuis_herdr::HerdrConfig;
use zuis_runner_proto::paths;

use crate::Config;

/// Makes the folder of the session in the runtime folder and a link to it from
/// where Herdr looks, then says how to reach the server. A link or an empty
/// folder in that place is replaced; a folder with something in it is not.
pub fn config(config: &Config) -> io::Result<HerdrConfig> {
    let session = &config.herdr_session;
    let target = paths::herdr_session_dir(&config.runtime_dir, session);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&target)?;
    let sessions = config.config_home.join("herdr").join("sessions");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&sessions)?;
    let link = sessions.join(session);
    link_to(&link, &target)?;
    Ok(HerdrConfig::session(
        session,
        &config.config_home,
        paths::herdr_log(&config.zuis_home),
    ))
}

fn link_to(link: &Path, target: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if std::fs::read_link(link)? == target {
                return Ok(());
            }
            std::fs::remove_file(link)?;
        }
        Ok(meta) if meta.is_dir() => {
            // Left by a Herdr that ran with its folder here: only if nothing is in it.
            std::fs::remove_dir(link).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("{} is a folder with files in it: {e}", link.display()),
                )
            })?;
        }
        Ok(_) => std::fs::remove_file(link)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    symlink(target, link)
}
