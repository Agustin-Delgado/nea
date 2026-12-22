//! The scroll of the app's own list boxes (the field's list, the lists of
//! Settings). Windows' scroll bar is a grey track with two arrows, in a
//! column of its own: beside rows that Nea draws it looks like another
//! program. The list has no `WS_VSCROLL`; a thin thumb is drawn over the
//! end of its rows, only when there is more than what fits, and this module
//! gives back what the bar did: the wheel, and dragging the thumb.
//!
//! A list box scrolls by moving the pixels on screen, which would drag the
//! thumb with them. Thus a scroll goes with the list's own drawing off, and
//! the list is drawn whole after it.

use std::cell::{Cell, RefCell};

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::InvalidateRect,
    UI::{
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        Shell::DefSubclassProc,
        WindowsAndMessaging::{
            GetClientRect, LB_GETCOUNT, LB_GETITEMHEIGHT, LB_GETTOPINDEX, LB_SETCURSEL, LB_SETTOPINDEX,
            SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SystemParametersInfoW,
            WHEEL_DELTA, WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
            WM_MOUSEWHEEL, WM_SETREDRAW,
        },
    },
};

use crate::{
    anim::{Levels, specs},
    design::Palette,
    gfx::{Color, Painter, RectF},
};

/// The thumb: its width at rest and under the pointer, and its distance
/// from the list's edge.
const THUMB: f32 = 4.0;
const THUMB_WIDE: f32 = 6.0;
const EDGE: f32 = 2.0;
/// The shortest thumb, so that a long list still has something to hold.
const THUMB_MIN: f32 = 28.0;
/// The band at the list's end where the pointer holds the thumb.
const BAND: f32 = 12.0;

/// Where a list is: its rows, the first one shown and how many fit whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub count: usize,
    pub top: usize,
    pub fit: usize,
}

impl View {
    /// The largest first row: the last page of the list.
    pub fn last_top(&self) -> usize {
        self.count.saturating_sub(self.fit)
    }
}

/// The thumb's top and height in a list `height` high; none when every row
/// fits.
pub fn thumb(view: View, height: f32, scale: f32) -> Option<(f32, f32)> {
    if view.fit == 0 || view.count <= view.fit {
        return None;
    }
    let track = height - 2.0 * EDGE * scale;
    let length = (track * view.fit as f32 / view.count as f32).max(THUMB_MIN * scale).min(track);
    let along = view.top.min(view.last_top()) as f32 / view.last_top() as f32;
    Some((EDGE * scale + (track - length) * along, length))
}

/// The first row for a thumb dragged to `y` (its top edge).
pub fn top_at(view: View, height: f32, scale: f32, y: f32) -> usize {
    let Some((_, length)) = thumb(view, height, scale) else { return 0 };
    let room = height - 2.0 * EDGE * scale - length;
    if room <= 0.0 {
        return 0;
    }
    let along = ((y - EDGE * scale) / room).clamp(0.0, 1.0);
    (along * view.last_top() as f32).round() as usize
}

thread_local! {
    /// The list whose thumb is held, and where on the thumb.
    static HELD: Cell<Option<(isize, f32)>> = const { Cell::new(None) };
    /// The list with the pointer on its thumb's band.
    static NEAR: Cell<isize> = const { Cell::new(0) };
    static LEVELS: RefCell<Levels<isize>> = RefCell::new(Levels::default());
    /// What is left of the wheel under one row (a touchpad sends small steps).
    static WHEEL: Cell<i32> = const { Cell::new(0) };
}

pub fn view(list: HWND) -> View {
    let ask = |msg| unsafe { SendMessageW(list, msg, Some(WPARAM(0)), None).0.max(0) as usize };
    let row = ask(LB_GETITEMHEIGHT).max(1);
    View { count: ask(LB_GETCOUNT), top: ask(LB_GETTOPINDEX), fit: client(list).bottom.max(0) as usize / row }
}

fn client(list: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(list, &mut rect);
    }
    rect
}

/// Runs what may scroll the list with the list's own drawing off, then asks
/// for the whole list.
fn quietly(list: HWND, f: impl FnOnce() -> LRESULT) -> LRESULT {
    unsafe {
        SendMessageW(list, WM_SETREDRAW, Some(WPARAM(0)), None);
        let result = f();
        SendMessageW(list, WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = InvalidateRect(Some(list), None, false);
        result
    }
}

fn scroll_to(list: HWND, top: usize) {
    let now = view(list);
    let top = top.min(now.last_top());
    if top != now.top {
        quietly(list, || unsafe { SendMessageW(list, LB_SETTOPINDEX, Some(WPARAM(top)), None) });
    }
}

/// How many rows a turn of the wheel moves.
fn wheel_rows() -> i32 {
    let mut lines = 3u32;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some(&mut lines as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    // "One screen at a time" is all ones.
    lines.clamp(1, 10) as i32
}

/// The rows to move for a wheel `delta` after `left` units not used yet, and
/// what stays unused.
pub fn wheel_step(delta: i32, left: i32, rows: i32) -> (i32, i32) {
    // A turn the other way drops what was left of the first one.
    let units = if (delta > 0) == (left > 0) { delta + left } else { delta };
    let unit = WHEEL_DELTA as i32 / rows.max(1);
    (units / unit, units % unit)
}

fn set_near(list: HWND, near: bool) {
    let key = list.0 as isize;
    let was = NEAR.with(Cell::get) == key;
    if was != near {
        NEAR.with(|n| n.set(if near { key } else { 0 }));
        unsafe {
            let _ = InvalidateRect(Some(list), None, false);
        }
    }
}

/// The pointer left the list.
pub fn left(list: HWND) {
    set_near(list, false);
}

/// The messages of a list that belong to its scroll. `None`: the list goes
/// on with the message.
pub fn message(list: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, scale: f32) -> Option<LRESULT> {
    let height = || client(list).bottom as f32;
    let (x, y) = ((lparam.0 & 0xFFFF) as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as i16 as f32);
    let key = list.0 as isize;
    match msg {
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (rows, rest) = wheel_step(delta, WHEEL.with(Cell::get), wheel_rows());
            WHEEL.with(|w| w.set(rest));
            let top = view(list).top as i32 - rows;
            scroll_to(list, top.max(0) as usize);
            Some(LRESULT(0))
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if x >= client(list).right as f32 - BAND * scale => {
            let now = view(list);
            let (top, length) = thumb(now, height(), scale)?;
            // On the thumb it is held where the pointer is; on the rest of
            // the band its middle comes to the pointer.
            let grip = if y >= top && y < top + length { y - top } else { length / 2.0 };
            HELD.with(|h| h.set(Some((key, grip))));
            unsafe {
                SetCapture(list);
            }
            scroll_to(list, top_at(now, height(), scale, y - grip));
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE => {
            if let Some((held, grip)) = HELD.with(Cell::get)
                && held == key
            {
                scroll_to(list, top_at(view(list), height(), scale, y - grip));
                return Some(LRESULT(0));
            }
            let near = x >= client(list).right as f32 - BAND * scale && thumb(view(list), height(), scale).is_some();
            set_near(list, near);
            None
        }
        WM_LBUTTONUP if HELD.with(Cell::get).is_some_and(|(held, _)| held == key) => {
            HELD.with(|h| h.set(None));
            unsafe {
                let _ = ReleaseCapture();
            }
            Some(LRESULT(0))
        }
        WM_CAPTURECHANGED if HELD.with(Cell::get).is_some_and(|(held, _)| held == key) => {
            HELD.with(|h| h.set(None));
            None
        }
        // The keyboard, or a row picked from outside, may scroll.
        WM_KEYDOWN | LB_SETCURSEL => Some(quietly(list, || unsafe { DefSubclassProc(list, msg, wparam, lparam) })),
        _ => None,
    }
}

/// Draws the thumb over the rows. True while it is still growing or
/// shrinking: the list has to paint its end again.
pub fn paint(g: &Painter, list: HWND, pal: &Palette, scale: f32) -> bool {
    let at = client(list);
    let Some((top, length)) = thumb(view(list), at.bottom as f32, scale) else { return false };
    let key = list.0 as isize;
    let now = std::time::Instant::now();
    let held = HELD.with(Cell::get).is_some_and(|(held, _)| held == key);
    let on = held || NEAR.with(Cell::get) == key;
    let (level, moving) = LEVELS.with(|l| {
        let l = &mut *l.borrow_mut();
        l.set(key, if on { 1.0 } else { 0.0 }, now, specs::HOVER);
        (l.get(key, now), l.moving(now))
    });
    let width = (THUMB + (THUMB_WIDE - THUMB) * level) * scale;
    let right = at.right as f32 - EDGE * scale;
    let ink = Color::from(pal.ink).with_alpha(0.22 + 0.18 * level);
    g.round(RectF::new(right - width, top, right, top + length), width / 2.0, ink);
    moving
}

/// The band the thumb is in, for a repaint of it alone.
pub fn band(list: HWND, scale: f32) -> RECT {
    let at = client(list);
    RECT { left: at.right - (BAND * scale).ceil() as i32, ..at }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/list_scroll.rs"]
#[rustfmt::skip]
mod tests;
