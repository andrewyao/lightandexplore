//! Embeds every set piece in `content/pieces/`, in file-name order, so a new
//! piece needs only its file.

use std::path::Path;

fn main() {
    let dir = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("content/pieces");
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ron"))
        .collect();
    files.sort();
    let mut out = String::from("&[\n");
    for f in files {
        println!("cargo::rerun-if-changed={}", f.display());
        let name = f.file_stem().unwrap().to_str().unwrap();
        out += &format!("    ({name:?}, include_str!({:?})),\n", f.display().to_string());
    }
    out += "]\n";
    let to = Path::new(&std::env::var("OUT_DIR").unwrap()).join("pieces.rs");
    std::fs::write(to, out).unwrap();
}
