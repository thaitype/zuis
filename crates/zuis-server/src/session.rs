//! Where Claude Code saves a conversation:
//! `<config dir>/projects/<slug of the directory it ran in>/<id>.jsonl`.

use std::path::Path;

use zuis_core::terminal::SessionFiles;

/// Longer slugs are cut and get a hash of Claude Code's own, which is not
/// copied here. Measured on 2.1.353.
const MAX_SLUG: usize = 200;

/// Every UTF-16 unit that is not an ASCII letter or digit becomes `-`.
/// `None` if the path is too long to know the name.
pub fn slug(path: &str) -> Option<String> {
    let slug: String = path
        .encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect();
    (slug.len() <= MAX_SLUG).then_some(slug)
}

pub struct ClaudeSessions;

impl SessionFiles for ClaudeSessions {
    fn exists(&self, config_dir: &Path, home: &Path, id: &str) -> bool {
        // Claude Code names the directory after the resolved path.
        let Ok(home) = home.canonicalize() else {
            return false;
        };
        home.to_str().and_then(slug).is_some_and(|slug| {
            let file = config_dir.join("projects").join(slug);
            file.join(format!("{id}.jsonl")).is_file()
        })
    }
}
