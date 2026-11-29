//! Secondary windows and tab transfer: detaching a tab into a clean window of
//! the same profile (`--new-window`), launching a second window without
//! duplicating `session.json`, and dropping a tab onto another open Nea window
//! of the same profile (`WM_COPYDATA`).

use std::{ffi::OsString, sync::Mutex};

use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::DataExchange::COPYDATASTRUCT,
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA,
    },
};

pub const ARG_NEW_WINDOW: &str = "--new-window";
pub const ARG_AT: &str = "--at";
pub const ARG_PRIVATE: &str = "--private";
pub const ARG_PINNED: &str = "--pinned";
/// A secondary window that comes back with the tabs it saved (`slot_path`).
pub const ARG_RESTORE: &str = "--restore-window";

/// Tags the `WM_COPYDATA` of a transferred tab ("NEAT").
const COPYDATA_TAB: usize = 0x4E45_4154;
/// Upper bound on a `WM_COPYDATA` payload from another process.
const MAX_TRANSFER_BYTES: usize = 64 * 1024;
const MAX_TITLE_CHARS: usize = 512;

/// What the command line asked for when starting a secondary window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub new_window: bool,
    pub at: Option<(i32, i32)>,
    pub private: bool,
    pub pinned: bool,
    pub url: Option<String>,
    /// The saved window to bring back (`ARG_RESTORE`).
    pub restore: Option<u64>,
}

/// A new secondary window's slot: the name of the file of its tabs.
pub fn new_slot() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis() as u64).max(1)
}

/// Where a secondary window keeps its tabs while it is open, and after it
/// closed as the last window of its profile.
pub fn slot_path(slot: u64) -> std::path::PathBuf {
    crate::storage::data_dir().join("windows").join(format!("{slot}.json"))
}

/// The saved secondary windows (`slot_path`) that no open window holds.
pub fn leftover_slots(open: &[u64]) -> Vec<u64> {
    let Ok(dir) = std::fs::read_dir(crate::storage::data_dir().join("windows")) else { return Vec::new() };
    let mut slots: Vec<u64> = dir
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json")?.parse().ok())
        .filter(|slot| !open.contains(slot))
        .collect();
    slots.sort_unstable();
    slots
}

/// A tab moved between two windows of the same profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabTransfer {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub pinned: bool,
}

static STARTUP: Mutex<Option<Launch>> = Mutex::new(None);

pub fn set_startup(launch: Launch) {
    if let Ok(mut slot) = STARTUP.lock() {
        *slot = Some(launch);
    }
}

pub fn take_startup() -> Launch {
    STARTUP.lock().ok().and_then(|mut slot| slot.take()).unwrap_or_default()
}

/// Parses `"x,y"` into screen coordinates within a sane range.
pub fn parse_point(text: &str) -> Option<(i32, i32)> {
    let (x, y) = text.split_once(',')?;
    let x: i32 = x.trim().parse().ok()?;
    let y: i32 = y.trim().parse().ok()?;
    const LIMIT: i32 = 64_000;
    ((-LIMIT..=LIMIT).contains(&x) && (-LIMIT..=LIMIT).contains(&y)).then_some((x, y))
}

/// Parses secondary-window flags and the optional initial URL from CLI args.
pub fn from_args<I: IntoIterator<Item = OsString>>(args: I) -> Launch {
    let args: Vec<String> = args.into_iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let mut launch = Launch::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == crate::profiles::ARG {
            i += 2;
            continue;
        }
        if arg == ARG_NEW_WINDOW {
            launch.new_window = true;
            i += 1;
            continue;
        }
        if arg == ARG_PRIVATE {
            launch.private = true;
            i += 1;
            continue;
        }
        if arg == ARG_PINNED {
            launch.pinned = true;
            i += 1;
            continue;
        }
        if arg == ARG_RESTORE {
            launch.restore = args.get(i + 1).and_then(|v| v.parse().ok()).filter(|&slot| slot != 0);
            i += 2;
            continue;
        }
        if arg == ARG_AT {
            if let Some(val) = args.get(i + 1) {
                launch.at = parse_point(val);
            }
            i += 2;
            continue;
        }
        if let Some(rest) = arg.strip_prefix(ARG_AT).and_then(|r| r.strip_prefix('=')) {
            launch.at = parse_point(rest);
            i += 1;
            continue;
        }
        if arg.starts_with("--") {
            i += 1;
            continue;
        }
        if launch.url.is_none() {
            launch.url = crate::default_browser::link(arg);
        }
        i += 1;
    }
    if launch.private {
        launch.pinned = false;
    }
    launch
}

/// Arguments to pass when spawning a clean secondary window of `profile`.
pub fn spawn_args(profile: u32, at: Option<(i32, i32)>, tab: Option<&TabTransfer>) -> Vec<String> {
    let mut args = Vec::new();
    if profile != crate::profiles::DEFAULT_ID {
        args.push(crate::profiles::ARG.to_string());
        args.push(profile.to_string());
    }
    args.push(ARG_NEW_WINDOW.to_string());
    if let Some((x, y)) = at {
        args.push(format!("{ARG_AT}={x},{y}"));
    }
    if let Some(tab) = tab {
        if tab.private {
            args.push(ARG_PRIVATE.to_string());
        } else if tab.pinned {
            args.push(ARG_PINNED.to_string());
        }
        if !tab.url.is_empty() {
            args.push(tab.url.clone());
        }
    }
    args
}

/// Serializes a tab transfer for `WM_COPYDATA`.
pub fn encode_transfer(tab: &TabTransfer) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(tab).ok()?;
    (bytes.len() <= MAX_TRANSFER_BYTES).then_some(bytes)
}

/// Validates and decodes a tab transfer received from another process.
pub fn decode_transfer(bytes: &[u8]) -> Option<TabTransfer> {
    if bytes.is_empty() || bytes.len() > MAX_TRANSFER_BYTES {
        return None;
    }
    let mut tab: TabTransfer = serde_json::from_slice(bytes).ok()?;
    if !tab.url.is_empty() {
        tab.url = crate::default_browser::link(&tab.url)?;
    }
    if tab.title.chars().count() > MAX_TITLE_CHARS {
        tab.title = tab.title.chars().take(MAX_TITLE_CHARS).collect();
    }
    if tab.private {
        tab.pinned = false;
    }
    Some(tab)
}

/// The arguments that bring back the saved secondary window `slot`.
pub fn restore_args(profile: u32, slot: u64) -> Vec<String> {
    let mut args = spawn_args(profile, None, None);
    args.push(ARG_RESTORE.to_string());
    args.push(slot.to_string());
    args
}

/// Starts the saved secondary window `slot` again.
pub fn restore_window(profile: u32, slot: u64) -> Result<(), String> {
    spawn_with(restore_args(profile, slot))
}

/// Starts a new clean window of `profile`, optionally placed near `at` and
/// opening a detached `tab`.
pub fn spawn_window(profile: u32, at: Option<(i32, i32)>, tab: Option<&TabTransfer>) -> Result<(), String> {
    spawn_with(spawn_args(profile, at, tab))
}

fn spawn_with(args: Vec<String>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot find the program: {e}"))?;
    let mut command = std::process::Command::new(exe);
    command.args(args);
    command.env_remove(crate::updater::WAIT_VAR);
    command.env_remove("NEA_BENCH_PIPE");
    command.spawn().map(|_| ()).map_err(|e| format!("Cannot start a new window: {e}"))
}

/// Sends `tab` to another open Nea window via `WM_COPYDATA`. Returns true when
/// the target window accepted it.
pub fn send_tab(hwnd: HWND, tab: &TabTransfer) -> bool {
    let Some(bytes) = encode_transfer(tab) else { return false };
    let data = COPYDATASTRUCT { dwData: COPYDATA_TAB, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut result = 0usize;
        let sent = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut result),
        );
        sent.0 != 0 && result == 1
    }
}

/// Decodes a tab transfer from a `WM_COPYDATA` message if its tag matches.
pub fn received_tab(lparam: LPARAM) -> Option<TabTransfer> {
    if lparam.0 == 0 {
        return None;
    }
    let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
    if data.dwData != COPYDATA_TAB || data.lpData.is_null() || data.cbData as usize > MAX_TRANSFER_BYTES {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
    decode_transfer(bytes)
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/window_launch.rs"]
#[rustfmt::skip]
mod tests;
