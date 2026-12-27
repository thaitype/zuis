//! `bot.prepare { seed_claude_onboarding }` (@ref PRN-14): the agent's own
//! `.claude.json` is given `hasCompletedOnboarding: true` and a `lastOnboardingVersion`
//! (Claude Code 2.1.358 shows its theme and security screens again without that one, whatever the
//! first key says), and every other key is kept. No folder trust is set.

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde_json::{Map, Value};

/// Any value does: the agent only looks whether there is one.
const ONBOARDING_VERSION: &str = "1.0.0";

pub fn seed_claude_onboarding(file: &Path) -> Result<(), String> {
    let mut object = match fs::read(file) {
        Ok(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => Map::new(),
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(object)) => object,
            // A file that is something else is the agent's to mend, not ours to lose.
            Ok(_) => return Err(format!("{} is not a JSON object", file.display())),
            Err(e) => return Err(format!("{} is not JSON: {e}", file.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    let done = object.get("hasCompletedOnboarding") == Some(&Value::Bool(true));
    if done && object.contains_key("lastOnboardingVersion") {
        return Ok(());
    }
    object.insert("hasCompletedOnboarding".into(), Value::Bool(true));
    object
        .entry("lastOnboardingVersion")
        .or_insert_with(|| Value::String(ONBOARDING_VERSION.into()));
    let text = serde_json::to_vec_pretty(&Value::Object(object)).map_err(|e| e.to_string())?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    }
    // Written beside and moved over, so a reader never sees half of it.
    let tmp = file.with_extension("json.zuis-tmp");
    let write = || -> std::io::Result<()> {
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        out.write_all(&text)?;
        out.sync_all()?;
        fs::rename(&tmp, file)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("cannot write {}: {e}", file.display())
    })
}
