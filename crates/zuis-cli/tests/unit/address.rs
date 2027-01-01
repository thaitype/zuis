use std::os::unix::fs::PermissionsExt;

use super::*;

/// A `ZUIS_HOME` whose address file holds `text`.
fn home(text: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("node/state/url");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    if let Some(text) = text {
        fs::write(&file, text).unwrap();
    }
    (dir, file)
}

fn find_in(given: Option<&str>, dir: &tempfile::TempDir) -> Result<Address, Unknown> {
    let home = dir.path().to_str().unwrap().to_owned();
    find(given.map(str::to_owned), &|name| {
        (name == "ZUIS_HOME").then(|| home.clone())
    })
}

#[test]
fn the_file_is_taken_and_without_one_the_default() {
    let (dir, file) = home(Some("http://[::1]:7001\n"));
    let found = find_in(None, &dir).unwrap();
    assert_eq!(found.url, "http://[::1]:7001");
    assert_eq!(found.file, Some(file));
    let (dir, _) = home(None);
    let found = find_in(None, &dir).unwrap();
    assert_eq!((found.url.as_str(), found.file), (DEFAULT, None));
    // Nothing says where the home is.
    assert_eq!(find(None, &|_| None).unwrap().url, DEFAULT);
}

#[test]
fn a_broken_file_is_refused_and_never_leads_to_the_default() {
    let long = format!("http://{}\n", "a".repeat(2000));
    for text in [
        "",
        "\n",
        "zuisd\n",
        "unix:/run/x.sock\n",
        "http://127.0.0.1:1\nhttp://127.0.0.1:2\n",
        "http://\n",
        &long,
    ] {
        let (dir, file) = home(Some(text));
        let Err(Unknown::Broken(said)) = find_in(None, &dir) else {
            panic!("{text:?} was taken");
        };
        assert!(said.starts_with(file.to_str().unwrap()), "{said}");
        assert!(said.ends_with(WAY_OUT), "{said}");
        // An address that is given wins before the file is looked at.
        let given = find_in(Some("http://127.0.0.1:9"), &dir).unwrap();
        assert_eq!(given.url, "http://127.0.0.1:9");
        assert_eq!(given.file, None);
    }
    let (dir, file) = home(Some("http://127.0.0.1:1\n"));
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads it all the same.
    if fs::read(&file).is_err() {
        assert!(matches!(find_in(None, &dir), Err(Unknown::Broken(_))));
    }
    // A folder where the file should be.
    let (dir, file) = home(None);
    fs::create_dir(file).unwrap();
    assert!(matches!(find_in(None, &dir), Err(Unknown::Broken(_))));
}

#[test]
fn a_relative_home_is_a_mistake_of_the_person() {
    let relative = |name: &str| (name == "ZUIS_HOME").then(|| "rel".to_owned());
    assert!(matches!(find(None, &relative), Err(Unknown::Usage(_))));
}
