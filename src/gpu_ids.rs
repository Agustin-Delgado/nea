//! Dead entries that slow the start on a computer with an AMD graphics card.
//!
//! The AMD driver writes one value for each GPU process of WebView2 in
//! `HKCU\Software\AMD\HKIDs` (`<process ID in hex>*msedgewebview2.exe`), and
//! it does not always take it out when the process ends. Each new GPU
//! process reads the whole list again and again before its first frame:
//! approximately 50 ms for each dead entry. With 49 of them, the first page
//! came 3.7 s after the start in place of 0.75 s (2026-12-31).
//!
//! Before Nea starts the engine, it deletes the values whose process is
//! gone. It does not touch the entry of a process that runs, nor one of a
//! different program. Without an AMD driver the key does not exist.

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, ERROR_SUCCESS, STILL_ACTIVE},
        System::{
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegEnumValueW,
                RegOpenKeyExW,
            },
            Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
    },
    core::{HSTRING, PWSTR},
};

const KEY: &str = r"Software\AMD\HKIDs";
const ENGINE_EXE: &str = "msedgewebview2.exe";
/// A list that is longer than this is cut here: the start must not wait.
const MOST: u32 = 2000;

/// The process of an entry of the engine. `None`: not one of the engine.
fn engine_pid(name: &str) -> Option<u32> {
    let (pid, exe) = name.split_once('*')?;
    exe.eq_ignore_ascii_case(ENGINE_EXE).then(|| u32::from_str_radix(pid, 16).ok()).flatten()
}

/// Whether process `pid` is not an engine process: it ended, or its ID now
/// belongs to a different program. One that cannot be read counts as alive.
fn gone(pid: u32) -> bool {
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(process) => process,
            // This is the answer for an ID that no process has.
            Err(error) => return error.code() == ERROR_INVALID_PARAMETER.to_hresult(),
        };
        // Windows keeps a process that ended while somebody has a handle to it.
        let mut code = 0u32;
        if GetExitCodeProcess(process, &mut code).is_ok() && code != STILL_ACTIVE.0 as u32 {
            let _ = CloseHandle(process);
            return true;
        }
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        read.is_ok()
            && !String::from_utf16_lossy(&buffer[..len as usize])
                .rsplit('\\')
                .next()
                .is_some_and(|exe| exe.eq_ignore_ascii_case(ENGINE_EXE))
    }
}

/// Deletes the dead entries. Returns how many.
pub fn clean() -> usize {
    clean_key(KEY, gone)
}

fn clean_key(path: &str, gone: impl Fn(u32) -> bool) -> usize {
    unsafe {
        let mut key = HKEY::default();
        let access = KEY_QUERY_VALUE | KEY_SET_VALUE;
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, access, &mut key) != ERROR_SUCCESS {
            return 0;
        }
        // All the names first: a delete moves the index of the others.
        let mut dead = Vec::new();
        for index in 0..MOST {
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            let status = RegEnumValueW(key, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None);
            if status != ERROR_SUCCESS {
                break;
            }
            let name = String::from_utf16_lossy(&name[..len as usize]);
            if engine_pid(&name).is_some_and(&gone) {
                dead.push(name);
            }
        }
        let deleted =
            dead.iter().filter(|name| RegDeleteValueW(key, &HSTRING::from(name.as_str())) == ERROR_SUCCESS).count();
        let _ = RegCloseKey(key);
        deleted
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/gpu_ids.rs"]
#[rustfmt::skip]
mod tests;
