//! Sign-in windows of extensions as the app drives them
//! (`identity.launchWebAuthFlow`, `web_auth`): the window that opens, the
//! redirect that ends it, the person closing it, the time that runs out,
//! and the result that goes back to the extension.
//!
//! A window of a flow is a pop-up window (`popup_window`) that is not on
//! screen until its first page is in (an interactive flow) or never (a flow
//! that is not interactive). The result reaches the extension through a
//! page of its own that Nea opens out of sight, as for a click on its
//! button (`nea-action.html`, `extension_action.js`).

use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, TIMER_AUTH};
use crate::{
    popup_window::{self, Asked, Auth, AuthEvent, Kind, Request, Show, Why},
    web_auth::{self, Op, Outcome, Start},
};

/// How often the deadlines of the flows are looked at while one waits.
const TICK_MS: u32 = 250;
/// A sign-in window that is still not on screen after this shows itself:
/// a page that does not load is the person's to close.
const REVEAL_AFTER: Duration = Duration::from_secs(8);

impl App {
    /// A request of the shim of the extension with this engine id.
    pub(super) fn on_auth_op(&mut self, extension: String, flow: i64, op: Op) {
        match op {
            Op::Start(start) => self.start_auth(&extension, flow, start),
        }
    }

    fn start_auth(&mut self, extension: &str, flow: i64, start: Start) {
        crate::diag::trace(|| {
            format!("extension {extension} starts sign-in {flow} (interactive={})", start.interactive)
        });
        let Some(env) = self.env.clone().filter(|_| !self.locked()) else {
            self.deliver_auth(extension, flow, &Outcome::Error(web_auth::NOT_LOADED));
            return;
        };
        let wait = if start.interactive { REVEAL_AFTER } else { start.timeout };
        let request = Request {
            owner: self.hwnd,
            env: &env,
            extension,
            id: flow,
            kind: Kind::Popup,
            url: &start.url,
            asked: Asked { left: None, top: None, width: Some(web_auth::WIDTH), height: Some(web_auth::HEIGHT) },
            focused: true,
            show: Show::Hidden,
            palette: &self.palette,
            auth: Some(Auth {
                flow,
                interactive: start.interactive,
                abort_on_load: start.abort_on_load,
                deadline: Some(Instant::now() + wait),
                revealed: false,
            }),
        };
        match popup_window::open(request) {
            Ok(_) => unsafe {
                SetTimer(Some(self.hwnd), TIMER_AUTH, TICK_MS, None);
            },
            Err(error) => {
                crate::diag::trace(|| format!("sign-in {flow}: cannot open: {error}"));
                self.deliver_auth(extension, flow, &Outcome::Error(web_auth::NOT_LOADED));
            }
        }
    }

    /// What a sign-in window saw.
    pub(super) fn on_auth_event(&mut self, serial: u64, event: AuthEvent) {
        let Some((_, auth)) = popup_window::auth_of(serial) else { return };
        match event {
            AuthEvent::Redirect(url) => self.end_auth(serial, Outcome::Url(url)),
            AuthEvent::Loaded(ok) => match web_auth::on_loaded(auth.interactive, auth.abort_on_load, ok) {
                Some(outcome) => self.end_auth(serial, outcome),
                // The first page of an interactive flow shows the window.
                None => {
                    popup_window::reveal(serial);
                }
            },
        }
    }

    /// A sign-in window is closed: by the person (the flow is not
    /// approved) or because its page ended. True when it was one.
    pub(super) fn auth_window_closed(&mut self, serial: u64, why: Why) -> bool {
        if popup_window::auth_of(serial).is_none() {
            return false;
        }
        let error = match why {
            Why::Failed => web_auth::NOT_LOADED,
            Why::PageClosed | Why::WindowClosed => web_auth::DENIED,
        };
        self.end_auth(serial, Outcome::Error(error));
        true
    }

    /// The timer: a flow that is not interactive gives up at its deadline,
    /// and a window that was kept out of sight too long comes on screen.
    pub(super) fn auth_tick(&mut self) {
        for serial in popup_window::expired_auth(Instant::now()) {
            match popup_window::auth_of(serial) {
                Some((_, auth)) if auth.interactive => {
                    popup_window::reveal(serial);
                }
                Some(_) => self.end_auth(serial, Outcome::Error(web_auth::NEEDS_USER)),
                None => {}
            }
        }
        if !popup_window::auth_waiting() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_AUTH);
            }
        }
    }

    /// Closes the window of a flow and gives the extension the result.
    fn end_auth(&mut self, serial: u64, outcome: Outcome) {
        let Some((extension, auth)) = popup_window::end_auth(serial) else { return };
        crate::diag::trace(|| format!("sign-in {}: ended ({})", auth.flow, outcome_words(&outcome)));
        self.deliver_auth(&extension, auth.flow, &outcome);
        if !popup_window::auth_waiting() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_AUTH);
            }
        }
    }

    /// The result goes to the extension through its own page, out of sight.
    fn deliver_auth(&mut self, engine_id: &str, flow: i64, outcome: &Outcome) {
        let Some(index) = self.extensions.registry.find_engine(engine_id) else { return };
        let query = web_auth::action_query(flow, outcome);
        if !self.open_action_page_with(index, &query) {
            crate::diag::trace(|| format!("sign-in {flow}: the extension has no page to tell the result through"));
        }
    }
}

/// The end of a flow as the trace tells it (never the address: it can hold
/// a token).
fn outcome_words(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Url(_) => "redirect",
        Outcome::Error(text) => text,
    }
}
