//! The last look of a page, kept on disk. When a tab is left, the picture
//! of its page goes to a file; when the tab comes back and its view has
//! nothing to draw yet (a page loaded out of sight, or one whose surfaces
//! the engine let go), the picture fills the place at once, and the page
//! draws over it when it is ready. The files are not in memory: a tab
//! costs no RAM for its picture.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The folder of the pictures, in the data folder.
pub const DIR: &str = "looks";
/// How many pictures stay on disk: the newest ones.
pub const KEEP: usize = 200;
/// A smaller picture is an empty one and is not kept.
pub const MIN_BYTES: usize = 4096;
/// How long the picture stays under the page that wakes. The page draws
/// over it in 50-400 ms (measured); after this it is only memory.
pub const HOLD: Duration = Duration::from_millis(2500);

/// The file name of a page's picture: FNV-1a of the address, stable from
/// one build to the next (the hasher of the standard library is not).
pub fn key(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}.jpg")
}

/// Pages that get a picture: web pages, not the browser's own or empty ones.
pub fn wanted(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Where the picture of `url` is, in `dir`.
pub fn path(dir: &Path, url: &str) -> PathBuf {
    dir.join(key(url))
}

/// Writes a picture (from a worker thread). The first one of a run also
/// removes the oldest pictures past `KEEP`.
pub fn save(file: &Path, jpeg: &[u8]) {
    static PRUNED: std::sync::Once = std::sync::Once::new();
    // An empty picture (a view hidden or parked before the engine finished
    // it) is about 1 KB; the plainest page measured was 13 KB.
    if jpeg.len() < MIN_BYTES {
        return;
    }
    let Some(dir) = file.parent() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    // Through a second file: a picture read while it is being written
    // would be cut.
    let part = file.with_extension("part");
    if fs::write(&part, jpeg).is_ok() && fs::rename(&part, file).is_err() {
        let _ = fs::remove_file(&part);
    }
    PRUNED.call_once(|| {
        prune(dir, KEEP);
    });
}

/// Removes the oldest pictures past `keep`. Returns how many it removed.
pub fn prune(dir: &Path, keep: usize) -> usize {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "jpg"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() <= keep {
        return 0;
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.drain(keep..).filter(|(_, p)| fs::remove_file(p).is_ok()).count()
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/look.rs"]
#[rustfmt::skip]
mod tests;
