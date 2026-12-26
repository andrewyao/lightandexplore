//! Picks the figures asset: the elves baked locally into `assets/elves.bin`,
//! which their licence keeps out of the repository, or else the committed
//! public-domain `assets/figures.bin`. Native builds embed the assets; the
//! web client fetches them from `LIGHTSEEK_URL_*`, each tagged with a hash of
//! its bytes so a browser never pairs a new wasm with a stale cached file, and
//! knows from `LIGHTSEEK_BYTES` how much there is to come.

use std::path::Path;

fn main() {
    let dir = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    // The directory changes when `elves.bin` appears or goes.
    println!("cargo::rerun-if-changed=assets");
    let elves = dir.join("elves.bin");
    let figures = if elves.is_file() {
        "elves.bin"
    } else {
        "figures.bin"
    };
    println!(
        "cargo::rustc-env=LIGHTSEEK_FIGURES={}",
        dir.join(figures).display()
    );
    let mut total = 0;
    for (key, file) in [
        ("FIGURES", figures),
        ("BEASTS", "beasts.bin"),
        ("PROPS", "props.bin"),
        ("WEAPONS", "weapons.bin"),
    ] {
        let path = dir.join(file);
        println!("cargo::rerun-if-changed={}", path.display());
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        println!(
            "cargo::rustc-env=LIGHTSEEK_URL_{key}=assets/{file}?v={:016x}",
            fnv1a(&bytes)
        );
        total += bytes.len();
    }
    println!("cargo::rustc-env=LIGHTSEEK_BYTES={total}");
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
