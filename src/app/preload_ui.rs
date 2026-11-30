//! After start, the tabs that would be awake anyway load in the background,
//! one at a time: the sites that may notify (they never sleep, and a page
//! that is not loaded sends nothing) and the tabs used last before the
//! active one. So a restart (an update) does not leave every tab to load
//! from the start when it is opened. This costs no more memory than before
//! the restart: the memory policy keeps the same tabs awake.

use std::time::Duration;

use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{KillTimer, SetTimer},
};

use super::{App, with_app};
use crate::tabs::Live;

/// How many tabs used last load besides the active one (with it, the
/// tabs the memory policy keeps awake, `memory::AWAKE_TABS`).
pub(super) const RECENT: usize = crate::memory::AWAKE_TABS - 1;
const TIMER_PRELOAD: usize = 0x54;
/// The first one waits for the active page to load; then one at a time.
const FIRST_AFTER: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct Preload {
    /// The tabs used last, from the session.
    recent: Vec<u64>,
    /// What is left to load, in order.
    queue: Vec<u64>,
}

impl Preload {
    pub(super) fn new(recent: Vec<u64>) -> Self {
        Self { recent, queue: Vec::new() }
    }
}

/// What loads, in order: the sites that may notify (or are kept awake),
/// then the tabs used last, then `rest` (every other tab, when the person
/// asked for all of them); each once, never the tab on screen.
pub(super) fn order(notifying: &[u64], recent: &[u64], rest: &[u64], shown: &[u64]) -> Vec<u64> {
    let mut queue: Vec<u64> = Vec::new();
    for id in notifying.iter().chain(recent).chain(rest) {
        if !queue.contains(id) && !shown.contains(id) {
            queue.push(*id);
        }
    }
    queue
}

unsafe extern "system" fn on_tick(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    with_app(|app| app.preload_next());
}

impl App {
    pub(super) fn start_preload(&mut self) {
        if self.locked() {
            return;
        }
        let notifying: Vec<u64> = self
            .tabs
            .all()
            .filter(|t| !t.private && (self.notifies(&t.url, false) || self.keeps_awake(&t.url)))
            .map(|t| t.id)
            .collect();
        let mut shown = self.visible_tabs();
        shown.extend(self.tabs.active);
        // Every tab, when asked for: each sleeps once loaded (the memory
        // policy keeps `AWAKE_TABS` awake), so it costs commit, not RAM.
        let rest: Vec<u64> = if self.settings.load_all_at_start {
            self.tabs.all().filter(|t| !t.private).map(|t| t.id).collect()
        } else {
            Vec::new()
        };
        self.preload.queue = order(&notifying, &self.preload.recent, &rest, &shown);
        self.preload.recent.clear();
        if !self.preload.queue.is_empty() {
            self.preload_after(FIRST_AFTER);
        }
    }

    fn preload_after(&self, wait: Duration) {
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_PRELOAD, wait.as_millis() as u32, Some(on_tick));
        }
    }

    fn preload_next(&mut self) {
        // Memory is short: nothing more loads that is not asked for.
        if super::system_pressure(self.settings.memory_pressure_percent) != crate::memory::Pressure::None
            || self.locked()
        {
            self.preload.queue.clear();
            return;
        }
        while !self.preload.queue.is_empty() {
            let id = self.preload.queue.remove(0);
            if self.tabs.get(id).is_some_and(|t| matches!(t.live, Live::Asleep)) {
                self.wake(id);
                break;
            }
        }
        if !self.preload.queue.is_empty() {
            self.preload_after(EVERY);
        }
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/unit/app/preload_ui.rs"]
#[rustfmt::skip]
mod tests;
