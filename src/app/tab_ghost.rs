//! The card that follows the pointer while a tab is pulled out of the
//! window, as in Chrome: the tab's title and where it goes on release (a
//! new window, or the Nea window under the pointer).

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, CreateFontW, CreateSolidBrush, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
            DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FillRect, HGDIOBJ, InvalidateRect, PAINTSTRUCT,
            SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

/// Logical size of the card, and how far it sits from the pointer.
const WIDTH: f32 = 260.0;
const HEIGHT: f32 = 56.0;
const OFFSET: f32 = 14.0;
const ALPHA: u8 = 238;

#[derive(Default)]
struct Look {
    title: String,
    hint: String,
    ground: u32,
    ink: u32,
    muted: u32,
    accent: u32,
    scale: f32,
}

thread_local! {
    static LOOK: RefCell<Look> = RefCell::new(Look::default());
}

/// What the card says about the release.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    NewWindow,
    OtherWindow,
}

pub fn hint_text(target: Target) -> &'static str {
    match target {
        Target::NewWindow => "Release: new window",
        Target::OtherWindow => "Release: move to this window",
    }
}

#[derive(Default)]
pub struct Ghost {
    hwnd: Option<HWND>,
}

pub struct Colors {
    pub ground: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
}

impl Ghost {
    /// Shows the card (or moves it) beside screen point `at`.
    pub fn show(&mut self, owner: HWND, at: POINT, title: &str, target: Target, colors: Colors, scale: f32) {
        let changed = LOOK.with(|l| {
            let mut l = l.borrow_mut();
            let hint = hint_text(target);
            let changed = l.title != title || l.hint != hint || l.scale != scale;
            *l = Look {
                title: title.to_string(),
                hint: hint.to_string(),
                ground: colors.ground,
                ink: colors.ink,
                muted: colors.muted,
                accent: colors.accent,
                scale,
            };
            changed
        });
        let hwnd = match self.hwnd {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) = create(owner) else { return };
                self.hwnd = Some(hwnd);
                crate::fade::fade_in(hwnd, crate::anim::specs::POPOVER_IN, ALPHA, 0);
                hwnd
            }
        };
        let (w, h) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
        let off = (OFFSET * scale).round() as i32;
        unsafe {
            let _ =
                SetWindowPos(hwnd, Some(HWND_TOPMOST), at.x + off, at.y + off, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            if changed {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
    }

    pub fn hide(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            crate::fade::fade_out(hwnd, crate::anim::specs::POPOVER_OUT, 0, Some(destroy));
        }
    }
}

fn destroy(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn create(owner: HWND) -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(ghost_proc),
            hInstance: instance,
            lpszClassName: w!("NeaTabGhost"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("NeaTabGhost"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), ALPHA, LWA_ALPHA);
        Some(hwnd)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

unsafe extern "system" fn ghost_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            LOOK.with(|l| {
                let l = l.borrow();
                let s = if l.scale > 0.0 { l.scale } else { 1.0 };
                let mut ps = PAINTSTRUCT::default();
                unsafe {
                    let hdc = BeginPaint(hwnd, &mut ps);
                    let mut rect = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rect);
                    let ground = CreateSolidBrush(COLORREF(l.ground));
                    FillRect(hdc, &rect, ground);
                    let _ = DeleteObject(ground.into());
                    // An accent bar on the left: the card is a tab on the move.
                    let bar = RECT { right: rect.left + (3.0 * s).round() as i32, ..rect };
                    let accent = CreateSolidBrush(COLORREF(l.accent));
                    FillRect(hdc, &bar, accent);
                    let _ = DeleteObject(accent.into());
                    SetBkMode(hdc, TRANSPARENT);
                    let pad = (14.0 * s).round() as i32;
                    let half = rect.bottom / 2;
                    let title_font = CreateFontW(
                        -(14.0 * s).round() as i32,
                        0,
                        0,
                        0,
                        500,
                        0,
                        0,
                        0,
                        Default::default(),
                        Default::default(),
                        Default::default(),
                        Default::default(),
                        0,
                        w!("Segoe UI"),
                    );
                    let hint_font = CreateFontW(
                        -(12.0 * s).round() as i32,
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        Default::default(),
                        Default::default(),
                        Default::default(),
                        Default::default(),
                        0,
                        w!("Segoe UI"),
                    );
                    let flags = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
                    let old = SelectObject(hdc, HGDIOBJ(title_font.0));
                    SetTextColor(hdc, COLORREF(l.ink));
                    let mut top = RECT { left: pad, top: (4.0 * s) as i32, right: rect.right - pad, bottom: half + 2 };
                    let mut title = wide(if l.title.is_empty() { "New tab" } else { &l.title });
                    DrawTextW(hdc, &mut title, &mut top, flags);
                    SelectObject(hdc, HGDIOBJ(hint_font.0));
                    SetTextColor(hdc, COLORREF(l.muted));
                    let mut bottom = RECT {
                        left: pad,
                        top: half - 2,
                        right: rect.right - pad,
                        bottom: rect.bottom - (4.0 * s) as i32,
                    };
                    let mut hint = wide(&l.hint);
                    DrawTextW(hdc, &mut hint, &mut bottom, flags);
                    SelectObject(hdc, old);
                    let _ = DeleteObject(title_font.into());
                    let _ = DeleteObject(hint_font.into());
                    let _ = EndPaint(hwnd, &ps);
                }
            });
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/unit/app/tab_ghost.rs"]
#[rustfmt::skip]
mod tests;
