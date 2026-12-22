//! Deleting a profile: its folders, its passwords and its desktop shortcut.
//! This destroys a person's data, so nothing is removed before every check
//! passed, and the steps go in an order that can be taken back until the
//! list of profiles has let the profile go:
//!
//! 1. The profile is in the list, is not the first one and has no window.
//! 2. Each folder is `Profiles\<number>` inside Nea's own folder, for real:
//!    not a link, and not reached through one (`checked_dir`).
//! 3. The folders are renamed, not removed. Windows refuses to rename a
//!    folder with an open file in it, so a profile that still runs with no
//!    window (it is closing, its engine is) stops the deletion here, and the
//!    folders that were renamed get their names back.
//! 4. The list of profiles lets it go. From here it is deleted.
//! 5. Its passwords, its shortcut and the renamed folders are removed, the
//!    folders on a thread: an engine folder can hold gigabytes.
//!
//! A folder that a crash left between 4 and 5 keeps its `.deleted-` name,
//! and the next picker removes it (`sweep`).

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    thread::JoinHandle,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    installer, profile_launch,
    profiles::{self, PROFILES_DIR},
    storage, vault,
};

/// Between the number of the profile and the time, in the name of a folder
/// that is on its way out.
const MARK: &str = ".deleted-";

/// The threads that remove folders; `wait` joins them.
static REMOVING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// The folder of profile `id` under `root`, or None when it has none there
/// (a profile that never opened). An error when what is there is not
/// certainly the profile's own folder.
pub fn checked_dir(root: &Path, id: u32) -> Result<Option<PathBuf>, String> {
    let dir = profiles::profile_dir(root, id).ok_or("The first profile cannot be deleted.")?;
    let kind = match fs::symlink_metadata(&dir) {
        Ok(meta) => meta.file_type(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Cannot read {}: {error}", dir.display())),
    };
    let strange = || format!("{} is not a folder that Nea made. Nothing was deleted.", dir.display());
    // A link (a junction too) would take the deletion somewhere else.
    if !kind.is_dir() || kind.is_symlink() {
        return Err(strange());
    }
    let real = |path: &Path| fs::canonicalize(path).map_err(|e| format!("Cannot read {}: {e}", path.display()));
    let expected = real(root)?.join(PROFILES_DIR).join(id.to_string());
    let found = real(&dir)?;
    if !found.as_os_str().eq_ignore_ascii_case(expected.as_os_str()) {
        return Err(strange());
    }
    Ok(Some(dir))
}

/// Whether `name` is a folder that `move_aside` renamed: `<number>`, the
/// mark and digits.
fn is_aside_name(name: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    name.split_once(MARK).is_some_and(|(id, time)| digits(id) && digits(time))
}

/// Renames the folders of `id` under each root, all or none. Returns their
/// new and old names.
fn move_aside(roots: &[PathBuf], id: u32) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut dirs = Vec::new();
    for root in roots {
        dirs.extend(checked_dir(root, id)?);
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for dir in dirs {
        let aside = dir.with_file_name(format!("{id}{MARK}{stamp}"));
        if let Err(error) = fs::rename(&dir, &aside) {
            crate::diag::trace(|| format!("delete profile {id}: {} stays: {error}", dir.display()));
            put_back(&moved);
            return Err("Its files are still in use. Close its windows, wait a moment and try again.".to_owned());
        }
        moved.push((aside, dir));
    }
    Ok(moved)
}

fn put_back(moved: &[(PathBuf, PathBuf)]) {
    for (aside, dir) in moved {
        let _ = fs::rename(aside, dir);
    }
}

/// The folders that hold profiles, the engine's first: it is the one that
/// a profile on its way out keeps open the longest.
fn roots() -> Vec<PathBuf> {
    let mut roots = vec![storage::default_local_root(), storage::default_roaming_root()];
    roots.dedup();
    roots
}

/// Deletes profile `id` and everything it kept. Refer to the module.
pub fn delete(id: u32) -> Result<(), String> {
    let registry = profile_launch::load();
    if !registry.deletable(id) {
        return Err("This profile cannot be deleted.".to_owned());
    }
    if profile_launch::find_window(id).is_some() {
        return Err(open_note(&registry.get(id).name));
    }
    let moved = move_aside(&roots(), id)?;
    if let Err(why) = profile_launch::forget(id) {
        put_back(&moved);
        return Err(why);
    }
    let passwords = vault::Store::with_prefix(&profiles::credential_prefix(&vault::base_prefix(), id));
    for account in passwords.accounts(None) {
        passwords.delete(&account);
    }
    installer::remove_desktop_shortcuts(&format!("{} {id}", profiles::ARG));
    remove_later(moved.into_iter().map(|(aside, _)| aside).collect());
    Ok(())
}

/// Why a profile with a window is not deleted.
pub fn open_note(name: &str) -> String {
    format!("“{name}” is open. Close its windows first.")
}

fn remove_later(dirs: Vec<PathBuf>) {
    if dirs.is_empty() {
        return;
    }
    let remove = move || {
        for dir in dirs {
            // Does not follow links inside: it removes the link.
            let _ = fs::remove_dir_all(dir);
        }
    };
    if let Ok(thread) = std::thread::Builder::new().name("profile delete".into()).spawn(remove) {
        REMOVING.lock().unwrap_or_else(|e| e.into_inner()).push(thread);
    }
}

/// Waits until the folders are gone: before a process that has nothing else
/// to do ends.
pub fn wait() {
    let threads = std::mem::take(&mut *REMOVING.lock().unwrap_or_else(|e| e.into_inner()));
    for thread in threads {
        let _ = thread.join();
    }
}

/// The folders under `root` that a deletion renamed and did not remove.
fn leftovers(root: &Path) -> Vec<PathBuf> {
    let holder = root.join(PROFILES_DIR);
    if !fs::symlink_metadata(&holder).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(holder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| is_aside_name(&e.file_name().to_string_lossy()))
        .filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir() && !kind.is_symlink()))
        .map(|e| e.path())
        .collect()
}

/// Removes what an interrupted deletion left.
pub fn sweep() {
    remove_later(roots().iter().flat_map(|root| leftovers(root)).collect());
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/profile_delete.rs"]
#[rustfmt::skip]
mod tests;
