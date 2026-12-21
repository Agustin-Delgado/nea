//! The pop-up windows of extensions as the app drives them (`popup_window`):
//! what opens, changes and closes them, and what happens to the pages
//! that ask for a new window.

use super::App;
use crate::{
    popup_window::{self, Event, Op, Why},
    web,
};

impl App {
    /// A pop-up window asked for by the shim of an extension. When none can
    /// open, the shim finds no new view and opens a tab instead.
    pub(super) fn on_window_message(&mut self, source: &str, extension: String, id: i64, op: Op) {
        if !self.shim_speaks_for(source, &extension) {
            return;
        }
        match op {
            Op::Open { url, kind, asked, focused, show } => {
                crate::diag::trace(|| format!("extension {extension} opens a {} window {id} at {url}", kind.name()));
                if self.locked() || popup_window::serial_of(&extension, id).is_some() {
                    return;
                }
                let Some(env) = self.env.clone() else { return };
                let request = popup_window::Request {
                    owner: self.hwnd,
                    env: &env,
                    extension: &extension,
                    id,
                    kind,
                    url: &url,
                    asked,
                    focused,
                    show,
                    palette: &self.palette,
                    auth: None,
                };
                if let Err(error) = popup_window::open(request) {
                    crate::diag::trace(|| format!("popup window: cannot open: {error}"));
                }
            }
            Op::Update { asked, focused, show } => {
                if let Some(serial) = popup_window::serial_of(&extension, id) {
                    popup_window::update(serial, asked, focused, show);
                }
            }
            Op::Close => {
                if let Some(serial) = popup_window::serial_of(&extension, id) {
                    popup_window::close(serial);
                }
            }
        }
    }

    /// Closes the pop-up windows of an extension that was removed or turned
    /// off (None: all of them).
    pub(super) fn close_popup_windows(&mut self, extension: Option<&str>) {
        let closed = popup_window::close_all(extension);
        if closed > 0 {
            crate::diag::trace(|| format!("popup windows: {closed} closed with their extension"));
        }
    }

    pub(super) fn on_popup_window_event(&mut self, event: Event) {
        match event {
            Event::Ready(serial, result) => {
                popup_window::view_ready(serial, result);
            }
            Event::Loaded(serial) => popup_window::loaded(serial),
            Event::Title(serial) => popup_window::retitle(serial),
            Event::Front(serial) => popup_window::focus(serial),
            Event::Close(serial, why) => {
                crate::diag::trace(|| format!("popup window {serial}: closing ({})", close_reason(why)));
                // The window of a sign-in tells the extension that it was
                // not approved.
                if !self.auth_window_closed(serial, why) {
                    popup_window::close(serial);
                }
            }
            Event::Auth(serial, event) => self.on_auth_event(serial, event),
            Event::Message(serial, source, json) => {
                if !popup_window::is_open(serial) {
                    return;
                }
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                // The window is no tab: only what is about the extension
                // itself is taken (its button, its errors, its windows).
                self.on_view_message(&source, &json, now);
            }
            Event::NewWindow(serial, url, request) => {
                // The new tab loads the address itself.
                web::answer_new_window(request.id, None);
                if !popup_window::is_open(serial) {
                    return;
                }
                let at = self.tabs.after_active();
                self.open_tab(&url, at);
            }
        }
    }
}

fn close_reason(why: Why) -> &'static str {
    match why {
        Why::PageClosed => "the page closed itself",
        Why::WindowClosed => "the window was closed",
        Why::Failed => "its process ended",
    }
}
