use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let sample_dir = manifest_dir.join("../../assets/sample");
    let sample_dir = sample_dir.canonicalize().expect("assets/sample must exist");

    println!("cargo:rerun-if-changed={}", sample_dir.display());
    let mut files = Vec::new();
    collect(&sample_dir, &sample_dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("sample_project.rs");
    let mut f = fs::File::create(&out).unwrap();
    writeln!(f, "pub(super) const SAMPLE_FILES: &[(&str, &[u8])] = &[").unwrap();
    for (rel, abs) in &files {
        writeln!(f, "    ({rel:?}, include_bytes!({abs:?})),").unwrap();
    }
    writeln!(f, "];").unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap();
        if (rel.components().count() == 1 && name == ".gitignore")
            || (dir == root.join(".ruqoku") && name != "data")
            || rel == Path::new(".ruqoku/data/history")
        {
            continue;
        }
        if matches!(name.as_ref(), ".DS_Store" | "Thumbs.db") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        if path.is_dir() {
            collect(root, &path, out);
        } else {
            let rel_posix = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel_posix, path.to_string_lossy().into_owned()));
        }
    }
}
