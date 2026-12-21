//! The app's part of `capture`: the word of the shim, the questions to the
//! hidden views, and the recorded tab kept visible out of the window.

use std::time::Instant;

use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, with_app};
use crate::{
    capture::{Captures, Change, Told},
    tabs::Live,
};

const TIMER_CAPTURE: usize = 0x60;

#[derive(Default)]
pub(super) struct CaptureUi {
    captures: Captures,
}

unsafe extern "system" fn on_capture_timer(_: windows::Win32::Foundation::HWND, _: u32, _: usize, _: u32) {
    let _doing = crate::diag::doing(&"timer:capture", 0);
    with_app(|app| app.capture_tick());
}

impl App {
    /// The shim of the page `page` said `told` through the tab `tab`.
    /// `own`: the page that records sent it itself, so `tab` is its tab.
    pub(super) fn capture_told(&mut self, tab: u64, own: bool, page: &str, told: Told) {
        let change = self.capture.captures.told(page, own.then_some(tab), told, Instant::now());
        if told != Told::Live || change != Change::Nothing {
            crate::diag::trace(|| format!("recording {told:?} from tab={tab} own={own}: {change:?}"));
        }
        self.capture_changed(change);
    }

    /// Whether a page records now.
    pub(super) fn capture_live(&self) -> bool {
        self.capture.captures.live()
    }

    /// Whether the tab stays awake for a recording: its page records, or it
    /// is recorded.
    pub(super) fn capture_keeps(&self, tab: u64) -> bool {
        self.capture.captures.keeps(tab)
    }

    /// The tab closes or loses its view.
    pub(super) fn capture_tab_gone(&mut self, tab: u64) {
        if !self.capture_live() {
            return;
        }
        let change = self.capture.captures.tab_gone(tab, Instant::now());
        if change != Change::Nothing {
            crate::diag::trace(|| format!("recording of tab={tab} gone: {change:?}"));
        }
        self.capture_changed(change);
    }

    /// A view was hidden: when a recording is live, it can be the recorded
    /// tab, picked while it was on screen. It is asked soon.
    pub(super) fn capture_view_hidden(&mut self) {
        if !self.capture_live() {
            return;
        }
        self.capture.captures.view_hidden(Instant::now());
        self.capture_timer();
    }

    fn capture_changed(&mut self, change: Change) {
        match change {
            Change::Nothing => {}
            Change::Started => self.capture_timer(),
            Change::FewerSources => {
                // Which tab the ended recording had is not known: all are found again.
                self.capture_release();
                self.capture_timer();
            }
            Change::Ended => {
                self.capture_release();
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_CAPTURE);
                }
                // The tabs that were kept awake sleep now.
                self.sleep_soon();
            }
        }
    }

    /// The recorded tabs are hidden again, and sleep as any other tab.
    fn capture_release(&mut self) {
        for id in self.capture.captures.take_targets() {
            if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) {
                crate::diag::trace(|| format!("recorded tab={id} let go"));
                web.unrecord();
            }
        }
    }

    fn capture_timer(&self) {
        if let Some(wait) = self.capture.captures.tick_in(Instant::now()) {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_CAPTURE, wait.as_millis() as u32, Some(on_capture_timer));
            }
        }
    }

    /// While a recording is live: the recordings that went away with no
    /// word end, the recorded views out of sight follow the size of the
    /// window, and at the times of `capture::ASK_AT` each hidden view is
    /// asked whether it is recorded.
    fn capture_tick(&mut self) {
        let now = Instant::now();
        let change = self.capture.captures.expire(now);
        if change != Change::Nothing {
            crate::diag::trace(|| format!("recording said nothing: {change:?}"));
            if change == Change::Ended {
                return self.capture_changed(change);
            }
            self.capture_release();
        }
        if !self.capture_live() {
            return;
        }
        let ask = self.capture.captures.ask_due(now);
        let bounds = self.layout.content.win();
        for tab in self.tabs.all() {
            if let Live::Ready(web) = &tab.live {
                if web.is_recorded() {
                    web.record_at(bounds);
                } else if ask && web.is_hidden() {
                    web.ask_recorded(tab.id);
                }
            }
        }
        self.capture_timer();
    }

    /// A hidden view answered `capture::ASK_SCRIPT`.
    pub(super) fn capture_answer(&mut self, id: u64, visible: bool) {
        if !visible {
            return;
        }
        let bounds = self.layout.content.win();
        let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) else { return };
        // Shown since it was asked: its page is visible for that reason.
        if !web.is_hidden() || !self.capture.captures.found(id) {
            return;
        }
        crate::diag::trace(|| format!("recorded tab={id}: drawn out of the window"));
        web.record(bounds);
    }

    /// For the script control: whether a page records, and the recorded tabs.
    pub(super) fn capture_state(&self) -> serde_json::Value {
        serde_json::json!({ "live": self.capture_live(), "recorded": self.capture.captures.targets() })
    }
}
