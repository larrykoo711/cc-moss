use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn emit_rerun_recursive(dir: &Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    children.sort();
    for path in children {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            emit_rerun_recursive(&path);
        } else if meta.file_type().is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let console_dist = manifest_dir
        .join("..")
        .join("..")
        .join("apps")
        .join("console")
        .join("dist");

    // Recursively watch every file and directory under `apps/console/dist` so rebuilding
    // any bundled console asset triggers re-embedding cleanly.
    emit_rerun_recursive(&console_dist);

    let embed_dir = if console_dist.join("index.html").is_file() {
        fs::canonicalize(&console_dist).unwrap_or(console_dist)
    } else {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        let empty_dir = out_dir.join("console-empty");
        fs::create_dir_all(&empty_dir).expect("create fallback empty console asset dir");
        empty_dir
    };

    println!(
        "cargo:rustc-env=CC_MOSS_CONSOLE_DIST={}",
        embed_dir.display()
    );
}
