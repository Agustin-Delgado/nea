//! The last look of a page (`look.rs`) wired to the window. A tab that
//! comes back with a view that has nothing to draw (made out of sight, or
//! parked) shows its picture from disk at once, in a window over the
//! page; the window goes when the page has drawn its first frame
//! (`WebTab::after_frame`), and at the latest after `look::HOLD`.
//!
//! Measured before: a page loaded out of sight came on screen 350 ms after
//! the click, with an empty ground until then.

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT, UpdateWindow},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

use super::App;
use crate::{image, look, tabs::Live};

const TIMER_LOOK: usize = 0x56;
/// The page drew its frame: the compositor shows it at the next refresh.
const AFTER_DRAWN_MS: u32 = 50;
const TIMER_LOOK_SAVE: usize = 0x57;
/// A page that came on screen gets its picture this much later.
const SAVE_AFTER_MS: u32 = 1500;
const SAVE_AGAIN_MS: u32 = 4000;
const TIMER_LOOK_HELD: usize = 0x58;
/// The longest a left view stays under the new page for its picture. The
/// engine takes it in a frame or two.
const HELD_MS: u32 = 300;

thread_local! {
    /// The second picture of this time on screen is asked for.
    static SAVED_AGAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WINDOW: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PICTURE: RefCell<Option<image::Pixels>> = const { RefCell::new(None) };
    /// The tab whose picture is up.
    static TAB: RefCell<Option<u64>> = const { RefCell::new(None) };
}

unsafe extern "system" fn look_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                PICTURE.with(|p| {
                    if let Some(px) = p.borrow().as_ref() {
                        let rect = RECT { left: 0, top: 0, right: px.width as i32, bottom: px.height as i32 };
                        crate::gfx::picture_gdi(hdc, rect, &px.data, px.width, px.height);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe extern "system" fn on_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    hide();
}

unsafe extern "system" fn on_save_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    super::with_app(|app| {
        for tab in app.visible_tabs() {
            app.capture_thumb(tab, true);
        }
    });
    // A page that woke may not have drawn yet at the first one (its empty
    // picture is not kept): one more, later.
    if !SAVED_AGAIN.with(|s| s.replace(true)) {
        unsafe {
            SetTimer(Some(hwnd), TIMER_LOOK_SAVE, SAVE_AGAIN_MS, Some(on_save_timer));
        }
    }
}

unsafe extern "system" fn on_held_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    super::with_app(|app| app.release_views(None));
}

fn window(owner: HWND) -> Option<HWND> {
    if let Some(hwnd) = WINDOW.with(|w| *w.borrow()) {
        return Some(hwnd);
    }
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(look_proc),
            hInstance: instance,
            lpszClassName: w!("NeaLook"),
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("NeaLook"),
            None,
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .ok()?
    };
    WINDOW.with(|w| *w.borrow_mut() = Some(hwnd));
    Some(hwnd)
}

/// Takes the picture down and lets go of its pixels.
fn hide() {
    TAB.with(|t| *t.borrow_mut() = None);
    PICTURE.with(|p| *p.borrow_mut() = None);
    if let Some(hwnd) = WINDOW.with(|w| *w.borrow()) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Whether the picture of `id` is up (for scripts).
pub(super) fn shown_for() -> Option<u64> {
    TAB.with(|t| *t.borrow())
}

impl App {
    /// Before the view of `id` is shown: its picture, when the view has
    /// nothing to draw. Call `look_wait` after the view is shown.
    pub(super) fn show_look(&mut self, id: u64) {
        hide();
        let Some(tab) = self.tabs.get(id) else { return };
        let cold = match &tab.live {
            Live::Ready(web) => !web.drawn,
            _ => false,
        };
        crate::diag::trace(|| format!("look tab={id} cold={cold} url={}", tab.url));
        if !cold || tab.private || !look::wanted(&tab.url) {
            return;
        }
        let panes = self.shown_panes();
        let [(pane_id, pane)] = panes.as_slice() else { return };
        if *pane_id != id {
            return;
        }
        crate::diag::trace(|| format!("look tab={id} file={}", look::key(&tab.url)));
        let rect = RECT { left: pane.left, top: pane.top, right: pane.right, bottom: pane.bottom };
        let width = (rect.right - rect.left).max(0) as u32;
        let file = look::path(&crate::storage::data_dir().join(look::DIR), &tab.url);
        let Some(px) = std::fs::read(file).ok().and_then(|bytes| image::decode_fit(&bytes, width)) else { return };
        let Some(hwnd) = window(self.hwnd) else { return };
        // The picture fits the width; it never stands past the page.
        let height = (px.height as i32).min(rect.bottom - rect.top);
        PICTURE.with(|p| *p.borrow_mut() = Some(px));
        TAB.with(|t| *t.borrow_mut() = Some(id));
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                rect.left,
                rect.top,
                width as i32,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = UpdateWindow(hwnd);
            SetTimer(Some(self.hwnd), TIMER_LOOK, look::HOLD.as_millis() as u32, Some(on_timer));
        }
    }

    /// After the view of `id` is shown: the picture goes when it draws,
    /// and a new one is taken a moment later. The one taken when the tab
    /// is left is often lost: the view is hidden before the engine
    /// finishes it.
    pub(super) fn look_wait(&self, id: u64) {
        SAVED_AGAIN.with(|s| s.set(false));
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LOOK_SAVE, SAVE_AFTER_MS, Some(on_save_timer));
        }
        if shown_for() != Some(id) {
            return;
        }
        match self.tabs.get(id).map(|t| &t.live) {
            Some(Live::Ready(web)) => web.after_frame(id),
            _ => hide(),
        }
    }

    /// The tab `id` is left: its picture is taken now, as the person last
    /// saw it. A picture from the first seconds on screen is wrong after a
    /// scroll, and the page then moves when it replaces the picture. The
    /// view stays visible under the new page until the engine has the
    /// picture (`Event::Captured`): a hidden view gives an empty one.
    pub(super) fn leave_view(&mut self, id: u64) {
        let drawn = matches!(self.tabs.get(id).map(|t| &t.live), Some(Live::Ready(web)) if web.drawn);
        // A view that did not draw yet would put an empty page over the picture.
        if !drawn || !self.capture_thumb(id, true) {
            return;
        }
        if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) {
            web.held = true;
        }
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LOOK_HELD, HELD_MS, Some(on_held_timer));
        }
    }

    /// `Event::Captured`: a view held for its picture can go.
    pub(super) fn view_captured(&mut self, id: u64) {
        self.release_views(Some(id));
    }

    /// Lets the held views go (all of them for `None`), and hides the ones
    /// out of sight.
    fn release_views(&mut self, id: Option<u64>) {
        let mut released = false;
        for tab in self.tabs.all_mut() {
            if id.is_some_and(|id| id != tab.id) {
                continue;
            }
            if let Live::Ready(web) = &mut tab.live
                && web.held
            {
                web.held = false;
                released = true;
            }
        }
        if released {
            self.show_active();
        }
    }

    /// `Event::Drawn`: the page is on screen.
    pub(super) fn look_drawn(&self, id: u64) {
        if shown_for() == Some(id) {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_LOOK, AFTER_DRAWN_MS, Some(on_timer));
            }
        }
    }

    /// The tab was left, closed or moved: its picture goes at once.
    pub(super) fn drop_look(&self) {
        if shown_for().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_LOOK);
            }
            hide();
        }
    }
}
