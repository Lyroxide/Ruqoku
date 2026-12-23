use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const RESERVED: &[&str] = &["mark.standard"];

const FILE_EXTENSIONS: &[&str] = &["json", "png", "rs", "svg", "toml", "txt"];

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
    // A singular is named with its plural: `t_args` adds the `.one`.
    let named = |k: &str| used.contains(k) || k.strip_suffix(".one").is_some_and(|plural| used.contains(plural));
    let unused: Vec<&str> = catalogue().into_iter().filter(|k| !named(k) && !RESERVED.contains(k)).collect();
    assert!(unused.is_empty(), "catalogue keys no code names: {unused:?}");
    let stale: Vec<&&str> = RESERVED.iter().filter(|k| used.contains(**k) || !catalogue().contains(**k)).collect();
    assert!(stale.is_empty(), "reserved keys now used or gone; take them off RESERVED: {stale:?}");
}

#[test]
fn a_count_in_english_has_a_singular() {
    // These are only shown for several, or for the length of a bar.
    const SEVERAL: [&str; 6] = [
        "band.key_narration",
        "copy.selected",
        "head_notes.several",
        "merge.done",
        "thread.payoffs",
        "tree.icon_of_n",
    ];
    // A plural noun up to three words after the count, as in "2 more folders".
    let plural = |text: &str| {
        text.split("{n} ").skip(1).any(|rest| {
            let words = rest.split(' ').take(3).take_while(|w| w.starts_with(|c: char| c.is_ascii_lowercase()));
            words.map(|w| w.trim_end_matches([',', '.', ':'])).any(|w| w.ends_with('s'))
        })
    };
    let have = catalogue();
    let without: Vec<&str> = have
        .iter()
        .copied()
        .filter(|k| !k.ends_with(".one") && !have.contains(format!("{k}.one").as_str()))
        .filter(|k| plural(&ruqoku_core::i18n::Lang::En.t(k)))
        .collect();
    assert_eq!(without, SEVERAL, "\"1 folders\" needs a `.one`");
}

#[test]
fn the_scan_sees_keys_however_they_are_named() {
    let found = scan();
    assert!(found.len() > 200, "{} keys found", found.len());
    for k in ["save.failed", "theme.kon", "template.chapter1", "cmd.split_right"] {
        assert!(found.contains_key(k), "{k}");
    }
    for k in ["project.toml", "comments.toml", "workspace.json"] {
        assert!(!found.contains_key(k), "{k}");
    }
}

fn catalogue() -> BTreeSet<&'static str> {
    ruqoku_core::i18n::keys().map(String::as_str).collect()
}

fn scan() -> BTreeMap<String, BTreeSet<PathBuf>> {
    let namespaces: BTreeSet<&str> = catalogue().into_iter().filter_map(|k| k.split('.').next()).collect();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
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

fn is_key_shaped(s: &str) -> bool {
    let mut parts = s.split('.');
    let first = parts.next().unwrap_or_default();
    let segment = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    first.starts_with(|c: char| c.is_ascii_lowercase()) && segment(first) && s.contains('.') && parts.all(segment)
}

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
