//! The security boundaries catalog (PRN-15): every test it names exists, and its ids, spec keys
//! and fields are well formed. It reads the catalog and never the prose, and it does not run the
//! named tests: `cargo test` does.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

const CATALOG: &str = "docs/design/catalog/security-boundaries.md";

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
    #[serde(default)]
    tests: Vec<Test>,
    not_tested: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Test {
    test: String,
    needs: Option<String>,
}

#[derive(Deserialize)]
struct Limit {
    id: String,
}

#[derive(Default)]
struct Report {
    errors: Vec<String>,
    /// The tests still to write. They fail nothing.
    notes: Vec<String>,
}

/// `text` is the catalog file, `read` gives the text of a file by its path from the root of the
/// repository, and `keys` are the spec keys there are.
fn check(text: &str, read: &dyn Fn(&str) -> Option<String>, keys: &BTreeSet<String>) -> Report {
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
            check_guarantee(guarantee, read, &mut report);
        }
    }
    report
}

fn check_guarantee(
    guarantee: &Guarantee,
    read: &dyn Fn(&str) -> Option<String>,
    report: &mut Report,
) {
    let id = &guarantee.id;
    match (&guarantee.not_tested, guarantee.tests.is_empty()) {
        (Some(_), false) => report
            .errors
            .push(format!("{id}: both tests and not_tested")),
        (None, true) => report
            .errors
            .push(format!("{id}: neither tests nor not_tested")),
        (Some(why), true) if why.trim().is_empty() => {
            report.errors.push(format!("{id}: not_tested says nothing"))
        }
        (Some(why), true) if why.starts_with("MISSING") => {
            report.notes.push(format!("{id}: {why}"))
        }
        _ => {}
    }
    for Test { test, needs } in &guarantee.tests {
        if needs.as_deref().is_some_and(|n| n != "docker") {
            report
                .errors
                .push(format!("{id}: needs is not \"docker\": {test}"));
        }
        let Some((path, name)) = test.split_once("::") else {
            report
                .errors
                .push(format!("{id}: not <path>::<function>: {test}"));
            continue;
        };
        match read(path) {
            None => report.errors.push(format!("{id}: no file {path}")),
            Some(source) if !has_test(&source, name) => report
                .errors
                .push(format!("{id}: no test {name} in {path}")),
            Some(_) => {}
        }
    }
}

/// `[a-z][a-z0-9-]*`.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether `source` has `fn <name>` within 3 lines after a test attribute.
fn has_test(source: &str, name: &str) -> bool {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let plain = format!("fn {name}(");
    let of_async = format!("async {plain}");
    lines.iter().enumerate().any(|(at, line)| {
        (line.starts_with(&plain) || line.starts_with(&of_async))
            && lines[at.saturating_sub(3)..at].iter().any(|before| {
                *before == "#[test]"
                    || *before == "#[tokio::test]"
                    || before.starts_with("#[tokio::test(")
            })
    })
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

#[test]
fn the_security_catalog_names_only_tests_that_exist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(root.join(CATALOG)).expect(CATALOG);
    let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
    let report = check(&text, &read, &spec_keys(&root));
    for note in &report.notes {
        println!("note: {note}");
    }
    assert!(report.errors.is_empty(), "{CATALOG}: {:#?}", report.errors);
}

const SOURCE: &str = "
#[test]
fn plain() {}

#[tokio::test(flavor = \"multi_thread\")]
/// A line between.
async fn of_tokio() {}

fn helper() {}
";

/// The report on a catalog of one boundary `b`.
fn report_of(specs: &str, guarantees: &str) -> Report {
    let text = format!(
        "---\ntitle: t\n---\n\n{{\"boundaries\": [{{\"id\": \"b\", \"specs\": [{specs}], \
         \"guarantees\": [{guarantees}], \"limits\": []}}]}}\n"
    );
    let read = |path: &str| (path == "t.rs").then(|| SOURCE.to_owned());
    check(&text, &read, &BTreeSet::from(["CORE-1".to_owned()]))
}

/// A guarantee `b.<name>` with `rest` as its other fields.
fn guarantee(name: &str, rest: &str) -> String {
    format!("{{\"id\": \"b.{name}\", \"claim\": \"c\", {rest}}}")
}

/// Asserts that the only error of the guarantees holds `part`.
fn refused(guarantees: &str, part: &str) {
    let errors = report_of("\"CORE-1\"", guarantees).errors;
    assert!(
        errors.len() == 1 && errors[0].contains(part),
        "{part}: {errors:?}"
    );
}

const GOOD: &str =
    r#""tests": [{"test": "t.rs::plain"}, {"test": "t.rs::of_tokio", "needs": "docker"}]"#;

#[test]
fn a_good_catalog_has_no_error_and_no_note() {
    let report = report_of("\"CORE-1\"", &guarantee("a", GOOD));
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.notes.is_empty(), "{:?}", report.notes);
}

#[test]
fn a_test_that_is_not_there_is_refused() {
    let test = |t: &str| guarantee("a", &format!("\"tests\": [{{\"test\": \"{t}\"}}]"));
    refused(&test("t.rs::gone"), "no test gone");
    refused(&test("t.rs::plai"), "no test plai");
    refused(&test("t.rs::helper"), "no test helper");
    refused(&test("gone.rs::plain"), "no file gone.rs");
    refused(&test("t.rs"), "not <path>::<function>");
}

#[test]
fn a_guarantee_has_tests_or_says_why_not() {
    let both = format!("{GOOD}, \"not_tested\": \"why\"");
    refused(&guarantee("a", &both), "both tests and not_tested");
    refused(&guarantee("a", "\"tests\": []"), "neither");
    refused(&guarantee("a", "\"not_tested\": \" \""), "says nothing");
}

#[test]
fn a_missing_test_is_a_note_and_no_error() {
    let report = report_of("", &guarantee("a", "\"not_tested\": \"MISSING: to do\""));
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.notes, ["b.a: MISSING: to do"]);
}

#[test]
fn an_id_is_of_its_boundary_and_used_once() {
    let twice = format!("{}, {}", guarantee("a", GOOD), guarantee("a", GOOD));
    refused(&twice, "used twice");
    refused(&guarantee("A", GOOD), "not an id of b");
    let other = guarantee("a", GOOD).replace("b.a", "c.a");
    refused(&other, "not an id of b");
}

#[test]
fn an_unknown_spec_key_is_refused() {
    let errors = report_of("\"CORE-99\"", &guarantee("a", GOOD)).errors;
    assert_eq!(errors, ["b: no spec CORE-99"]);
}

#[test]
fn needs_is_docker_and_no_field_is_unknown() {
    let needs = r#""tests": [{"test": "t.rs::plain", "needs": "root"}]"#;
    refused(&guarantee("a", needs), "needs is not");
    let misspelled = r#""tests": [{"test": "t.rs::plain", "need": "docker"}]"#;
    refused(&guarantee("a", misspelled), "unknown field `need`");
    let extra = format!("{GOOD}, \"nottested\": \"x\"");
    refused(&guarantee("a", &extra), "unknown field `nottested`");
}

#[test]
fn a_catalog_that_cannot_be_read_is_refused() {
    let read = |_: &str| None;
    let keys = BTreeSet::new();
    for (text, part) in [
        ("{}", "no frontmatter"),
        ("---\nt: 1\n---\nnot json", "the body"),
        ("---\nt: 1\n---\n{\"boundaries\": []}", "no boundaries"),
    ] {
        let errors = check(text, &read, &keys).errors;
        assert!(
            errors.len() == 1 && errors[0].contains(part),
            "{part}: {errors:?}"
        );
    }
}
