//! The security boundaries catalog (@ref PRN-15): each guarantee it lists is proved by a test that
//! names it in a line `// @proves <id>`, or says in `not_tested` why none does. This reads the
//! ids of the catalog and scans the test files, never the prose, and it does not run the tests:
//! `cargo test` does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;

const CATALOG: &str = "docs/design/catalog/security-boundaries.md";
/// This file, whose own broken examples are not markers.
const ITSELF: &str = "crates/zuis-server/tests/security_catalog.rs";

#[derive(Deserialize)]
struct Catalog {
    boundaries: Vec<Boundary>,
}

#[derive(Deserialize)]
struct Boundary {
    id: String,
    specs: Vec<String>,
    guarantees: Vec<Guarantee>,
    limits: Vec<Limit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guarantee {
    id: String,
    #[serde(rename = "claim")]
    _claim: String,
    not_tested: Option<String>,
}

#[derive(Deserialize)]
struct Limit {
    id: String,
}

#[derive(Default)]
struct Report {
    errors: Vec<String>,
    /// What has no test and why, and what only a run with Docker proves. They fail nothing.
    notes: Vec<String>,
}

/// For each id that a marker names, whether every such marker says `(docker)`.
type Proved = BTreeMap<String, bool>;

/// `text` is the catalog file, `files` are the test files as (path from the root of the
/// repository, text), and `keys` are the spec keys there are.
fn check(text: &str, files: &[(String, String)], keys: &BTreeSet<String>) -> Report {
    let mut report = Report::default();
    let Some((_, body)) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
    else {
        report.errors.push("no frontmatter".into());
        return report;
    };
    let catalog: Catalog = match serde_json::from_str(body) {
        Ok(catalog) => catalog,
        Err(e) => {
            report.errors.push(format!("the body: {e}"));
            return report;
        }
    };
    if catalog.boundaries.is_empty() {
        report.errors.push("no boundaries".into());
    }
    if files.is_empty() {
        report.errors.push("no test file to scan".into());
        return report;
    }
    let guarantees: BTreeSet<&str> = catalog
        .boundaries
        .iter()
        .flat_map(|b| b.guarantees.iter().map(|g| g.id.as_str()))
        .collect();
    let mut proved = Proved::new();
    for (path, source) in files {
        scan(path, source, &guarantees, &mut proved, &mut report);
    }
    let mut ids = BTreeSet::new();
    for boundary in &catalog.boundaries {
        let id = &boundary.id;
        if !is_name(id) {
            report.errors.push(format!("{id}: not a boundary id"));
        }
        if !ids.insert(id.clone()) {
            report.errors.push(format!("{id}: the id is used twice"));
        }
        for key in boundary.specs.iter().filter(|key| !keys.contains(*key)) {
            report.errors.push(format!("{id}: no spec {key}"));
        }
        let inside = boundary.guarantees.iter().map(|g| &g.id);
        for child in inside.chain(boundary.limits.iter().map(|l| &l.id)) {
            let name = child.strip_prefix(id).and_then(|n| n.strip_prefix('.'));
            if !name.is_some_and(is_name) {
                report.errors.push(format!("{child}: not an id of {id}"));
            }
            if !ids.insert(child.clone()) {
                report.errors.push(format!("{child}: the id is used twice"));
            }
        }
        for guarantee in &boundary.guarantees {
            check_guarantee(guarantee, &proved, &mut report);
        }
    }
    report
}

fn check_guarantee(guarantee: &Guarantee, proved: &Proved, report: &mut Report) {
    let id = &guarantee.id;
    match (&guarantee.not_tested, proved.get(id)) {
        (Some(_), Some(_)) => report
            .errors
            .push(format!("{id}: both a marker and not_tested")),
        (None, None) => report
            .errors
            .push(format!("{id}: neither a marker nor not_tested")),
        (Some(why), None) if why.trim().is_empty() => {
            report.errors.push(format!("{id}: not_tested says nothing"))
        }
        (Some(why), None) => report.notes.push(format!("{id}: {why}")),
        (None, Some(true)) => report
            .notes
            .push(format!("{id}: proved only in a run with Docker")),
        _ => {}
    }
}

/// Reads the markers of one file. A marker belongs to the `fn` that follows it with only
/// comments and attributes between.
fn scan(
    path: &str,
    source: &str,
    guarantees: &BTreeSet<&str>,
    proved: &mut Proved,
    report: &mut Report,
) {
    // What stands above the next item: its markers, by line and id, and its attributes.
    let mut markers: Vec<(usize, &str)> = Vec::new();
    let mut attributes: Vec<String> = Vec::new();
    let mut lines = source.lines().map(str::trim).enumerate();
    while let Some((at, line)) = lines.next() {
        let number = at + 1;
        if begins_as_marker(line) {
            let Some((id, docker)) = marker(line) else {
                report
                    .errors
                    .push(format!("{path}:{number}: not a marker: {line}"));
                continue;
            };
            if !guarantees.contains(id) {
                report
                    .errors
                    .push(format!("{path}:{number}: no guarantee {id}"));
                continue;
            }
            if markers.iter().any(|(_, other)| *other == id) {
                report
                    .errors
                    .push(format!("{path}:{number}: {id} twice on one test"));
            }
            *proved.entry(id.to_owned()).or_insert(true) &= docker;
            markers.push((number, id));
        } else if line.starts_with("#[") {
            // An attribute can go over several lines: up to its last bracket.
            let mut attribute = line.to_owned();
            while open_brackets(&attribute) > 0 {
                let Some((_, more)) = lines.next() else { break };
                attribute.push_str(more);
            }
            attributes.push(attribute);
        } else if line.starts_with("//") {
        } else {
            if !markers.is_empty() {
                check_marked(path, line, &markers, &attributes, report);
                markers.clear();
            }
            // A blank line parts a marker from a test, but not an attribute from its item.
            if !line.is_empty() {
                attributes.clear();
            }
        }
    }
    for (number, _) in markers {
        report
            .errors
            .push(format!("{path}:{number}: the marker is not on a test"));
    }
}

/// The `item` line below `markers` must be the `fn` of a test that runs.
fn check_marked(
    path: &str,
    item: &str,
    markers: &[(usize, &str)],
    attributes: &[String],
    report: &mut Report,
) {
    let is_fn = item.starts_with("fn ") || item.starts_with("async fn ");
    let is_test = attributes.iter().any(|a| {
        a.starts_with("#[test]")
            || a.starts_with("#[tokio::test]")
            || a.starts_with("#[tokio::test(")
    });
    let ignored = attributes
        .iter()
        .any(|a| a.starts_with("#[ignore") || a.starts_with("#[cfg_attr") && a.contains("ignore"));
    let wrong = if !(is_fn && is_test) {
        "the marker is not on a test"
    } else if ignored {
        "the marker is on an ignored test"
    } else {
        return;
    };
    for (number, _) in markers {
        report.errors.push(format!("{path}:{number}: {wrong}"));
    }
}

/// Whether `line` is a marker, or looks like one: the form without `@` and the one in a doc
/// comment are errors, so that no marker is lost in silence.
fn begins_as_marker(line: &str) -> bool {
    ["// @proves", "/// @proves", "// proves", "/// proves"]
        .iter()
        .any(|start| line.starts_with(start))
}

/// The id of `// @proves <id>` or `// @proves <id> (docker)`, and whether it says `(docker)`.
fn marker(line: &str) -> Option<(&str, bool)> {
    let rest = line.strip_prefix("// @proves ")?;
    let (id, docker) = match rest.strip_suffix(" (docker)") {
        Some(id) => (id, true),
        None => (rest, false),
    };
    (!id.is_empty() && !id.contains(char::is_whitespace)).then_some((id, docker))
}

/// How many `[` of `text` are still open, leaving out those in a string.
fn open_brackets(text: &str) -> i32 {
    let (mut open, mut string, mut escaped) = (0, false, false);
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if string => escaped = true,
            '"' => string = !string,
            '[' if !string => open += 1,
            ']' if !string => open -= 1,
            _ => {}
        }
    }
    open
}

/// `[a-z][a-z0-9-]*`.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The names of the files of `docs/design/spec/<crate>/`, without `.md`.
fn spec_keys(root: &Path) -> BTreeSet<String> {
    let folders = std::fs::read_dir(root.join("docs/design/spec")).expect("the specs");
    folders
        .flat_map(|folder| std::fs::read_dir(folder.expect("entry").path()).expect("a folder"))
        .filter_map(|file| {
            let name = file.expect("entry").file_name().into_string().ok()?;
            Some(name.strip_suffix(".md")?.to_owned())
        })
        .collect()
}

/// Every `.rs` file under `crates/*/tests`, subfolders too, except this one.
fn test_files(root: &Path) -> Vec<(String, String)> {
    let crates = std::fs::read_dir(root.join("crates")).expect("crates");
    let mut folders: Vec<_> = crates
        .map(|c| c.expect("entry").path().join("tests"))
        .filter(|tests| tests.is_dir())
        .collect();
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a test folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.strip_prefix(root).expect("under the root");
                let name = name.to_str().expect("utf8").to_owned();
                if name != ITSELF {
                    let text = std::fs::read_to_string(&path).expect("a test file");
                    files.push((name, text));
                }
            }
        }
    }
    files.sort();
    files
}

#[test]
fn every_guarantee_of_the_security_catalog_is_proved_or_says_why_not() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Without `..`, so that the paths of the files can be told from the root.
    let root = root.canonicalize().expect("the root");
    let text = std::fs::read_to_string(root.join(CATALOG)).expect(CATALOG);
    let report = check(&text, &test_files(&root), &spec_keys(&root));
    for note in &report.notes {
        println!("note: {note}");
    }
    assert!(report.errors.is_empty(), "{CATALOG}: {:#?}", report.errors);
}

/// The report on a catalog of one boundary `b`, with its limit `b.l`, and one test file.
fn report_of(specs: &str, guarantees: &str, source: &str) -> Report {
    let text = format!(
        "---\ntitle: t\n---\n\n{{\"boundaries\": [{{\"id\": \"b\", \"specs\": [{specs}], \
         \"guarantees\": [{guarantees}], \"limits\": [{{\"id\": \"b.l\"}}]}}]}}\n"
    );
    let files = [("t.rs".to_owned(), source.to_owned())];
    check(&text, &files, &BTreeSet::from(["CORE-1".to_owned()]))
}

/// A guarantee `b.<name>` with `rest` as its other fields.
fn guarantee(name: &str, rest: &str) -> String {
    format!("{{\"id\": \"b.{name}\", \"claim\": \"c\"{rest}}}")
}

/// Asserts that the only error of the guarantee `b.a` with these tests holds `part`.
fn refused(source: &str, part: &str) {
    let errors = report_of("\"CORE-1\"", &guarantee("a", ""), source).errors;
    assert!(
        errors.len() == 1 && errors[0].contains(part),
        "{part}: {errors:?}"
    );
}

const GOOD: &str = "// @proves b.a\n#[test]\nfn plain() {}\n";

#[test]
fn a_good_catalog_has_no_error_and_no_note() {
    let source = "
/// A doc comment above the marker.
// @proves b.a
#[tokio::test(
    flavor = \"multi_thread\"
)]
// A comment between.
async fn of_tokio() {}

    // @proves b.a (docker)
    #[test]
    fn indented() {}
";
    let report = report_of("\"CORE-1\"", &guarantee("a", ""), source);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.notes.is_empty(), "{:?}", report.notes);
}

#[test]
fn a_guarantee_that_only_docker_proves_is_a_note() {
    let source = "// @proves b.a (docker)\n#[test]\nfn f() {}\n";
    let report = report_of("", &guarantee("a", ""), source);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.notes, ["b.a: proved only in a run with Docker"]);
}

#[test]
fn a_guarantee_has_a_marker_or_says_why_not() {
    refused("", "b.a: neither");
    let why = |why: &str| guarantee("a", &format!(", \"not_tested\": \"{why}\""));
    let errors = report_of("", &why("why"), GOOD).errors;
    assert_eq!(errors, ["b.a: both a marker and not_tested"]);
    let errors = report_of("", &why(" "), "").errors;
    assert_eq!(errors, ["b.a: not_tested says nothing"]);
}

#[test]
fn a_guarantee_with_no_test_is_a_note_with_its_reason_and_no_error() {
    for why in ["MISSING: to do", "it cannot be tested here"] {
        let untested = guarantee("a", &format!(", \"not_tested\": \"{why}\""));
        let report = report_of("", &untested, "");
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.notes, [format!("b.a: {why}")]);
    }
}

#[test]
fn a_marker_names_a_guarantee() {
    for id in ["b.gone", "b.l", "b"] {
        let source = format!("{GOOD}// @proves {id}\n#[test]\nfn f() {{}}\n");
        refused(&source, &format!("t.rs:4: no guarantee {id}"));
    }
}

#[test]
fn a_marker_is_on_a_test() {
    for not_a_test in [
        "// @proves b.a\nfn helper() {}\n",
        "// @proves b.a\n\n#[test]\nfn parted() {}\n",
        "// @proves b.a\n#[test]\nstruct S;\n",
        "#[test]\n// @proves b.a\n\nfn parted() {}\n",
        "// @proves b.a\n",
        // The test it was on is gone, and the next one has no marker of its own.
        "// @proves b.a\n\n#[test]\nfn next() {}\n",
    ] {
        refused(not_a_test, "the marker is not on a test");
    }
}

#[test]
fn a_marker_is_not_on_an_ignored_test() {
    for ignored in [
        "// @proves b.a\n#[test]\n#[ignore]\nfn f() {}\n",
        "// @proves b.a\n#[ignore = \"needs [herdr\"]\n#[test]\nfn f() {}\n",
        "#[ignore]\n// @proves b.a\n#[test]\nfn f() {}\n",
        "#[ignore]\n\n// @proves b.a\n#[test]\nfn f() {}\n",
        "// @proves b.a\n#[test]\n#[cfg_attr(unix, ignore)]\nfn f() {}\n",
    ] {
        refused(ignored, "on an ignored test");
    }
}

#[test]
fn a_line_that_begins_as_a_marker_is_one() {
    for line in [
        "// @proves",
        "/// @proves b.a",
        "// proves b.a",
        "/// proves b.a",
        "// @proves b.a b.l",
        "// @proves b.a (Docker)",
        "// @proves  b.a",
        "// @proves: b.a",
    ] {
        refused(&format!("{GOOD}{line}\n"), "t.rs:4: not a marker");
    }
}

#[test]
fn a_marker_is_once_on_a_test() {
    refused(
        &format!("// @proves b.a (docker)\n{GOOD}"),
        "twice on one test",
    );
}

#[test]
fn an_id_is_of_its_boundary_and_used_once() {
    let twice = format!("{}, {}", guarantee("a", ""), guarantee("a", ""));
    assert_eq!(
        report_of("", &twice, GOOD).errors,
        ["b.a: the id is used twice"]
    );
    let other = guarantee("a", "").replace("b.a", "c.a");
    let errors = report_of("", &other, &GOOD.replace("b.a", "c.a")).errors;
    assert_eq!(errors, ["c.a: not an id of b"]);
}

#[test]
fn an_unknown_spec_key_is_refused() {
    let errors = report_of("\"CORE-99\"", &guarantee("a", ""), GOOD).errors;
    assert_eq!(errors, ["b: no spec CORE-99"]);
}

#[test]
fn a_test_path_cannot_come_back_to_the_catalog() {
    for field in ["\"tests\": []", "\"needs\": \"docker\""] {
        let errors = report_of("", &guarantee("a", &format!(", {field}")), GOOD).errors;
        assert!(
            errors.len() == 1 && errors[0].contains("unknown field"),
            "{field}: {errors:?}"
        );
    }
}

#[test]
fn a_catalog_that_cannot_be_read_or_checked_is_refused() {
    let keys = BTreeSet::new();
    let file = [("t.rs".to_owned(), String::new())];
    let empty = "---\nt: 1\n---\n{\"boundaries\": []}";
    for (text, files, part) in [
        ("{}", &file[..], "no frontmatter"),
        ("---\nt: 1\n---\nnot json", &file[..], "the body"),
        (empty, &file[..], "no boundaries"),
    ] {
        let errors = check(text, files, &keys).errors;
        assert!(
            errors.len() == 1 && errors[0].contains(part),
            "{part}: {errors:?}"
        );
    }
    let errors = check(empty, &[], &keys).errors;
    assert_eq!(errors, ["no boundaries", "no test file to scan"]);
}
