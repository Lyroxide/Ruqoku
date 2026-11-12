//! IN-1: every key the code asks the catalogue for exists in it.

use std::fs;
use std::path::Path;

fn scan(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            scan(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let s = fs::read_to_string(&p).unwrap();
            for pat in ["i18n::t(\"", "i18n::t_args(\""] {
                let mut rest = s.as_str();
                while let Some(i) = rest.find(pat) {
                    rest = &rest[i + pat.len()..];
                    if let Some(j) = rest.find('"') {
                        out.push((rest[..j].to_string(), p.display().to_string()));
                    }
                }
            }
        }
    }
}

#[test]
fn every_used_key_exists() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut used = Vec::new();
    for c in ["ruqoku-core", "ruqoku-editor", "ruqoku-ui"] {
        scan(&crates.join(c).join("src"), &mut used);
    }
    assert!(!used.is_empty());
    let have: Vec<String> = ruqoku_core::i18n::keys().cloned().collect();
    let missing: Vec<_> = used.iter().filter(|(k, _)| !have.contains(k)).collect();
    assert!(missing.is_empty(), "keys missing from the catalogue: {missing:?}");
}
