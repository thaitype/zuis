//! Records that a bot's home is trusted, in the agent's own file
//! (@ref CLAUDE-4, @ref GROK-3). The file is the user's: every other value stays
//! as it was, and on any doubt nothing is written.

use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use zuis_core::{TrustFile, TrustFormat};

/// Starts at the same time write the same file, so one after the other.
static WRITING: Mutex<()> = Mutex::new(());

/// Adds the entry for `home`, links resolved, unless it is there. Never a
/// folder above it. The error is why nothing was written; it never quotes the
/// file.
pub fn record_trust(trust: &TrustFile, home: &Path) -> Result<(), String> {
    record(trust, home, || {})
}

/// `before_move` runs between the write beside the file and the last look at it.
fn record(trust: &TrustFile, home: &Path, before_move: impl FnOnce()) -> Result<(), String> {
    let home = fs::canonicalize(home).map_err(|e| format!("the home: {}", e.kind()))?;
    let home = home.to_str().ok_or("the path of the home is not UTF-8")?;
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let target = target(&trust.path)?;
    let old = read(&target)?;
    let text = match &old {
        Some((bytes, _)) => std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8")?,
        None => "",
    };
    let new = match trust.format {
        TrustFormat::Claude => claude(text, home)?,
        TrustFormat::Grok => grok(text, home, now())?,
    };
    let Some(new) = new else { return Ok(()) };

    let failed = |e: std::io::Error| format!("cannot write it: {}", e.kind());
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return Err("it names no file".into());
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(failed)?;
    // Written beside and moved over, so a reader never sees half of it.
    let beside = dir.join(format!(
        ".{}.zuis-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    // A start that was killed may have left one.
    let _ = fs::remove_file(&beside);
    let mode = old.as_ref().map_or(0o600, |(_, mode)| *mode);
    let moved = (|| {
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&beside)
            .map_err(failed)?;
        out.write_all(new.as_bytes()).map_err(failed)?;
        // Not through `mode` above, which the umask cuts.
        out.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(failed)?;
        out.sync_all().map_err(failed)?;
        before_move();
        // The agent writes this file too, and what it wrote meanwhile would be lost.
        if self::target(&trust.path)? != target || read(&target)? != old {
            return Err("it changed while zuis was writing it".to_owned());
        }
        fs::rename(&beside, &target).map_err(failed)
    })();
    if moved.is_err() {
        let _ = fs::remove_file(&beside);
    }
    moved
}

/// The file that is replaced: what a symbolic link points to, so the link stays.
fn target(path: &Path) -> Result<PathBuf, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => fs::canonicalize(path)
            .map_err(|e| format!("it is a link that cannot be followed: {}", e.kind())),
        Ok(_) => Ok(path.to_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(path.to_owned()),
        Err(e) => Err(format!("cannot look at it: {}", e.kind())),
    }
}

/// The bytes and the mode; none for a file that is not there.
fn read(path: &Path) -> Result<Option<(Vec<u8>, u32)>, String> {
    let failed = |e: std::io::Error| format!("cannot read it: {}", e.kind());
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    // A pipe would block the start.
    if !meta.is_file() {
        return Err("it is not a file".into());
    }
    let mode = meta.permissions().mode() & 0o7777;
    // A move would go through this, but the user said not to write it.
    if mode & 0o200 == 0 {
        return Err("it is read-only".into());
    }
    Ok(Some((fs::read(path).map_err(failed)?, mode)))
}

/// A JSON object in the order it was written, each value as the text it had:
/// what is not changed cannot be rounded, reordered or lost.
#[derive(Default)]
struct Object(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Object {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = Object;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Object, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Object(entries))
            }
        }
        input.deserialize_map(Entries)
    }
}

impl Object {
    /// Only the place of the error: serde quotes what it found.
    fn parse(text: &str, what: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| {
            let (line, column) = (e.line(), e.column());
            format!("{what} is not a JSON object (line {line}, column {column})")
        })
    }

    /// The last one of a name counts, as for the agent that reads it.
    fn get(&self, name: &str) -> Option<&str> {
        let found = self.0.iter().rfind(|(key, _)| key == name);
        found.map(|(_, value)| value.get())
    }

    fn child(&self, name: &str, what: &str) -> Result<Self, String> {
        self.get(name)
            .map_or_else(|| Ok(Self::default()), |text| Self::parse(text, what))
    }

    fn set(&mut self, name: &str, json: String) -> Result<(), String> {
        let value = RawValue::from_string(json).map_err(|_| "cannot be made")?;
        match self.0.iter_mut().rfind(|(key, _)| key == name) {
            Some(entry) => entry.1 = value,
            None => self.0.push((name.to_owned(), value)),
        }
        Ok(())
    }

    /// As the agent writes it: two spaces for each level.
    fn write(&self, depth: usize) -> Result<String, String> {
        if self.0.is_empty() {
            return Ok("{}".into());
        }
        let inner = "  ".repeat(depth + 1);
        let mut lines = Vec::with_capacity(self.0.len());
        for (key, value) in &self.0 {
            let key = serde_json::to_string(key).map_err(|e| e.to_string())?;
            lines.push(format!("{inner}{key}: {}", value.get()));
        }
        let outer = "  ".repeat(depth);
        Ok(format!("{{\n{}\n{outer}}}", lines.join(",\n")))
    }
}

/// `projects["<home>"].hasTrustDialogAccepted` set to `true`; none if it is.
fn claude(text: &str, home: &str) -> Result<Option<String>, String> {
    const KEY: &str = "hasTrustDialogAccepted";
    let mut top = if text.trim().is_empty() {
        Object::default()
    } else {
        Object::parse(text, "it")?
    };
    let mut projects = top.child("projects", "its projects")?;
    let mut entry = projects.child(home, "the entry of the home")?;
    if entry.get(KEY) == Some("true") {
        return Ok(None);
    }
    entry.set(KEY, "true".into())?;
    projects.set(home, entry.write(2)?)?;
    top.set("projects", projects.write(1)?)?;
    let end = if text.ends_with('\n') { "\n" } else { "" };
    Ok(Some(format!("{}{end}", top.write(0)?)))
}

/// `[folders."<home>"]` added at the end, the text before it as it was; none if
/// there is an entry, whatever it says.
fn grok(text: &str, home: &str, at: i64) -> Result<Option<String>, String> {
    let parse = |text: &str| text.parse::<toml::Table>();
    let old = parse(text).map_err(|_| "it is not TOML")?;
    match old.get("folders") {
        None => {}
        Some(toml::Value::Table(folders)) if folders.contains_key(home) => return Ok(None),
        Some(toml::Value::Table(_)) => {}
        Some(_) => return Err("its folders is not a table".into()),
    }
    let gap = match text {
        "" => "",
        t if t.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    // The serialiser knows how to quote a path as a key.
    let mut entry = toml::Table::new();
    entry.insert("trusted".into(), true.into());
    entry.insert("decided_at".into(), at.into());
    let mut folders = toml::Table::new();
    folders.insert(home.to_owned(), entry.into());
    let mut added = toml::Table::new();
    added.insert("folders".into(), folders.into());
    let added = toml::to_string(&added).map_err(|_| "the entry cannot be made")?;
    let new = format!("{text}{gap}{added}");
    holds(&new, &old, home)?;
    Ok(Some(new))
}

/// Reads what is about to be written: it holds the entry of `home`, and
/// everything that `old` held.
fn holds(new: &str, old: &toml::Table, home: &str) -> Result<(), String> {
    let unfit = || "an entry cannot be added at its end".to_owned();
    let mut read = new.parse::<toml::Table>().map_err(|_| unfit())?;
    let folders = read.get_mut("folders").and_then(toml::Value::as_table_mut);
    let folders = folders.ok_or_else(unfit)?;
    let entry = folders.remove(home);
    let trusted = entry.as_ref().and_then(|e| e.get("trusted"));
    if trusted != Some(&toml::Value::Boolean(true)) {
        return Err(unfit());
    }
    if folders.is_empty() && !old.contains_key("folders") {
        read.remove("folders");
    }
    if read != *old {
        return Err(unfit());
    }
    Ok(())
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    struct Rig {
        dir: tempfile::TempDir,
    }

    impl Rig {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("dir");
            fs::create_dir_all(dir.path().join("team/home")).expect("home");
            Self { dir }
        }

        fn at(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        /// As it is recorded: links resolved.
        fn home(&self) -> String {
            let home = fs::canonicalize(self.at("team/home")).expect("home");
            home.to_str().expect("utf8").to_owned()
        }

        fn claude(&self) -> TrustFile {
            TrustFile {
                path: self.at(".claude.json"),
                format: TrustFormat::Claude,
            }
        }

        fn grok(&self) -> TrustFile {
            TrustFile {
                path: self.at("trusted_folders.toml"),
                format: TrustFormat::Grok,
            }
        }

        fn record(&self, trust: &TrustFile) -> Result<(), String> {
            record_trust(trust, &self.at("team/home"))
        }

        /// The names in the folder, to see that nothing is left beside.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.dir.path())
                .expect("dir")
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    fn text(path: &Path) -> String {
        fs::read_to_string(path).expect("read")
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("meta").permissions().mode() & 0o7777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
    }

    fn claude_text(home: &str, entry: &str) -> String {
        format!(
            "{{\n  \"zz\": 12345678901234567890123,\n  \"cost\": 0.1000,\n  \"a\": \"\\u0041\",\n  \
             \"projects\": {{\n    \"/other\": {{\n      \"hasTrustDialogAccepted\": false\n    }}{entry}\n  }},\n  \
             \"last\": [1,2]\n}}"
        )
        .replace("HOME", home)
    }

    #[test]
    fn a_claude_file_gets_one_entry_and_every_other_byte_stays() {
        let rig = Rig::new();
        let file = rig.at(".claude.json");
        fs::write(&file, claude_text("", "")).expect("write");
        set_mode(&file, 0o640);
        rig.record(&rig.claude()).expect("recorded");
        let home = rig.home();
        let entry =
            format!(",\n    \"{home}\": {{\n      \"hasTrustDialogAccepted\": true\n    }}");
        assert_eq!(text(&file), claude_text("", &entry));
        assert_eq!(mode(&file), 0o640);
        assert_eq!(rig.names(), [".claude.json", "team"]);
    }

    #[test]
    fn a_claude_entry_that_says_no_is_turned_and_its_other_keys_stay() {
        let rig = Rig::new();
        let file = rig.at(".claude.json");
        let old = format!(
            r#"{{"projects":{{"{}":{{"allowedTools":[ "x" ],"hasTrustDialogAccepted":false}}}}}}"#,
            rig.home()
        );
        fs::write(&file, old).expect("write");
        rig.record(&rig.claude()).expect("recorded");
        let new: serde_json::Value = serde_json::from_str(&text(&file)).expect("json");
        assert_eq!(
            new["projects"][rig.home()],
            serde_json::json!({ "allowedTools": ["x"], "hasTrustDialogAccepted": true })
        );
    }

    #[test]
    fn a_file_with_the_entry_is_not_touched() {
        let rig = Rig::new();
        let claude = format!(
            r#"{{"projects":{{"{}":{{"hasTrustDialogAccepted":true}}}}}}"#,
            rig.home()
        );
        // Whatever the entry says: it is Grok's to hold the user's no.
        let grok = format!("[folders.\"{}\"]\ntrusted = false\n", rig.home());
        for (trust, old) in [(rig.claude(), claude), (rig.grok(), grok)] {
            fs::write(&trust.path, &old).expect("write");
            let before = fs::metadata(&trust.path)
                .expect("meta")
                .modified()
                .expect("time");
            rig.record(&trust).expect("nothing to do");
            assert_eq!(text(&trust.path), old);
            let after = fs::metadata(&trust.path)
                .expect("meta")
                .modified()
                .expect("time");
            assert_eq!(before, after);
        }
    }

    #[test]
    fn a_new_file_is_private_and_holds_the_entry_only() {
        let rig = Rig::new();
        for (trust, dir) in [(rig.claude(), "a"), (rig.grok(), "b")] {
            let trust = TrustFile {
                path: rig.at(dir).join("deeper/file"),
                ..trust
            };
            rig.record(&trust).expect("recorded");
            assert_eq!(mode(&trust.path), 0o600);
            let new = text(&trust.path);
            assert!(new.contains(&rig.home()), "{new}");
            assert!(!new.contains("hasCompletedOnboarding"), "{new}");
        }
    }

    const GROK: &str = "# mine, keep\nversion = 1   # why\n\n[folders.\"/team\"]\ntrusted = true\ndecided_at = 5\n# the end";

    #[test]
    fn a_grok_file_keeps_its_text_and_gets_the_entry_at_its_end() {
        let rig = Rig::new();
        let trust = rig.grok();
        fs::write(&trust.path, GROK).expect("write");
        set_mode(&trust.path, 0o604);
        rig.record(&trust).expect("recorded");
        let new = text(&trust.path);
        let added = new.strip_prefix(GROK).expect("the text as it was");
        let head = format!("\n\n[folders.\"{}\"]\n", rig.home());
        let entry: toml::Table = added
            .strip_prefix(&head)
            .expect("the entry")
            .parse()
            .expect("toml");
        assert_eq!(entry.len(), 2, "{added}");
        assert_eq!(entry["trusted"].as_bool(), Some(true));
        assert!(entry["decided_at"].as_integer().expect("seconds") > 1_700_000_000);
        assert_eq!(mode(&trust.path), 0o604);
    }

    /// The last look at a Grok file before it is written.
    #[test]
    fn what_would_lose_or_change_an_entry_is_not_written() {
        let old: toml::Table = GROK.parse().expect("toml");
        let entry = "\n[folders.\"/h\"]\ntrusted = true\n";
        holds(&format!("{GROK}{entry}"), &old, "/h").expect("fits");
        for new in [
            entry.to_owned(),
            format!("{GROK}\n"),
            format!("{GROK}\n[folders.\"/h\"]\ntrusted = false\n"),
            format!("{}{entry}", GROK.replace("version = 1", "version = 2")),
            format!("{GROK}{entry}more = 1\n[other]\n"),
            format!("{GROK}{entry}["),
        ] {
            holds(&new, &old, "/h").expect_err(&new);
        }
    }

    /// The folder above is trusted already: the home still gets its own entry,
    /// and nothing is said about a folder above.
    #[test]
    fn only_the_home_is_recorded_though_a_parent_is_trusted() {
        let rig = Rig::new();
        let parent = fs::canonicalize(rig.at("team")).expect("parent");
        let parent = parent.to_str().expect("utf8");
        let claude = format!(r#"{{"projects":{{"{parent}":{{"hasTrustDialogAccepted":true}}}}}}"#);
        let grok = format!("[folders.\"{parent}\"]\ntrusted = true\n");
        for (trust, old) in [(rig.claude(), claude), (rig.grok(), grok)] {
            fs::write(&trust.path, &old).expect("write");
            rig.record(&trust).expect("recorded");
            let new = text(&trust.path);
            assert!(new.contains(&rig.home()), "{new}");
            assert_eq!(new.matches(parent).count(), 2, "{new}");
        }
    }

    /// A path is a key in both files, whatever it holds.
    #[test]
    fn a_home_with_quotes_and_backslashes_in_its_name_is_recorded() {
        let rig = Rig::new();
        let home = rig.at("it's \"a\" \\ h\u{e9}me [x].y");
        fs::create_dir(&home).expect("home");
        let home = fs::canonicalize(home).expect("home");
        let key = home.to_str().expect("utf8");
        for trust in [rig.claude(), rig.grok()] {
            record_trust(&trust, &home).expect("recorded");
            let new = text(&trust.path);
            match trust.format {
                TrustFormat::Claude => {
                    let new: serde_json::Value = serde_json::from_str(&new).expect("json");
                    assert_eq!(new["projects"][key]["hasTrustDialogAccepted"], true);
                }
                TrustFormat::Grok => {
                    let new: toml::Table = new.parse().expect("toml");
                    assert_eq!(new["folders"][key]["trusted"].as_bool(), Some(true));
                }
            }
        }
    }

    #[test]
    fn a_home_that_is_a_link_is_recorded_where_it_leads() {
        let rig = Rig::new();
        symlink(rig.at("team/home"), rig.at("link")).expect("link");
        record_trust(&rig.claude(), &rig.at("link")).expect("recorded");
        let new = text(&rig.claude().path);
        assert!(new.contains(&rig.home()), "{new}");
        assert!(!new.contains("/link"), "{new}");
    }

    #[test]
    fn a_file_that_is_a_link_stays_one() {
        let rig = Rig::new();
        fs::create_dir(rig.at("dotfiles")).expect("dir");
        let real = rig.at("dotfiles/claude.json");
        fs::write(&real, "{}").expect("write");
        symlink(&real, rig.at(".claude.json")).expect("link");
        rig.record(&rig.claude()).expect("recorded");
        let link = fs::symlink_metadata(rig.at(".claude.json")).expect("meta");
        assert!(link.is_symlink());
        assert!(text(&real).contains(&rig.home()));
    }

    #[test]
    fn a_file_that_cannot_be_trusted_to_be_whole_is_left_as_it_is() {
        let rig = Rig::new();
        let home = rig.home();
        for (trust, old) in [
            (rig.claude(), "{ \"secret\": "),
            (rig.claude(), "[\"secret\"]"),
            (rig.claude(), "\"secret\""),
            (rig.claude(), "{\"projects\": \"secret\"}"),
            (rig.claude(), "{\"projects\": {\"HOME\": \"secret\"}}"),
            (rig.grok(), "secret = "),
            (rig.grok(), "folders = \"secret\""),
            // Nothing can be added at the end of this one.
            (rig.grok(), "folders = { \"/secret\" = { trusted = true } }"),
        ] {
            let old = old.replace("HOME", &home);
            fs::write(&trust.path, &old).expect("write");
            let why = rig.record(&trust).expect_err(&old);
            assert!(!why.contains("secret"), "{why}");
            assert_eq!(text(&trust.path), old);
        }
        assert_eq!(
            rig.names(),
            [".claude.json", "team", "trusted_folders.toml"]
        );
    }

    #[test]
    fn a_file_that_may_not_be_read_or_written_is_left_as_it_is() {
        let rig = Rig::new();
        let trust = rig.claude();
        fs::write(&trust.path, "{}").expect("write");
        for refused in [0o400, 0o200] {
            set_mode(&trust.path, refused);
            rig.record(&trust).expect_err("refused");
            assert_eq!(mode(&trust.path), refused);
        }
        set_mode(&trust.path, 0o600);
        assert_eq!(text(&trust.path), "{}");

        // Its folder cannot be written, so nothing can be put beside it.
        set_mode(rig.dir.path(), 0o500);
        let refused = rig.record(&trust);
        set_mode(rig.dir.path(), 0o700);
        // Root writes anyway, and then there is nothing to see.
        if !is_root() {
            refused.expect_err("refused");
            assert_eq!(text(&trust.path), "{}");
        }

        fs::remove_file(&trust.path).expect("remove");
        fs::create_dir(&trust.path).expect("dir");
        rig.record(&trust).expect_err("a folder");
        fs::remove_dir(&trust.path).expect("remove");
        symlink(rig.at("nowhere"), &trust.path).expect("link");
        rig.record(&trust).expect_err("a link to nothing");
        assert!(!rig.at("nowhere").exists());
    }

    fn is_root() -> bool {
        // SAFETY: no arguments, cannot fail.
        unsafe { libc::geteuid() == 0 }
    }

    /// What the agent writes between zuis's read and its move must not be lost.
    #[test]
    fn a_file_that_changes_before_the_move_is_not_replaced() {
        let rig = Rig::new();
        let trust = rig.claude();
        let home = rig.at("team/home");
        for old in [Some("{}"), None] {
            let _ = fs::remove_file(&trust.path);
            if let Some(old) = old {
                fs::write(&trust.path, old).expect("write");
            }
            let agent = || fs::write(&trust.path, "{\"new\": 1}").expect("write");
            let why = record(&trust, &home, agent).expect_err("changed");
            assert!(why.contains("changed"), "{why}");
            assert_eq!(text(&trust.path), "{\"new\": 1}");
            assert_eq!(rig.names(), [".claude.json", "team"]);
        }
    }

    /// Neither start sees the other's half, and both entries are there.
    #[test]
    fn two_starts_at_once_are_both_recorded() {
        let rig = Rig::new();
        let trust = rig.claude();
        let homes: Vec<PathBuf> = (0..8).map(|i| rig.at(&format!("home-{i}"))).collect();
        for home in &homes {
            fs::create_dir(home).expect("home");
        }
        for _ in 0..20 {
            fs::write(&trust.path, "{}").expect("write");
            std::thread::scope(|scope| {
                for home in &homes {
                    let trust = &trust;
                    scope.spawn(move || record_trust(trust, home).expect("recorded"));
                }
            });
            let new: serde_json::Value = serde_json::from_str(&text(&trust.path)).expect("json");
            assert_eq!(new["projects"].as_object().expect("projects").len(), 8);
        }
    }
}
