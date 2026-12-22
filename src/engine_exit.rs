//! The end of an engine. Its browser process waits for each process that it
//! started to be gone, and Windows takes the last thread of a process that
//! ends down to priority 4. With every core busy that thread gets no turn:
//! the browser process waited for it, idle, until its own limit of 10 s, and
//! the next start of the profile waited behind it with an empty page
//! (traced: a network process had its exit code after 3 s, and one thread,
//! ready to run and not running, for 20 s more).
//!
//! So a thread of a process that has ended already gets a priority that is
//! served, and an engine that is known to close gets a higher class, so that
//! what it still writes is written soon. Nothing is ended here: a process
//! that may still write has no exit code yet, and is only waited for.

use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        Threading::{
            GetCurrentThread, GetExitCodeProcess, HIGH_PRIORITY_CLASS, OpenProcess, OpenThread,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SYNCHRONIZE, SetPriorityClass,
            SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL, THREAD_SET_INFORMATION,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    },
};

/// Between two looks at the processes that end.
const STEP: Duration = Duration::from_millis(20);
/// How long a Nea with no window stays for its engine. Past this the next
/// start looks after the rest.
const CLOSE_LIMIT: Duration = Duration::from_secs(8);
/// How long a start looks after the engine before it.
const START_LIMIT: Duration = Duration::from_secs(30);

/// Where a process is on its way out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    /// It runs its own code, and may write.
    Runs,
    /// It has its exit code: only Windows still works on it.
    Ending,
    Gone,
}

/// `signalled`: Windows is done with the process.
fn life(signalled: bool, code: u32) -> Life {
    match (signalled, code == STILL_ACTIVE.0 as u32) {
        (true, _) => Life::Gone,
        (false, true) => Life::Runs,
        (false, false) => Life::Ending,
    }
}

struct Process {
    pid: u32,
    handle: HANDLE,
}

impl Process {
    fn open(pid: u32) -> Option<Self> {
        let handle =
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        Some(Self { pid, handle })
    }

    fn life(&self) -> Life {
        let mut code = STILL_ACTIVE.0 as u32;
        unsafe {
            let signalled = WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0;
            let _ = GetExitCodeProcess(self.handle, &mut code);
            life(signalled, code)
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// The processes of one engine: the browser process and those it started.
pub struct Engine {
    browser: u32,
    processes: Vec<Process>,
    /// Threads that have their new priority: of a process that ended, or not.
    raised: HashSet<(u32, bool)>,
    closing: bool,
}

impl Engine {
    pub fn of(browser: u32) -> Self {
        let processes = family(&crate::bench::memory::snapshot(), browser);
        let processes = processes.into_iter().filter_map(Process::open).collect();
        Self { browser, processes, raised: HashSet::new(), closing: false }
    }

    /// For an engine that closes, and never for one that a window uses.
    fn hurry(&mut self) {
        self.closing = true;
        for process in &self.processes {
            unsafe {
                if let Ok(handle) = OpenProcess(PROCESS_SET_INFORMATION, false, process.pid) {
                    let _ = SetPriorityClass(handle, HIGH_PRIORITY_CLASS);
                    let _ = CloseHandle(handle);
                }
            }
        }
    }

    /// One look: what has ended gets its turn. Returns whether the browser
    /// process is still there. The others hold nothing that a start needs
    /// (the graphics driver can keep one for seconds, and the crash handler
    /// stays for the last of them).
    pub fn step(&mut self) -> bool {
        self.processes.retain(|p| p.life() != Life::Gone);
        let lives: Vec<(u32, bool)> = self.processes.iter().map(|p| (p.pid, p.life() != Life::Runs)).collect();
        if self.closing || lives.iter().any(|(_, ended)| *ended) {
            self.raise(&lives);
        }
        self.processes.iter().any(|p| p.pid == self.browser)
    }

    /// Gives threads a priority that is served, each one once. One of a
    /// process that ended has some milliseconds of work left: the highest,
    /// which does not depend on the class of the process (a hidden page has
    /// the lowest). An engine that closes also waits for threads that write
    /// in the background, at priority 4 too.
    fn raise(&mut self, lives: &[(u32, bool)]) {
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return };
            let mut entry = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
            let mut more = Thread32First(snap, &mut entry).is_ok();
            while more {
                if let Some(&(_, ended)) = lives.iter().find(|(pid, _)| *pid == entry.th32OwnerProcessID)
                    && (ended || self.closing)
                    && self.raised.insert((entry.th32ThreadID, ended))
                    && let Ok(thread) = OpenThread(THREAD_SET_INFORMATION, false, entry.th32ThreadID)
                {
                    let to = if ended { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_HIGHEST };
                    let _ = SetThreadPriority(thread, to);
                    let _ = CloseHandle(thread);
                }
                more = Thread32Next(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }

    /// Whether a process of it is on its way out.
    pub fn ending(&self) -> bool {
        self.processes.iter().any(|p| p.life() == Life::Ending)
    }
}

/// The browser process and the engine's processes that it started. Not a
/// program that an extension started: that one may run on.
fn family(entries: &[crate::bench::memory::ProcessEntry], browser: u32) -> Vec<u32> {
    let Some(exe) = entries.iter().find(|e| e.pid == browser).map(|e| &e.exe) else { return Vec::new() };
    entries.iter().filter(|e| e.pid == browser || (e.parent == browser && &e.exe == exe)).map(|e| e.pid).collect()
}

fn look_often() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
}

/// The window is gone, everything is saved and the views are closed: stays
/// until the browser process is gone too, `CLOSE_LIMIT` at most. The
/// messages go on: the engine's library still gets its last ones. Returns
/// whether it is gone.
pub fn finish(browser: u32) -> bool {
    look_often();
    let start = Instant::now();
    let end = start + CLOSE_LIMIT;
    let mut engine = Engine::of(browser);
    engine.hurry();
    let mut msg = MSG::default();
    while engine.step() {
        if Instant::now() >= end {
            crate::diag::trace(|| "engine: still closing, left to itself".to_string());
            crate::diag::flush_now();
            return false;
        }
        unsafe {
            MsgWaitForMultipleObjectsEx(None, STEP.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }
    crate::diag::trace(|| format!("engine: gone after {} ms", start.elapsed().as_millis()));
    crate::diag::flush_now();
    true
}

/// Set when the engine of this process gave its first view.
static STARTED: AtomicBool = AtomicBool::new(false);

/// The engine of this process works: nothing is in its way any more.
pub fn started() {
    STARTED.store(true, Ordering::Relaxed);
}

/// Before the engine is asked for: one that closed a moment ago, or that a
/// crash left, may still hold the profile. It gets its turn, and the new one,
/// which waits for the lock by itself, comes as soon as the lock is free. An
/// engine that is gone took its lock file with it, so a usual start costs one
/// look at a file name.
pub fn clear_way(engine_dir: &Path) {
    let lock = engine_dir.join("EBWebView").join("lockfile");
    if !lock.exists() {
        return;
    }
    STARTED.store(false, Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("engine-exit".into()).spawn(move || {
        look_often();
        let end = Instant::now() + START_LIMIT;
        let mut before: Vec<Engine> = crate::stray_engine::holders(&lock).into_iter().map(Engine::of).collect();
        for engine in &mut before {
            if crate::stray_engine::left_behind(engine.browser) {
                engine.hurry();
            }
        }
        crate::diag::trace(|| format!("engine before: {} hold(s) the profile", before.len()));
        while !STARTED.load(Ordering::Relaxed) && Instant::now() < end {
            before.retain_mut(Engine::step);
            if before.is_empty() {
                break;
            }
            std::thread::sleep(STEP);
        }
        crate::diag::trace(|| format!("engine before: {} left", before.len()));
    });
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/engine_exit.rs"]
#[rustfmt::skip]
mod tests;
