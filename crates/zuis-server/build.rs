//! Puts the built web UI (`web/dist`) into `zuisd`. A build without it works
//! too, so that building the daemon does not need Node.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn collect(dir: &Path, prefix: &str, found: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_dir() {
            collect(&path, &format!("{prefix}{name}/"), found);
        } else {
            found.push((format!("{prefix}{name}"), path));
        }
    }
}

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("manifest dir")).join("../..");
    let dist = root.join("web/dist");
    // Cargo takes a path that is not there as changed, and would compile the
    // daemon again on every build. `web/dist` is ignored by git.
    let _ = fs::create_dir_all(&dist);
    println!("cargo::rerun-if-changed={}", dist.display());
    let notices = root.join("THIRD-PARTY-NOTICES.md");
    println!("cargo::rerun-if-changed={}", notices.display());

    let mut found = Vec::new();
    collect(&dist, "", &mut found);
    // Whoever gets the UI gets the licenses of what is in it.
    if !found.is_empty() && notices.is_file() {
        found.push(("third-party-notices.txt".into(), notices));
    }
    found.sort();

    let mut code = String::from("static FILES: &[(&str, &[u8])] = &[\n");
    for (name, path) in found {
        let path = path.canonicalize().expect("path");
        writeln!(
            code,
            "    ({name:?}, include_bytes!({:?})),",
            path.display().to_string()
        )
        .expect("write");
    }
    code.push_str("];\n");
    let out = Path::new(&env::var("OUT_DIR").expect("out dir")).join("ui_files.rs");
    fs::write(out, code).expect("ui_files.rs");
}
