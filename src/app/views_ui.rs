//! Which views are on screen: the active tab's (and its partner's, when
//! split) are shown, the others hidden.
//!
//! Each show or hide is a call to the engine's process. It is a few
//! milliseconds when the engine is idle, and hundreds when it is busy (many
//! views made or closed). So a tab switch tells the engine only what
//! changed: the views that are already hidden get no call, and with 200
//! tabs a switch is still one show and one hide. The page that comes on
//! screen goes first. The hide is not put off to a later tick: it then fell
//! inside the slide of the strip and stopped it for 50-100 ms.

use windows::Win32::Foundation::RECT;

use super::App;
use crate::tabs::Live;

/// What a tab's view is, as far as showing it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    /// No view: the tab sleeps.
    Asleep,
    /// The engine makes its view.
    Creating,
    /// A live view, and whether it is on screen now.
    Ready { shown: bool },
}

/// One call to make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Change {
    Show(u64, RECT),
    Hide(u64),
    Wake(u64),
}

/// The calls that put `wanted` on screen (each tab with its place) and take
/// the other views off. A view already hidden gets no call. Linear in the
/// number of tabs.
pub(super) fn plan(tabs: &[(u64, View)], wanted: &[(u64, RECT)]) -> Vec<Change> {
    let mut shows = Vec::new();
    let mut hides = Vec::new();
    for &(id, view) in tabs {
        let place = wanted.iter().find(|(shown, _)| *shown == id).map(|(_, r)| *r);
        match (view, place) {
            (View::Ready { .. }, Some(r)) => shows.push(Change::Show(id, r)),
            (View::Ready { shown: true }, None) => hides.push(Change::Hide(id)),
            (View::Asleep, Some(_)) => shows.push(Change::Wake(id)),
            _ => {}
        }
    }
    // What comes on screen first.
    shows.extend(hides);
    shows
}

impl App {
    /// Shows the active tab's view (and its partner's, when split), creating
    /// them if asleep, and hides the rest.
    pub(super) fn show_active(&mut self) {
        // A minimized window hides its pages (refer to `memory_ui`), and so
        // does a locked one (`lock_ui`): the pages keep running.
        let wanted = if self.memory.pages_hidden() || self.locked() { Vec::new() } else { self.shown_panes() };
        // Every space: the page of the space just left is still on screen.
        let views: Vec<(u64, View)> = self.tabs.all().map(|t| (t.id, view_of(&t.live))).collect();
        let mut wake = Vec::new();
        let mut hid = false;
        let changes = plan(&views, &wanted);
        let new_view = changes.iter().any(|c| matches!(c, Change::Wake(_)));
        for change in changes {
            match change {
                Change::Show(id, bounds) => {
                    if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) {
                        let _doing = crate::diag::doing(&"view:show", id);
                        web.show(bounds);
                    }
                    self.ask_first_frame(id);
                }
                Change::Hide(id) => {
                    if new_view && self.has_no_look(id) {
                        self.leave_view(id);
                    }
                    // A view left a moment ago goes when its picture is taken.
                    if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live)
                        && !web.held
                    {
                        let _doing = crate::diag::doing(&"view:hide", id);
                        web.hide();
                        hid = true;
                    }
                }
                Change::Wake(id) => wake.push(id),
            }
        }
        for id in wake {
            self.wake(id);
        }
        if hid {
            self.capture_view_hidden();
        }
        if self.tabs.active_tab().is_some() {
            self.engine.clear_private_hint();
        }
        self.keyboard_off_hidden_views();
        self.update_title();
        self.autofill_follow();
        self.place_vault_bar();
        self.refresh_nav();
        self.look_raise();
        self.place_side_panel();
        self.place_corners();
    }

    /// The round corners over the pages on screen, on top of their views.
    /// The radii of the card's corners for a page at `rect` (none when the
    /// page is not a card), in `Corner::ALL`'s order.
    pub(super) fn pane_radii(&self, rect: windows::Win32::Foundation::RECT) -> [i32; 4] {
        if !self.layout.card || self.fullscreen.on() {
            return [0; 4];
        }
        let (width, height) = self.client_size();
        let maximized = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.hwnd) }.as_bool();
        let page = crate::tabbar::Rect::new(rect.left, rect.top, rect.right, rect.bottom);
        crate::tabbar::card_radii(page, width, height, self.scale, maximized).map(|v| v.round() as i32)
    }

    pub(super) fn place_corners(&mut self) {
        let pages: Vec<windows::Win32::Foundation::RECT> =
            if self.layout.card && !self.memory.pages_hidden() && !self.locked() && !self.fullscreen.on() {
                self.shown_panes().into_iter().map(|(_, r)| r).collect()
            } else {
                Vec::new()
            };
        let (width, height) = self.client_size();
        let maximized = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.hwnd) }.as_bool();
        let pages: Vec<_> = pages
            .into_iter()
            .map(|r| {
                let page = crate::tabbar::Rect::new(r.left, r.top, r.right, r.bottom);
                let radii = crate::tabbar::card_radii(page, width, height, self.scale, maximized);
                (r, radii.map(|v| v.round() as i32))
            })
            .collect();
        let mut pages = pages;
        // The panel's header is painted with its round top; its view has
        // square corners, so the bottom ones are put over it.
        if let Some(frame) = self.side_panel_frame().filter(|_| self.layout.card) {
            let radii = crate::tabbar::card_radii(frame.card, width, height, self.scale, maximized);
            let [_, _, bl, br] = radii.map(|v| v.round() as i32);
            pages.push((frame.card.win(), [0, 0, bl, br]));
        }
        self.corners.place(self.hwnd, &pages, self.palette.chrome, self.palette.line);
    }
}

fn view_of(live: &Live<crate::web::WebTab>) -> View {
    match live {
        Live::Asleep => View::Asleep,
        Live::Creating => View::Creating,
        Live::Ready(web) => View::Ready { shown: web.is_shown() },
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/unit/app/views_ui.rs"]
#[rustfmt::skip]
mod tests;
