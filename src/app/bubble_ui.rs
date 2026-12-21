//! The pop-up bubble of an extension as the app drives it (`bubble`): what
//! opens it, where it goes, and all that closes it. The page under the
//! bubble stays the active tab; the bubble closes when that changes.

use windows::Win32::{
    Foundation::{LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::{GetForegroundWindow, SendMessageW, WM_NCACTIVATE},
};

use super::App;
use crate::{
    bubble::{self, Event, Why},
    web,
};

impl App {
    /// Opens the pop-up of extension `index` in a bubble under its button.
    /// A click on the button of the open pop-up closes it. False when no
    /// bubble can open now (no engine, a locked window): the caller opens
    /// the page in a tab.
    pub(super) fn open_popup_bubble(&mut self, index: usize) -> bool {
        let Some(extension) = self.extensions.registry.extensions.get(index) else { return false };
        let Some(url) = extension.popup.as_deref().and_then(|p| extension.page_url(p)) else { return false };
        if bubble::second_click(index) {
            self.close_popup_bubble("its button again");
            return true;
        }
        self.close_popup_bubble("another pop-up");
        if self.locked() {
            return false;
        }
        let Some(env) = self.env.clone() else { return false };
        if self.mode.is_some() {
            self.close_omnibar();
        }
        self.hide_tip();
        self.hide_card();
        let (button, beside) = self.popup_button(index);
        let (tab, script) = self.popup_page_script();
        let request = bubble::Request {
            owner: self.hwnd,
            env: &env,
            key: index,
            tab,
            url: &url,
            script,
            button,
            beside,
            palette: &self.palette,
        };
        match bubble::open(request) {
            Ok(_) => true,
            Err(error) => {
                crate::diag::trace(|| format!("pop-up bubble: cannot open: {error}"));
                false
            }
        }
    }

    /// The button the bubble hangs from, in screen pixels: the initial of a
    /// pinned extension, else the puzzle piece; and whether the bubble goes
    /// beside it (the button at the foot of the tab column).
    fn popup_button(&self, index: usize) -> (RECT, bool) {
        let nth = self.extensions.registry.pinned().iter().position(|(i, _)| *i == index);
        let mark = nth.and_then(|n| self.layout.extension_marks.get(n)).copied();
        let mut button = mark.unwrap_or(self.layout.extensions);
        if button.width() <= 0 {
            // No button in the strip (the slim caption): the top right
            // corner of the page.
            let content = self.layout.content;
            button = crate::tabbar::Rect::new(content.right - 1, content.top - 1, content.right, content.top);
        }
        let mut corners = [POINT { x: button.left, y: button.top }, POINT { x: button.right, y: button.bottom }];
        unsafe {
            for corner in &mut corners {
                let _ = ClientToScreen(self.hwnd, corner);
            }
        }
        let rect = RECT { left: corners[0].x, top: corners[0].y, right: corners[1].x, bottom: corners[1].y };
        (rect, self.layout.gear_at_foot())
    }

    /// The tab under the bubble, and the script that tells the pop-up
    /// about it: its engine tab id when an extension told it
    /// (`on_shim_message`), its address and its title. A private tab is in
    /// another profile, where no extension runs: nothing of it is told.
    fn popup_page_script(&self) -> (Option<u64>, String) {
        let Some(tab) = self.tabs.active_tab().filter(|t| !t.private) else {
            return (self.tabs.active, bubble::page_script(None, "", ""));
        };
        (Some(tab.id), bubble::page_script(self.engine_tab_of(tab.id), &tab.url, &tab.title))
    }

    /// Destroys the bubble, its view and its window. `why` goes to the trace.
    pub(super) fn close_popup_bubble(&mut self, why: &str) {
        if !bubble::close() {
            return;
        }
        crate::diag::trace(|| format!("pop-up bubble: closed ({why})"));
        // The frame looked active while the bubble had the keyboard
        // (`WM_NCACTIVATE`): now it tells the truth again.
        let front = unsafe { GetForegroundWindow() } == self.hwnd;
        self.set_window_active(front);
        unsafe {
            SendMessageW(self.hwnd, WM_NCACTIVATE, Some(WPARAM(front as usize)), Some(LPARAM(0)));
        }
        if front {
            self.restore_focus();
        }
    }

    /// The active tab changed under the bubble: the pop-up was about the
    /// other one.
    pub(super) fn popup_bubble_follows(&mut self) {
        if bubble::is_open() && bubble::tab() != self.tabs.active {
            self.close_popup_bubble("the tab changed");
        }
    }

    pub(super) fn on_bubble_event(&mut self, event: Event) {
        match event {
            Event::Ready(serial, result) => {
                bubble::view_ready(serial, result);
            }
            Event::Size(serial, w, h) => {
                bubble::resize(serial, (w, h));
            }
            Event::Loaded(serial) => bubble::loaded(serial),
            Event::Message(serial, source, json) => {
                if bubble::serial() != Some(serial) {
                    return;
                }
                // The pop-up is no tab: only what is about the extension itself is taken.
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                self.on_view_message(&source, &json, now);
            }
            Event::Front(serial) => bubble::focus(serial),
            Event::Close(serial, why) => {
                if bubble::serial() == Some(serial) {
                    self.close_popup_bubble(close_reason(why));
                }
            }
            Event::NewWindow(serial, url, request) => {
                // The new tab loads the address itself: the page that asked
                // closes with its bubble, as in Chrome, and waits for no window.
                web::answer_new_window(request.id, None);
                if bubble::serial() != Some(serial) {
                    return;
                }
                self.close_popup_bubble("its page opened a tab");
                let at = self.tabs.after_active();
                self.open_tab(&url, at);
            }
        }
    }
}

/// Why the bubble closed, as the trace tells it.
fn close_reason(why: Why) -> &'static str {
    match why {
        Why::Escape => "Escape",
        Why::PageClosed => "the page closed itself",
        Why::LostFront => "a click outside",
        Why::Failed => "its process ended",
        Why::WindowClosed => "the window closed",
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/unit/app/bubble_ui.rs"]
#[rustfmt::skip]
mod tests;
