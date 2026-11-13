//! IN-1, IN-6: the catalogue and the code agree. Every key the code names
//! is in the catalogue, and every key in the catalogue is named by the code.
//!
//! Keys are found as string literals in the workspace's Rust sources, however
//! the code passes them on: to `i18n::t`, through `tr_in`, returned by a
//! `key()` method, or kept in a table. A literal counts as a key when it is
//! shaped like one (`palette.dark`) and starts with a namespace the catalogue
//! uses.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Keys for features of a later milestone, kept so that their translations
/// are written once: the count panel (§10) and the emphasis chooser.
const RESERVED: &[&str] =
    &["count.paper", "count.paragraphs", "count.reading", "unit.minutes", "unit.pages", "mark.standard"];

/// Extensions of the project's file names, which are shaped like keys
/// (`project.ruqoku`, `item.toml`).
const FILE_EXTENSIONS: &[&str] = &["json", "ruqoku", "toml", "txt"];

#[test]
fn every_named_key_exists() {
    let found = scan();
    let have = catalogue();
    let missing: Vec<String> = found
        .iter()
        .filter(|(k, _)| !have.contains(k.as_str()))
        .map(|(k, files)| format!("{k} ({})", files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", ")))
        .collect();
    assert!(
        missing.is_empty(),
        "keys missing from the catalogue: {missing:#?}\n(a file name the scan mistook for a key needs its \
         extension in FILE_EXTENSIONS)"
    );
}

#[test]
fn every_catalogue_key_is_named() {
    let found = scan();
    let used: BTreeSet<&str> = found
        .iter()
        .filter(|(_, files)| files.iter().any(|f| f.components().any(|c| c.as_os_str() == "src")))
        .map(|(k, _)| k.as_str())
        .collect();
    let unused: Vec<&str> =
        catalogue().into_iter().filter(|k| !used.contains(k) && !RESERVED.contains(k)).collect();
    assert!(unused.is_empty(), "catalogue keys no code names: {unused:?}");
    let stale: Vec<&&str> = RESERVED.iter().filter(|k| used.contains(**k) || !catalogue().contains(**k)).collect();
    assert!(stale.is_empty(), "reserved keys now used or gone; take them off RESERVED: {stale:?}");
}

/// The scan finds keys of every kind: a call, a `key()` method and `tr_in`.
#[test]
fn the_scan_sees_keys_however_they_are_named() {
    let found = scan();
    assert!(found.len() > 200, "{} keys found", found.len());
    for k in ["save.failed", "palette.dark", "template.chapter1", "cmd.split_right"] {
        assert!(found.contains_key(k), "{k}");
    }
    for k in ["item.toml", "project.ruqoku"] {
        assert!(!found.contains_key(k), "{k}");
    }
}

fn catalogue() -> BTreeSet<&'static str> {
    ruqoku_core::i18n::keys().map(String::as_str).collect()
}

/// Key-shaped literals of the workspace's sources, with the files naming them.
fn scan() -> BTreeMap<String, BTreeSet<PathBuf>> {
    let namespaces: BTreeSet<&str> = catalogue().into_iter().filter_map(|k| k.split('.').next()).collect();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // This file's own lists name keys without using them.
    let this = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("i18n_keys.rs");
    let mut files = Vec::new();
    for c in fs::read_dir(crates).unwrap().flatten() {
        for dir in ["src", "tests", "benches"] {
            rust_files(&c.path().join(dir), &mut files);
        }
    }
    assert!(files.len() > 20, "{} source files under {}", files.len(), crates.display());
    let mut found: BTreeMap<String, BTreeSet<PathBuf>> = BTreeMap::new();
    for f in files {
        if f == this {
            continue;
        }
        let src = fs::read_to_string(&f).unwrap();
        for lit in string_literals(&src) {
            let first = lit.split('.').next().unwrap_or_default();
            let last = lit.rsplit('.').next().unwrap_or_default();
            if is_key_shaped(&lit) && namespaces.contains(first) && !FILE_EXTENSIONS.contains(&last) {
                let rel = f.strip_prefix(crates).unwrap_or(&f).to_path_buf();
                found.entry(lit).or_default().insert(rel);
            }
        }
    }
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// `namespace.name` and deeper: lowercase ASCII, digits and underscores.
fn is_key_shaped(s: &str) -> bool {
    let mut parts = s.split('.');
    let first = parts.next().unwrap_or_default();
    let segment = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    first.starts_with(|c: char| c.is_ascii_lowercase()) && segment(first) && s.contains('.') && parts.all(segment)
}

/// The string literals of Rust source. Comments are skipped, and so are
/// character literals, where a `'"'` would otherwise open a string.
fn string_literals(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let ident = |i: usize| b[i].is_ascii_alphanumeric() || b[i] == b'_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = src[i..].find('\n').map_or(b.len(), |n| i + n);
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 0;
                while i < b.len() {
                    if b[i..].starts_with(b"/*") {
                        depth += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            // A raw string, r"…" or r#"…"#, also after b.
            b'r' if (i == 0 || !ident(i - 1) || (b[i - 1] == b'b' && (i == 1 || !ident(i - 2))))
                && matches!(b.get(i + 1), Some(b'"' | b'#')) =>
            {
                let hashes = b[i + 1..].iter().take_while(|&&c| c == b'#').count();
                let open = i + 1 + hashes;
                if b.get(open) != Some(&b'"') {
                    i += 1;
                    continue;
                }
                let close = format!("\"{}", "#".repeat(hashes));
                let end = src[open + 1..].find(&close).map_or(b.len(), |n| open + 1 + n);
                out.push(src[open + 1..end].to_string());
                i = end + close.len();
            }
            b'"' => {
                let start = i + 1;
                i = start;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                out.push(src[start..i.min(b.len())].to_string());
                i += 1;
            }
            // A character literal, or a lifetime, which has no closing quote.
            b'\'' => {
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                    i += 1;
                } else if let Some(c) = src[i + 1..].chars().next() {
                    let after = i + 1 + c.len_utf8();
                    i = if b.get(after) == Some(&b'\'') { after + 1 } else { i + 1 };
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

#[test]
fn literals_are_found_between_quotes_only() {
    let src = r##"
        // "in.comment"
        let q = '"'; let s = "a.b"; /* "in.block /* nested */ comment" */
        let r = r#"raw.key "quoted""#; fn f<'a>(x: &'a str) -> char { '\'' }
        let e = "esc\"aped"; let t = b"bytes";
    "##;
    assert_eq!(string_literals(src), ["a.b", "raw.key \"quoted\"", "esc\\\"aped", "bytes"]);
}
