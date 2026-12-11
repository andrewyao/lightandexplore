//! Reads the world's content from a directory laid out like
//! `crates/game/content`, and reads it again whenever a file there changes.
//! Chunks built after a change generate from the new content.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use game::content::{self, Content, Files};

const POLL: Duration = Duration::from_secs(1);

fn ron_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<_>>()?;
    files.retain(|p| p.extension().is_some_and(|e| e == "ron"));
    files.sort();
    Ok(files)
}

/// Every content file in `dir`.
pub fn read(dir: &Path) -> io::Result<Files> {
    let text = |name: &str| std::fs::read_to_string(dir.join(name));
    let mut pieces = Vec::new();
    for path in ron_files(&dir.join("pieces"))? {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        pieces.push((stem, std::fs::read_to_string(&path)?));
    }
    Ok(Files {
        scenery: text("scenery.ron")?,
        packs: text("packs.ron")?,
        sites: text("sites.ron")?,
        pieces,
    })
}

/// The newest change to any content file in `dir`.
fn stamp(dir: &Path) -> io::Result<SystemTime> {
    let mut files = ron_files(dir)?;
    files.extend(ron_files(&dir.join("pieces"))?);
    files.push(dir.join("pieces"));
    let mut newest = SystemTime::UNIX_EPOCH;
    for f in files {
        newest = newest.max(std::fs::metadata(f)?.modified()?);
    }
    Ok(newest)
}

/// Loads `dir` now, or says why not; then a task loads it again after each
/// change. A change that fails to parse is logged and the last good content
/// stays.
pub fn watch(dir: PathBuf) -> Result<(), String> {
    load(&dir)?;
    tokio::spawn(async move {
        let mut seen = stamp(&dir).ok();
        loop {
            tokio::time::sleep(POLL).await;
            let now = stamp(&dir).ok();
            if now == seen {
                continue;
            }
            seen = now;
            match load(&dir) {
                Ok(()) => tracing::info!("content reloaded from {}", dir.display()),
                Err(e) => tracing::warn!("content not reloaded: {e}"),
            }
        }
    });
    Ok(())
}

fn load(dir: &Path) -> Result<(), String> {
    let files = read(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    content::set(Content::parse(&files)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_directory_reads_as_the_embedded_content() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../game/content");
        let files = read(&dir).expect("readable");
        let embedded = content::embedded();
        assert_eq!(files.scenery, embedded.scenery);
        assert_eq!(files.pieces, embedded.pieces);
        Content::parse(&files).expect("parses");
    }
}
