//! The home of a bot is made by one function, for zuisd and for a runner.

use std::collections::BTreeMap;
use std::path::Path;

use zuis_core::{BotName, ErrorCode, HomeMaker};
use zuis_server::home::HomeDirs;

/// Every file under `root` but git's own, with its bytes.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if name == ".git" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn zuisd_and_a_runner_make_the_same_home() {
    let dir = tempfile::tempdir().unwrap();
    let by_zuisd = dir.path().join("a");
    let by_runner = dir.path().join("b");
    let maker = HomeDirs::in_dir(dir.path().join("unused"));
    maker
        .create(
            &BotName::new("bot").unwrap(),
            Some(by_zuisd.clone()),
            "CLAUDE.md",
        )
        .unwrap();
    zuis_botfiles::make_home(&by_runner, "bot", "CLAUDE.md").unwrap();
    assert!(by_zuisd.join(".git").is_dir() && by_runner.join(".git").is_dir());
    let (a, b) = (files(&by_zuisd), files(&by_runner));
    assert_eq!(a, b);
    assert_eq!(
        a.keys().map(String::as_str).collect::<Vec<_>>(),
        [".gitignore", "CLAUDE.md"]
    );
    // The text the agent is given, byte for byte.
    assert_eq!(
        String::from_utf8(a["CLAUDE.md"].clone()).unwrap(),
        "# bot\n\nYou are the bot \"bot\". Messages reach you through zuis.\n\n\
         A message that starts with `<sender>NAME</sender>` comes from the bot NAME. \
         To answer it, run `zuis send NAME \"...\"`.\n"
    );
    assert_eq!(a[".gitignore"], b".env\n*.log\n");
}

#[test]
fn a_home_that_has_files_is_refused_by_both() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("h");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(home.join("mine.txt"), "keep").unwrap();
    let error = zuis_botfiles::make_home(&home, "bot", "CLAUDE.md").unwrap_err();
    assert_eq!(error.code, ErrorCode::HomeNotEmpty);
    // It names the folder and the ways out (@ref SERVER-11).
    let said = format!(
        "{} exists and is not empty. It may be the home of a removed bot: use another name, \
         give --home, or move the folder away.",
        home.display()
    );
    assert_eq!(error.message, said);
    assert_eq!(std::fs::read(home.join("mine.txt")).unwrap(), b"keep");
    assert!(!home.join(".git").exists());
    // A file where the home should be.
    let file = dir.path().join("f");
    std::fs::write(&file, "x").unwrap();
    assert_eq!(
        zuis_botfiles::make_home(&file, "bot", "CLAUDE.md")
            .unwrap_err()
            .code,
        ErrorCode::HomeNotEmpty
    );
    // Not an absolute path.
    assert_eq!(
        zuis_botfiles::make_home(Path::new("rel"), "bot", "CLAUDE.md")
            .unwrap_err()
            .code,
        ErrorCode::InvalidRequest
    );
}
