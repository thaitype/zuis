//! A comment in the code names a document of `docs/design` with a ref tag: the word `ref` after an
//! at sign, one space and the key. This reads the keys and the `status` of the documents and the
//! comments of the code, and fails on a tag that names no document or a superseded one, on a key
//! with no tag, on a tag that cannot be read, and on a reference in the text of the public API.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Where the documents are: the principles, and one folder of specs for each crate.
const PRINCIPLES: &str = "docs/design/principles";
const SPECS: &str = "docs/design/spec";
/// What is scanned: each must be there and hold at least one file.
const SCANNED: [&str; 8] = [
    "crates",
    "web",
    "docker",
    "scripts",
    ".github",
    "api/types.d.ts",
    "api/types.test-d.ts",
    "Cargo.toml",
];
/// Installed and built files.
const SKIPPED: [&str; 3] = ["node_modules", "dist", "target"];
/// The schema is not scanned, and its comments keep their keys as they are: zuisd compares the
/// sha256 of each file with the one in the database, so a changed comment in a shipped file
/// would make zuisd refuse to open the database.
const SCHEMA: &str = "crates/zuis-store/schema";
/// The public API document. Its text is for users of the API, who do not have the design.
const API: &str = "api/openapi.json";
const TAG: &str = "@ref";

/// A document: `None` while it can be named, or what replaces it.
type Documents = BTreeMap<String, Option<String>>;

/// How the comments of a file are written.
#[derive(Clone, Copy, PartialEq)]
enum Syntax {
    Rust,
    /// TypeScript, JavaScript and JSON with comments.
    Script,
    Css,
    /// `#` to the end of the line: TOML, YAML, shell, Python and Dockerfiles.
    Hash,
}

/// The syntax of a file by its name. `None` for what is not scanned: Markdown, data and
/// pictures, and `api/schema.d.ts`, which is generated.
fn syntax(path: &str) -> Option<Syntax> {
    let name = path.rsplit('/').next()?;
    if name.starts_with("Dockerfile") {
        return Some(Syntax::Hash);
    }
    match name.rsplit_once('.')?.1 {
        "rs" => Some(Syntax::Rust),
        "ts" | "tsx" | "js" | "mjs" | "json" => Some(Syntax::Script),
        "css" => Some(Syntax::Css),
        "toml" | "yml" | "yaml" | "sh" | "py" => Some(Syntax::Hash),
        _ => None,
    }
}

/// The comments of `source`, line by line, each with its line number. It knows enough of each
/// syntax to leave the strings out, and no more.
fn comments(source: &str, syntax: Syntax) -> Vec<(usize, &str)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &source[i..];
        let line_end = i + rest.find('\n').unwrap_or(rest.len());
        let before = i.checked_sub(1).map(|at| bytes[at]);
        let slashes = matches!(syntax, Syntax::Rust | Syntax::Script);
        let (end, is_comment) = match bytes[i] {
            b'/' if slashes && rest.starts_with("//") => (line_end, true),
            b'/' if syntax != Syntax::Hash && rest.starts_with("/*") => {
                (i + block_length(rest, syntax == Syntax::Rust), true)
            }
            b'/' if syntax == Syntax::Script && starts_a_regex(&source[..i]) => {
                (i + regex_length(&source[i..line_end]), false)
            }
            b'#' if syntax == Syntax::Hash && before.is_none_or(|b| b.is_ascii_whitespace()) => {
                (line_end, true)
            }
            b'r' if syntax == Syntax::Rust => (i + raw_string_length(source, i), false),
            b'"' if syntax == Syntax::Rust => (i + quoted_length(rest), false),
            b'`' if syntax == Syntax::Script => (i + quoted_length(rest), false),
            b'\'' if syntax == Syntax::Rust => (i + char_length(rest), false),
            // Elsewhere a string ends on its line, and a quote after a letter is an apostrophe.
            b'"' | b'\'' if !before.is_some_and(|b| b.is_ascii_alphanumeric()) => {
                (i + quoted_length(&source[i..line_end]), false)
            }
            _ => (i + 1, false),
        };
        if is_comment {
            let first = 1 + source[..i].matches('\n').count();
            found.extend((first..).zip(source[i..end].lines()));
        }
        // `end` can stand inside a character of more than one byte.
        i = end.max(i + 1);
        while !source.is_char_boundary(i) {
            i += 1;
        }
    }
    found
}

/// The length of the block comment that `text` starts with. In Rust they nest.
fn block_length(text: &str, nests: bool) -> usize {
    let bytes = text.as_bytes();
    let (mut open, mut i) = (0, 0);
    while i < bytes.len() {
        if bytes[i..].starts_with(b"*/") {
            open -= 1;
            i += 2;
            if open == 0 {
                return i;
            }
        } else if bytes[i..].starts_with(b"/*") && (nests || open == 0) {
            open += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

/// The length of the string that `text` starts with, or 1 if its quote is never closed.
fn quoted_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == bytes[0] => return i + 1,
            _ => i += 1,
        }
    }
    1
}

/// The length of the Rust raw string at `at`, which holds an `r`, or 1 if none starts there.
fn raw_string_length(source: &str, at: usize) -> usize {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    let before = &source[..at];
    let before = before.strip_suffix(['b', 'c']).unwrap_or(before);
    let after = &source[at + 1..];
    let text = after.trim_start_matches('#');
    if before.ends_with(name) || !text.starts_with('"') {
        return 1;
    }
    let hashes = after.len() - text.len();
    let close = format!("\"{}", "#".repeat(hashes));
    let inside = &text[1..];
    let length = inside
        .find(&close)
        .map_or(inside.len(), |n| n + close.len());
    2 + hashes + length
}

/// The length of the Rust char literal that `text` starts with, or 1 for a lifetime.
fn char_length(text: &str) -> usize {
    let mut chars = text[1..].chars();
    match (chars.next(), chars.next()) {
        (Some('\\'), _) => text
            .get(3..)
            .and_then(|rest| rest.find('\''))
            .map_or(1, |n| n + 4),
        (Some(c), Some('\'')) => c.len_utf8() + 2,
        _ => 1,
    }
}

/// Whether a `/` after `before` can only start a regular expression, not divide.
fn starts_a_regex(before: &str) -> bool {
    before
        .trim_end()
        .ends_with(['=', '(', ',', ':', ';', '!', '&', '|', '?', '['])
}

/// The length of the regular expression that `line` starts with, or 1 if it is not closed.
fn regex_length(line: &str) -> usize {
    let (mut escaped, mut class) = (false, false);
    for (i, c) in line.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => return i + 1,
            _ => {}
        }
    }
    1
}

/// A letter, a digit, `_` or `-`: what a key cannot stand next to.
fn of_a_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether `word` is `<PREFIX>-<number>`.
fn is_key(word: &str) -> bool {
    word.split_once('-').is_some_and(|(prefix, number)| {
        !prefix.is_empty()
            && prefix.bytes().all(|b| b.is_ascii_uppercase())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

/// The keys of `text` that have no ref tag before them, by the prefixes there are.
fn bare_keys<'a>(text: &'a str, prefixes: &BTreeSet<&str>) -> Vec<&'a str> {
    let mut keys = Vec::new();
    for prefix in prefixes {
        for (at, _) in text.match_indices(prefix) {
            let before = &text[..at];
            let after = &text[at + prefix.len()..];
            let Some(number) = after.strip_prefix('-') else {
                continue;
            };
            let digits = number.bytes().take_while(u8::is_ascii_digit).count();
            let key = &text[at..at + prefix.len() + 1 + digits];
            // A tag that is badly spaced is reported as a tag, not here too.
            if digits > 0
                && !before.ends_with(of_a_word)
                && !number[digits..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                && !before.trim_end_matches([' ', ':']).ends_with(TAG)
            {
                keys.push(key);
            }
        }
    }
    keys
}

/// What is wrong in one line of a comment.
fn check_comment(text: &str, documents: &Documents, prefixes: &BTreeSet<&str>) -> Vec<String> {
    let mut errors = Vec::new();
    for (at, _) in text.match_indices(TAG) {
        let after = &text[at + TAG.len()..];
        let key = after.strip_prefix(' ').map(|rest| {
            let end = rest.find(|c| !of_a_word(c)).unwrap_or(rest.len());
            &rest[..end]
        });
        let Some(key) = key.filter(|key| is_key(key)) else {
            errors.push(format!(
                "cannot read the ref tag, write `{TAG} <KEY>`: {}",
                text[at..].trim_end()
            ));
            continue;
        };
        match documents.get(key) {
            None => errors.push(format!("no document {key}")),
            Some(Some(by)) => errors.push(format!("{key} is superseded, name {by}")),
            // A draft can be named: a spec is a draft while its code is being built.
            Some(None) => {}
        }
    }
    for key in bare_keys(text, prefixes) {
        errors.push(format!("{key} has no ref tag before it"));
    }
    errors
}

/// `files` are what is scanned, as (path from the root of the repository, text), and `api` is
/// the text of the API document. Each error names its file and line.
fn check(documents: &Documents, files: &[(String, String)], api: &str) -> Vec<String> {
    let prefixes: BTreeSet<&str> = documents
        .keys()
        .filter_map(|key| Some(key.split_once('-')?.0))
        .collect();
    let mut errors = Vec::new();
    if documents.is_empty() {
        errors.push("no document found".to_owned());
    }
    if files.is_empty() {
        errors.push("no file to scan".to_owned());
    }
    for (path, source) in files {
        let Some(syntax) = syntax(path) else { continue };
        for (line, text) in comments(source, syntax) {
            for error in check_comment(text, documents, &prefixes) {
                errors.push(format!("{path}:{line}: {error}"));
            }
        }
    }
    for (at, text) in api.lines().enumerate() {
        if text.contains(TAG) || !bare_keys(text, &prefixes).is_empty() {
            errors.push(format!(
                "{API}:{}: a reference in the public API text: {}",
                at + 1,
                text.trim()
            ));
        }
    }
    errors
}

/// What the frontmatter of a document says replaces it, if its `status` is `superseded`.
fn replacement(document: &str) -> Option<String> {
    let front = document.strip_prefix("---\n")?.split_once("\n---")?.0;
    let field = |name: &str| {
        front.lines().find_map(|line| {
            let value = line.strip_prefix(name)?.strip_prefix(':')?;
            Some(value.trim().trim_matches(['"', '\'']).to_owned())
        })
    };
    (field("status")? == "superseded")
        .then(|| field("superseded_by").unwrap_or_else(|| "what replaces it".into()))
}

/// The files under `path`, or `path` itself, as paths from `root`.
fn walk(root: &Path, path: &str, files: &mut Vec<String>) -> std::io::Result<()> {
    if path == SCHEMA {
        return Ok(());
    }
    if !std::fs::metadata(root.join(path))?.is_dir() {
        files.push(path.to_owned());
        return Ok(());
    }
    for entry in std::fs::read_dir(root.join(path))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link is not followed: what it points to is scanned where it is.
        if !SKIPPED.contains(&name.as_str()) && !entry.file_type()?.is_symlink() {
            walk(root, &format!("{path}/{name}"), files)?;
        }
    }
    Ok(())
}

/// The documents, the files to scan and the errors of what is not there.
fn read(root: &Path) -> (Documents, Vec<(String, String)>, Vec<String>) {
    let mut errors = Vec::new();
    let mut under = |path: &str, wanted: fn(&str) -> bool| {
        let mut paths = Vec::new();
        if let Err(e) = walk(root, path, &mut paths) {
            errors.push(format!("{path}: cannot be scanned: {e}"));
        }
        paths.retain(|path| wanted(path));
        if paths.is_empty() {
            errors.push(format!("{path}: no file found"));
        }
        paths.sort();
        paths
    };
    let markdown: fn(&str) -> bool = |path| path.ends_with(".md");
    let code: fn(&str) -> bool = |path| syntax(path).is_some();
    let named: Vec<String> = [PRINCIPLES, SPECS]
        .iter()
        .flat_map(|folder| under(folder, markdown))
        .collect();
    let scanned: Vec<String> = SCANNED.iter().flat_map(|path| under(path, code)).collect();
    let text = |path: &str| std::fs::read_to_string(root.join(path));
    let mut documents = Documents::new();
    for path in named {
        let name = path.rsplit('/').next().unwrap_or(&path);
        match text(&path) {
            Ok(document) => {
                documents.insert(
                    name.trim_end_matches(".md").to_owned(),
                    replacement(&document),
                );
            }
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    let mut files = Vec::new();
    for path in scanned {
        match text(&path) {
            Ok(source) => files.push((path, source)),
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    (documents, files, errors)
}

#[test]
fn every_reference_from_the_code_names_a_document() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (documents, files, mut errors) = read(&root);
    let api = std::fs::read_to_string(root.join(API)).expect(API);
    errors.extend(check(&documents, &files, &api));
    assert!(errors.is_empty(), "{errors:#?}");
}

/// Two documents that can be named, and one principle that another replaces.
fn documents() -> Documents {
    [
        ("CORE-1", None),
        ("CORE-4", None),
        ("PRN-8", Some("PRN-11")),
    ]
    .map(|(key, by)| (key.to_owned(), by.map(str::to_owned)))
    .into()
}

/// The errors of one file.
fn errors_of(path: &str, source: &str) -> Vec<String> {
    check(&documents(), &[(path.to_owned(), source.to_owned())], "")
}

#[test]
fn several_tags_on_a_line_are_good() {
    let source =
        "//! Two (@ref CORE-1, @ref CORE-4). And @ref CORE-4: `UTF-8`, SHA-256, XCORE-9.\n";
    assert_eq!(errors_of("a.rs", source), [""; 0]);
}

#[test]
fn a_tag_names_a_document() {
    let errors = errors_of("a.rs", "\n// @ref CORE-11\n");
    assert_eq!(errors, ["a.rs:2: no document CORE-11"]);
}

#[test]
fn a_tag_does_not_name_a_superseded_document() {
    let errors = errors_of("a.rs", "// @ref PRN-8\n");
    assert_eq!(errors, ["a.rs:1: PRN-8 is superseded, name PRN-11"]);
    assert_eq!(
        replacement("---\ntitle: t\nstatus: superseded\nsuperseded_by: PRN-11\n---\n"),
        Some("PRN-11".to_owned())
    );
    assert_eq!(replacement("---\nstatus: draft\n---\n"), None);
}

#[test]
fn a_key_has_a_tag() {
    for line in [
        "// CORE-1",
        "// (`CORE-4`)",
        "// @ref CORE-1, CORE-4",
        "// see CORE-99.",
        "// PRN-8",
    ] {
        let errors = errors_of("a.rs", line);
        assert!(
            errors.len() == 1 && errors[0].ends_with("has no ref tag before it"),
            "{line}: {errors:?}"
        );
    }
}

#[test]
fn a_tag_can_be_read() {
    for line in [
        "// @ref CORE-4a",
        "// @ref core-4",
        "// @ref",
        "// @ref  CORE-4",
        "// @ref: CORE-4",
        "// @refCORE-4",
        "// @ref CORE-4-like",
    ] {
        let errors = errors_of("a.rs", line);
        assert!(
            errors.len() == 1 && errors[0].starts_with("a.rs:1: cannot read the ref tag"),
            "{line}: {errors:?}"
        );
    }
}

#[test]
fn the_api_text_holds_no_reference() {
    for text in ["one row (CORE-1).", "one row, @ref CORE-1", "@ref"] {
        let api = format!("{{\n\"description\": \"{text}\"\n}}");
        let file = [("a.rs".to_owned(), String::new())];
        let errors = check(&documents(), &file, &api);
        assert!(
            errors.len() == 1 && errors[0].starts_with("api/openapi.json:2: a reference"),
            "{text}: {errors:?}"
        );
    }
}

#[test]
fn what_is_not_there_is_an_error() {
    let errors = check(&Documents::new(), &[], "");
    assert_eq!(errors, ["no document found", "no file to scan"]);
    let (_, _, errors) = read(Path::new("no-such-folder"));
    for path in [PRINCIPLES, SPECS].iter().chain(&SCANNED) {
        let part = format!("{path}: cannot be scanned");
        assert!(errors.iter().any(|e| e.starts_with(&part)), "{errors:?}");
    }
}

#[test]
fn only_comments_are_read() {
    for (path, source) in [
        ("a.rs", "let a = \"// CORE-1\";"),
        ("a.rs", "let a = r#\"\n// \"CORE-1\"\n\"#;"),
        (
            "a.rs",
            "let a = ('\"', \"\\\" // CORE-1\", '\\'', b\"# CORE-1\");",
        ),
        (
            "a.ts",
            "const a = ['http://CORE-1', \"/* CORE-1 */\", `\n// CORE-1`]",
        ),
        ("a.ts", "const a = s.replace(/\"'/g, '// CORE-1')"),
        ("a.css", "a { b: url(//CORE-1) }"),
        ("a.sh", "echo \"# CORE-1\" ${#CORE-1}"),
    ] {
        assert_eq!(errors_of(path, source), [""; 0], "{source}");
    }
    for (path, source) in [
        ("a.rs", "fn f<'a>(x: &'a str) {} // CORE-1"),
        ("a.rs", "/* /* */\nCORE-1 */"),
        ("a.tsx", "<p>don't</p> {/* it's\n CORE-1 */}"),
        ("a.ts", "const a = /[/*]/g // CORE-1"),
        ("a.css", "a {} /* CORE-1 */"),
        ("a.toml", "a = \"#\" # CORE-1"),
        ("docker/Dockerfile.user", "# CORE-1"),
    ] {
        let errors = errors_of(path, source);
        assert_eq!(errors.len(), 1, "{source}: {errors:?}");
    }
}
