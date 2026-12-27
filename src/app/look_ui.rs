//! The last look of a page (`look.rs`) wired to the window. A tab that
//! comes back with a view that has nothing to draw (made out of sight, or
//! parked) shows its picture from disk at once, in a window over the
//! page; the window goes when the page has drawn its first frame
//! (`WebTab::after_frame`) and the screen shows it under the picture
//! (`spots.rs`). When the page is not as in its picture, a capture of the
//! view that shows the page is enough. The latest is `look::HOLD`.
//!
//! Measured before: a page loaded out of sight came on screen 350 ms after
//! the click, with an empty ground until then.
//!
//! A window that a torn tab opened (`tear_ui`) shows the picture the old
//! window made of the page, from a file with a one-time name in the same
//! folder, until the page paints. The window deletes the file when the
//! picture goes, and at exit.

use std::{
    cell::RefCell,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt, ClientToScreen,
            CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC,
            SRCCOPY, SelectObject,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

use super::App;
use crate::{
    image, look,
    spots::{self, Sight, Spots},
    tabs::Live,
};

const TIMER_LOOK: usize = 0x56;
/// Two animation frames do not prove that the page is on screen: a view that
/// wakes from a park makes its surfaces again, and Notion stayed white for 5
/// frames 150 ms after them. The picture goes when a capture of the view has
/// the page in it; the screen shows that frame this much later.
const AFTER_PROOF_MS: u32 = 50;
const TIMER_LOOK_PROOF: usize = 0x63;
/// With clear pixels in the picture, the screen itself tells when the page is
/// there. A capture then only helps for a page that is not as in its picture:
/// it is asked when the screen says so, or this much later. Asked at once, it
/// took the engine from the page that it waited for.
const PROOF_AFTER_MS: u32 = 300;
/// A capture that came back empty is asked for again this much later.
const PROOF_AGAIN_MS: u32 = 50;
/// The screen is read again this much later, until it shows the page. A read
/// takes one frame of the screen.
const READ_AGAIN: Duration = Duration::from_millis(4);
/// The capture shows the page, but the screen is empty under the picture:
/// the picture stays this much longer at most.
const EMPTY_AFTER_PROOF: Duration = Duration::from_millis(1000);
const TIMER_LOOK_SAVE: usize = 0x57;
/// A page that came on screen gets its picture this much later.
const SAVE_AFTER_MS: u32 = 1500;
const SAVE_AGAIN_MS: u32 = 4000;
const TIMER_LOOK_HELD: usize = 0x58;
/// The longest a left view stays under the new page for its picture. The
/// engine takes it in a frame or two.
const HELD_MS: u32 = 300;
/// The longest when the new tab has no picture: the view left is all
/// there is to show until the new page draws. Let go at 300 ms, it left
/// the empty ground for up to 200 ms before a heavy page drew (recorded).
const HELD_BARE_MS: u32 = 1000;
const TIMER_INCOMING: usize = 0x64;
const TIMER_INCOMING_PROOF: usize = 0x65;
/// A new page tells when its first content is on screen. One that never does
/// (no text and no image) is captured each time this passes. Captured all the
/// time, a new tab showed its page 200 ms late: each capture took the engine
/// from the page for 60 to 150 ms (traced).
const PROOF_OF_A_PAGE_THAT_TELLS_MS: u32 = 300;
/// After the new page says it drew (two of its animation frames), the
/// screen shows that frame this much later; the view left goes under it then.
const AFTER_INCOMING_MS: u32 = 20;
/// The longest the picture of a torn tab stays when the page does not say
/// that it drew: a slow page. The page is left empty after it, as any other.
const LAUNCH_HOLD_MS: u32 = 6000;

thread_local! {
    /// The second picture of this time on screen is asked for.
    static SAVED_AGAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WINDOW: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// Where the picture is up, in the client coordinates of its owner.
    static PLACED: std::cell::Cell<Option<(HWND, i32, i32)>> = const { std::cell::Cell::new(None) };
    /// When the picture went up, for the trace: the person sees no live page
    /// until it goes.
    static UP_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// The clear pixels of the picture that is up, of each page in it, with
    /// the place of that page in the picture. Empty: a page has none, and only
    /// a capture tells when they came.
    static SPOTS: RefCell<Vec<(POINT, Spots)>> = const { RefCell::new(Vec::new()) };
    /// The pages under the picture that no capture showed yet.
    static UNPROVED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    /// The other page of the pair under the picture.
    static PARTNER: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// When a capture of the engine showed the page of the picture that is up.
    static PROVED_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// The tab whose picture is up.
    static TAB: RefCell<Option<u64>> = const { RefCell::new(None) };
    /// The file of the picture of a torn tab, while that picture is up.
    static LAUNCH_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The tab just shown under a view left a moment ago, until it draws.
    static INCOMING: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// The incoming page has a document and tells when it painted: a capture
    /// is only for a page that never says so.
    static TELLS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When the incoming tab was shown, for the trace.
    static INCOMING_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// The held views whose picture came while the new page had not drawn.
    static CAPTURED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// Goes up with each picture and when it goes: a thread that reads the
/// screen for an older one ends.
static ROUND: AtomicU64 = AtomicU64::new(0);
/// The last read of the screen found one colour under the picture.
static EMPTY: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn look_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Clicks and the wheel go through to the page under it.
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe extern "system" fn on_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    let waits = PROVED_AT.with(|p| p.get()).is_some_and(|at| at.elapsed() < EMPTY_AFTER_PROOF);
    if waits && EMPTY.load(Ordering::Relaxed) {
        crate::diag::trace(|| "look stays: the engine has the page, the screen is empty".to_string());
        // The timer goes on.
        return;
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    hide();
}

/// `WM_APP_SEEN`: the screen shows the page under the picture of this round,
/// or (`other`) something that is not as in the picture: a capture tells.
pub(super) fn on_seen(owner: HWND, round: u64, other: bool) {
    if ROUND.load(Ordering::Relaxed) != round || shown_for().is_none() {
        return;
    }
    if other {
        unsafe {
            SetTimer(Some(owner), TIMER_LOOK_PROOF, 1, Some(on_proof_timer));
        }
        return;
    }
    crate::diag::trace(|| "look: the screen shows the page under it".to_string());
    hide();
}

/// Reads the column of the spots from the screen, on a thread of its own (a
/// read waits for the compositor), until it shows the page two times. The
/// first frames of a view that wakes can go again.
fn watch_screen(app: HWND) {
    let spots = SPOTS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let Some(hwnd) = WINDOW.with(|w| *w.borrow()).filter(|_| !spots.is_empty()) else { return };
    let mut place = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut place) }.is_err() {
        return;
    }
    let (round, app) = (ROUND.load(Ordering::Relaxed), app.0 as isize);
    let columns: Vec<(POINT, Spots)> = spots
        .into_iter()
        .map(|(at, s)| (POINT { x: place.left + at.x + s.left as i32, y: place.top + at.y }, s))
        .collect();
    let _ = std::thread::Builder::new().name("screen".into()).spawn(move || {
        let until = Instant::now() + look::HOLD;
        let (mut times, mut last, mut told) = (0, None, false);
        let tell = |other: bool| unsafe {
            let _ = PostMessageW(
                Some(HWND(app as *mut _)),
                crate::web::WM_APP_SEEN,
                WPARAM(round as usize),
                LPARAM(isize::from(other)),
            );
        };
        read_screen(&columns, |sight| {
            if ROUND.load(Ordering::Relaxed) != round {
                return false;
            }
            EMPTY.store(sight == Sight::Empty, Ordering::Relaxed);
            if last.replace(sight) != Some(sight) {
                crate::diag::trace(|| format!("look: under the picture the screen has: {sight:?}"));
            }
            if sight == Sight::Other && !std::mem::replace(&mut told, true) {
                tell(true);
            }
            times = if sight == Sight::Page { times + 1 } else { 0 };
            if times == 2 {
                tell(false);
                return false;
            }
            std::thread::sleep(READ_AGAIN);
            Instant::now() < until
        });
    });
}

/// Gives what the screen shows at the spots of all the pages to `each`, again
/// and again while it says so.
fn read_screen(columns: &[(POINT, Spots)], mut each: impl FnMut(Sight) -> bool) {
    let width = spots::COLUMN as i32;
    let height = columns.iter().map(|(_, s)| s.height as i32).max().unwrap_or(0);
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &rows(width, height), DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(dc, bitmap.into());
            'reads: loop {
                let mut all = Sight::Page;
                for (at, spots) in columns {
                    let rows = spots.height as i32;
                    // A locked screen cannot be read.
                    if BitBlt(dc, 0, 0, width, rows, Some(screen), at.x, at.y, SRCCOPY).is_err() {
                        break 'reads;
                    }
                    let _ = GdiFlush();
                    let column = std::slice::from_raw_parts(bits as *const u8, (width * rows * 4) as usize);
                    all = spots::both(all, spots::see(spots, column));
                }
                if !each(all) {
                    break;
                }
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
}

/// The size of a picture that is up, and the spots of each page in it.
type Shown = ((u32, u32), Vec<(POINT, Spots)>);

/// Finds the spots of a picture `width` px wide, and makes them clear.
fn spotted(out: &mut [u8], width: usize) -> Option<Spots> {
    let found = spots::find(out, width, out.len() / 4 / width.max(1))?;
    spots::clear(out, width, &found);
    Some(found)
}

/// A bitmap of BGRA rows, the first one at the top.
fn rows(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

unsafe extern "system" fn on_proof_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    let tabs = UNPROVED.with(|u| u.borrow().clone());
    super::with_app(|app| tabs.iter().for_each(|tab| app.prove_look(*tab)));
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
    if INCOMING.with(|i| i.take()).is_some() {
        crate::diag::trace(|| "held views released before the new page drew".to_string());
    }
    CAPTURED.with(|c| c.borrow_mut().clear());
    super::with_app(|app| app.release_views(None));
}

unsafe extern "system" fn on_incoming_proof_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    if let Some(tab) = INCOMING.with(|i| i.get()) {
        super::with_app(|app| app.prove_incoming(tab));
    }
}

unsafe extern "system" fn on_incoming_timer(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    super::with_app(|app| app.incoming_on_screen());
}

/// A picture decoded ahead of the click, while the pointer rests on its tab
/// (`prepare_look`): the file it came from, the width it fits, and its pixels.
/// Read and decoded at the tab change, the picture held the window for 20
/// to 29 ms (5 sites, traced), and came on screen that much later.
type Prepared = (PathBuf, u32, image::Pixels);

/// At most one picture waits here, the last one asked for; a new request
/// or a tab change lets it go.
static PREPARED: std::sync::Mutex<Option<Prepared>> = std::sync::Mutex::new(None);
/// The last request: a decode that ends after a newer one was asked keeps nothing.
static PREPARED_FOR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn take_prepared(file: &std::path::Path, width: u32) -> Option<image::Pixels> {
    let mut slot = PREPARED.lock().ok()?;
    match slot.take() {
        Some((f, w, px)) if f == file && w == width => Some(px),
        _ => None,
    }
}

/// Lets go of a picture decoded ahead of a click that did not come.
pub(super) fn drop_prepared() {
    if let Ok(mut f) = PREPARED_FOR.lock() {
        *f = None;
    }
    if let Ok(mut slot) = PREPARED.lock() {
        *slot = None;
    }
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
            // A layered window of its own, owned by the Nea window: it stands
            // over the views. In the window, as a child, the picture was under
            // any view on screen: the view left, held until the new page drew,
            // hid it, and the old page stayed up to 300 ms after the click
            // (recorded with heavy pages). Clicks go through it.
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("NeaLook"),
            None,
            WS_POPUP | WS_DISABLED,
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

/// Puts `px` up at (`x`, `y`) of `owner`'s client area, at most `height`
/// px high. The pixels go to the window before it shows: a
/// window shown first showed the pixels it had for one refresh. They are
/// not kept: Windows has them. `write` puts the first rows of a picture of
/// `size` in the memory it gets. Tells whether the picture is up.
fn show_layered(
    owner: HWND,
    hwnd: HWND,
    (x, y): (i32, i32),
    size: (u32, u32),
    height: i32,
    write: impl FnOnce(&mut [u8]) -> bool,
) -> bool {
    let (width, height) = (size.0 as i32, height.min(size.1 as i32));
    if width <= 0 || height <= 0 {
        return false;
    }
    let mut at = POINT { x, y };
    unsafe {
        let _ = ClientToScreen(owner, &mut at);
    }
    if !update_layered(hwnd, Some(&at), width, height, write) {
        return false;
    }
    unsafe {
        let _ =
            SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    new_round();
    PLACED.with(|p| p.set(Some((owner, x, y))));
    UP_AT.with(|u| u.set(Some(Instant::now())));
    true
}

/// Puts decoded pixels in the memory of the window (`show_layered`).
fn copy_rows(px: &image::Pixels, out: &mut [u8]) -> bool {
    px.data.get(..out.len()).map(|rows| out.copy_from_slice(rows)).is_some()
}

/// Gives the window new pixels of `width` × `height` (premultiplied BGRA,
/// written by `fill`), at `at` on the screen (`None`: where it is). Tells
/// whether it has them: `fill` can say that it has none.
fn update_layered(
    hwnd: HWND,
    at: Option<&POINT>,
    width: i32,
    height: i32,
    fill: impl FnOnce(&mut [u8]) -> bool,
) -> bool {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &rows(width, height), DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return false;
        };
        let len = (width * height * 4) as usize;
        if !fill(std::slice::from_raw_parts_mut(bits as *mut u8, len)) {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            return false;
        }
        let old = SelectObject(dc, bitmap.into());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE { cx: width, cy: height };
        let zero = POINT::default();
        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            at.map(|p| p as *const POINT),
            Some(&size),
            Some(dc),
            Some(&zero),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
    }
    true
}

/// Makes clear what is past the curve of each corner of a picture of
/// `width` × `height` (premultiplied BGRA): the corner windows under it
/// draw the ground and the ring there.
pub(super) fn round_corners(data: &mut [u8], width: i32, height: i32, radii: [i32; 4]) {
    use crate::corners::{Corner, coverage};
    let rect = RECT { left: 0, top: 0, right: width, bottom: height };
    for (corner, radius) in Corner::ALL.into_iter().zip(radii) {
        if radius <= 0 || radius > width || radius > height {
            continue;
        }
        let square = corner.square(rect, radius);
        for y in 0..radius {
            for x in 0..radius {
                let (ring, past) = coverage(corner, radius, x, y);
                let keep = (1.0 - ring - past).clamp(0.0, 1.0);
                if keep >= 1.0 {
                    continue;
                }
                let at = (((square.top + y) * width + square.left + x) * 4) as usize;
                for c in &mut data[at..at + 4] {
                    *c = (*c as f32 * keep).round() as u8;
                }
            }
        }
    }
}

/// Another picture, or none: what is known of the last one ends.
fn new_round() {
    ROUND.fetch_add(1, Ordering::Relaxed);
    EMPTY.store(false, Ordering::Relaxed);
    PROVED_AT.with(|p| p.set(None));
    SPOTS.with(|s| s.borrow_mut().clear());
    UNPROVED.with(|u| u.borrow_mut().clear());
    PARTNER.with(|p| p.set(None));
}

/// Takes the picture down.
fn hide() {
    new_round();
    let tab = TAB.with(|t| t.borrow_mut().take());
    if let (Some(tab), Some(at)) = (tab, UP_AT.with(|u| u.take())) {
        crate::diag::trace(|| format!("look tab={tab} down after {} ms", at.elapsed().as_millis()));
    }
    PLACED.with(|p| p.set(None));
    delete_launch_file();
    let Some(hwnd) = WINDOW.with(|w| *w.borrow()) else { return };
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
            // Windows keeps the last pixels of a layered window, also while
            // it is hidden: 4 bytes for each pixel, 8 MB for a picture of
            // 1492 x 1343. One clear pixel takes their place.
            update_layered(hwnd, None, 1, 1, |_| true);
        }
    }
}

/// The Nea window moved: the picture that is up goes with it.
pub(super) fn follow() {
    let (Some((owner, x, y)), Some(hwnd)) = (PLACED.with(|p| p.get()), WINDOW.with(|w| *w.borrow())) else {
        return;
    };
    let mut at = POINT { x, y };
    unsafe {
        let _ = ClientToScreen(owner, &mut at);
        let _ = SetWindowPos(hwnd, None, at.x, at.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// The torn tab's picture file goes: the picture is down, or the window ends.
fn delete_launch_file() {
    if let Some(file) = LAUNCH_FILE.with(|f| f.borrow_mut().take()) {
        let _ = std::fs::remove_file(file);
    }
}

/// The bytes of a picture file that another process wrote: nothing is read
/// from a file larger than `look::MAX_NAMED_BYTES`, or from one that is not
/// there.
fn read_capped(file: &std::path::Path) -> Option<Vec<u8>> {
    let len = std::fs::metadata(file).ok()?.len();
    if !look::within_cap(len) {
        crate::diag::trace(|| format!("look: a picture file of {len} bytes is over the cap and was not read"));
        return None;
    }
    std::fs::read(file).ok()
}

fn launch_up() -> bool {
    LAUNCH_FILE.with(|f| f.borrow().is_some())
}

/// The tab whose picture is up (for scripts too).
pub(super) fn shown_for() -> Option<u64> {
    TAB.with(|t| *t.borrow())
}

/// The tabs whose pages are under the picture: two for a pair.
fn covered() -> impl Iterator<Item = u64> {
    shown_for().into_iter().chain(PARTNER.with(|p| p.get()))
}

fn covers(id: u64) -> bool {
    covered().any(|tab| tab == id)
}

impl App {
    /// Whether a picture stands over a page that has not come yet.
    pub(super) fn look_is_up(&self) -> bool {
        shown_for().is_some()
    }

    /// Whether the page on screen has its view and waits under its picture.
    pub(super) fn page_waits_under_look(&self) -> bool {
        shown_for().is_some_and(|id| {
            self.tabs.active == Some(id) && matches!(self.tabs.get(id).map(|t| &t.live), Some(Live::Ready(_)))
        })
    }

    /// Before the view of `id` is shown: its picture, when the view has
    /// nothing to draw. Call `look_wait` after the view is shown.
    ///
    /// The picture of a tab that the person only went through stays up until
    /// the new one takes its place in the same window. Taken down first, it
    /// uncovered the page left for the time of the decode: with Ctrl+Tab
    /// again and again, that page flashed between two pictures (recorded).
    pub(super) fn show_look(&mut self, id: u64) {
        // A click in the other page of a pair that has not come yet: the
        // picture is of both, and stays.
        if let Some(before) = shown_for().filter(|before| *before != id && covers(id) && self.on_screen(*before)) {
            TAB.with(|t| *t.borrow_mut() = Some(id));
            PARTNER.with(|p| p.set(Some(before)));
            return;
        }
        if !self.put_look(id) {
            // Back at once to a page that did not go yet: it is under the
            // page left in between, which may have drawn nothing. Uncovered,
            // that one showed the empty ground (recorded).
            if let Some(web) = self.still_on_screen(id) {
                web.bring_to_front();
            }
            hide();
        }
    }

    /// The view of `id`, when it did not leave the screen since it drew: it
    /// waits there for its picture, under another view.
    fn still_on_screen(&self, id: u64) -> Option<&crate::web::WebTab> {
        match self.tabs.get(id).map(|t| &t.live) {
            Some(Live::Ready(web)) if web.is_shown() && web.drawn && web.presented => Some(web),
            _ => None,
        }
    }

    /// Whether the view of `id` has nothing to draw at first, and is or will
    /// be made (`true` in the second place).
    fn cold(&self, id: u64) -> (bool, bool) {
        // A suspended view also has nothing to draw until the engine wakes it,
        // and a tab with no view has to make one: going back to either showed
        // the empty ground for 2.8 s (recorded).
        match self.tabs.get(id).map(|t| &t.live) {
            Some(Live::Ready(web)) => {
                let cold = !web.drawn
                    || web.suspended
                    || web.is_engine_suspended()
                    // Any hidden view: the engine drops its frame at the
                    // hide. Two Notion pages, each left for under a second,
                    // took 270 to 860 ms to come back (traced in real use),
                    // with the page left on screen until then.
                    || web.hidden_at.is_some();
                (cold, false)
            }
            Some(Live::Asleep | Live::Creating) => (true, true),
            None => (false, false),
        }
    }

    /// Puts the picture of `id` up, in the place of one that is up. Tells
    /// whether it did. A pair has the pictures of its two pages in one
    /// window, so they come and go together: with no picture, the page left
    /// stood over the pair for 260 ms, until a capture of it (traced).
    fn put_look(&mut self, id: u64) -> bool {
        let panes = self.shown_panes();
        if !panes.iter().any(|(pane, _)| *pane == id) {
            return false;
        }
        let mut making = false;
        let mut files = Vec::new();
        for (tab, _) in &panes {
            let Some(tab) = self.tabs.get(*tab) else { return false };
            // A private tab has no picture, and nothing of it is traced.
            if tab.private {
                return false;
            }
            let (cold, made) = self.cold(tab.id);
            making |= made;
            crate::diag::trace(|| format!("look tab={} cold={cold} url={}", tab.id, tab.url));
            if !cold || !look::wanted(&tab.url) {
                return false;
            }
            crate::diag::trace(|| format!("look tab={} file={}", tab.id, look::key(&tab.url)));
            files.push(look::path(&crate::storage::data_dir().join(look::DIR), &tab.url));
        }
        let Some(hwnd) = window(self.hwnd) else { return false };
        let shown = match (panes.as_slice(), files.as_slice()) {
            ([(_, pane)], [file]) => self.put_one(hwnd, id, *pane, file),
            (panes, files) => self.put_pair(hwnd, panes, files),
        };
        let Some((size, spots)) = shown else { return false };
        crate::diag::trace(|| {
            format!("look tab={id} clear pixels={}", spots.iter().map(|(_, s)| s.list.len()).sum::<usize>())
        });
        SPOTS.with(|s| *s.borrow_mut() = spots);
        UNPROVED.with(|u| *u.borrow_mut() = panes.iter().map(|(tab, _)| *tab).collect());
        PARTNER.with(|p| p.set(panes.iter().map(|(tab, _)| *tab).find(|tab| *tab != id)));
        if let Some(before) = TAB.with(|t| t.borrow_mut().replace(id)) {
            crate::diag::trace(|| format!("look tab={before} replaced"));
        }
        delete_launch_file();
        crate::diag::trace(|| format!("look tab={id} up {}x{}", size.0, size.1));
        unsafe {
            // A view being made loads its page first: as long as a torn tab's.
            let hold = if making { LAUNCH_HOLD_MS } else { look::HOLD.as_millis() as u32 };
            SetTimer(Some(self.hwnd), TIMER_LOOK, hold, Some(on_timer));
        }
        true
    }

    /// Shows the picture in `file` at `pane`. Gives its size and its spots.
    fn put_one(&self, hwnd: HWND, id: u64, pane: RECT, file: &std::path::Path) -> Option<Shown> {
        let width = (pane.right - pane.left).max(0) as u32;
        let prepared = take_prepared(file, width);
        crate::diag::trace(|| format!("look tab={id} prepared={}", prepared.is_some()));
        drop_prepared();
        // The picture fits the width; it never stands past the page.
        let (at, height, radii) = ((pane.left, pane.top), pane.bottom - pane.top, self.pane_radii(pane));
        let mut found = None;
        let mut finish = |out: &mut [u8], (width, rows): (u32, u32)| {
            found = spotted(out, width as usize);
            round_corners(out, width as i32, height.min(rows as i32), radii);
            true
        };
        let (size, up) = if let Some(px) = &prepared {
            let size = (px.width, px.height);
            (size, show_layered(self.hwnd, hwnd, at, size, height, |out| copy_rows(px, out) && finish(out, size)))
        } else {
            // Not prepared (a key, a quick click): the person waits for the
            // decode, so it goes straight into the memory of the window.
            let bytes = std::fs::read(file).ok()?;
            let picture = image::open_fit(&bytes, width)?;
            let size = (picture.width, picture.height);
            (size, show_layered(self.hwnd, hwnd, at, size, height, |out| picture.write(out) && finish(out, size)))
        };
        up.then(|| (size, found.map(|s| (POINT::default(), s)).into_iter().collect()))
    }

    /// Shows the pictures in `files`, each at its pane, in one window. The
    /// two are decoded at the same time.
    fn put_pair(&self, hwnd: HWND, panes: &[(u64, RECT)], files: &[PathBuf]) -> Option<Shown> {
        drop_prepared();
        let left = panes.iter().map(|(_, r)| r.left).min()?;
        let top = panes.iter().map(|(_, r)| r.top).min()?;
        let width = panes.iter().map(|(_, r)| r.right).max()? - left;
        let height = panes.iter().map(|(_, r)| r.bottom).max()? - top;
        let read = |pane: &RECT, file: &PathBuf| {
            let bytes = std::fs::read(file).ok()?;
            image::decode_fit(&bytes, (pane.right - pane.left).max(0) as u32)
        };
        let pictures: Vec<image::Pixels> = std::thread::scope(|scope| {
            let mut pairs = panes.iter().zip(files);
            let first = pairs.next();
            let others: Vec<_> = pairs
                .map(|((_, pane), file)| {
                    scope.spawn(move || {
                        let _com = unsafe {
                            windows::Win32::System::Com::CoInitializeEx(
                                None,
                                windows::Win32::System::Com::COINIT_MULTITHREADED,
                            )
                        };
                        read(pane, file)
                    })
                })
                .collect();
            let first = first.and_then(|((_, pane), file)| read(pane, file));
            std::iter::once(first).chain(others.into_iter().map(|t| t.join().ok().flatten())).collect::<Option<_>>()
        })?;
        let mut spots = Vec::new();
        let crate::design::Rgb(r, g, b) = self.palette.chrome;
        let up = show_layered(self.hwnd, hwnd, (left, top), (width as u32, height as u32), height, |out| {
            // The ground between the two pages; the page left is under it.
            for px in out.chunks_exact_mut(4) {
                px.copy_from_slice(&[b, g, r, 255]);
            }
            for ((_, pane), mut px) in panes.iter().zip(pictures) {
                let (w, h) = (px.width as usize, (px.height as i32).min(pane.bottom - pane.top) as usize);
                px.data.truncate(w * h * 4);
                let at = POINT { x: pane.left - left, y: pane.top - top };
                spots.extend(spotted(&mut px.data, w).map(|s| (at, s)));
                round_corners(&mut px.data, w as i32, h as i32, self.pane_radii(*pane));
                for (y, row) in px.data.chunks_exact(w * 4).enumerate() {
                    let start = ((at.y as usize + y) * width as usize + at.x as usize) * 4;
                    if let Some(out) = out.get_mut(start..start + row.len()) {
                        out.copy_from_slice(row);
                    }
                }
            }
            true
        });
        // One page that the screen cannot tell: a capture says when both came.
        if spots.len() < panes.len() {
            spots.clear();
        }
        up.then_some(((width as u32, height as u32), spots))
    }

    /// The pointer rests on the tab `id`, which is not on screen: its picture
    /// is decoded on another thread, so a click shows it at once
    /// (`show_look`). Only for a tab whose view would show nothing at first.
    pub(super) fn prepare_look(&self, id: u64) {
        let Some(tab) = self.tabs.get(id) else { return };
        let warm = matches!(&tab.live, Live::Ready(web) if web.is_shown() && web.drawn && web.hidden_at.is_none());
        if tab.private || warm || !look::wanted(&tab.url) {
            return;
        }
        let pane = self.layout.content.win();
        let width = (pane.right - pane.left).max(0) as u32;
        let file = look::path(&crate::storage::data_dir().join(look::DIR), &tab.url);
        match PREPARED_FOR.lock() {
            Ok(mut f) if f.as_ref() != Some(&file) => *f = Some(file.clone()),
            _ => return,
        }
        let _ = std::thread::Builder::new().name("look".into()).spawn(move || {
            let _com = unsafe {
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED)
            };
            let Some(px) = std::fs::read(&file).ok().and_then(|bytes| image::decode_fit(&bytes, width)) else { return };
            // Asked for something else meanwhile: nothing is kept.
            if PREPARED_FOR.lock().is_ok_and(|f| f.as_ref() == Some(&file))
                && let Ok(mut slot) = PREPARED.lock()
            {
                *slot = Some((file, width, px));
            }
        });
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
        for tab in covered().collect::<Vec<_>>() {
            match self.tabs.get(tab).map(|t| &t.live) {
                Some(Live::Ready(web)) => web.after_frame(tab),
                // `look_new_view` asks when the view is made.
                Some(Live::Asleep | Live::Creating) => {}
                None => hide(),
            }
        }
    }

    /// A page on screen loaded: one picture of it a moment later. The one
    /// taken as the load ends is often empty (the page did not paint yet),
    /// and a tab that is left because a new one opens gives none: coming
    /// back to it showed the empty ground until it drew, 3.4 s when its view
    /// was gone (recorded).
    pub(super) fn save_look_soon(&self) {
        SAVED_AGAIN.with(|s| s.set(true));
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LOOK_SAVE, SAVE_AFTER_MS, Some(on_save_timer));
        }
    }

    /// Asks for the first frame of a page on screen, when nothing knows yet
    /// that it drew (`WebTab::presented`): without it, `leave_view` takes no
    /// picture. Only a page with a picture over it was asked before, so a new
    /// tab, or the next tab after a close, was left with no picture of it.
    /// Not while it loads: its empty first page is no frame of it.
    pub(super) fn ask_first_frame(&self, id: u64) {
        if let Some(tab) = self.tabs.get(id)
            && !tab.loading
            && let Live::Ready(web) = &tab.live
            && web.shown_at().is_some()
            && !web.presented
            && !crate::web::never_loaded(&web.source(), &tab.url)
        {
            web.after_frame(id);
        }
    }

    /// The view of `id` was just made: a picture up for it goes back over
    /// the new view, until the page draws.
    pub(super) fn look_new_view(&self, id: u64) {
        if !covers(id) || launch_up() {
            return;
        }
        self.look_raise();
        if let Some(Live::Ready(web)) = self.tabs.get(id).map(|t| &t.live) {
            web.after_frame(id);
        }
    }

    /// The tab `id` is left: its picture is taken now, as the person last
    /// saw it. A picture from the first seconds on screen is wrong after a
    /// scroll, and the page then moves when it replaces the picture. The
    /// view stays visible until the engine has the picture
    /// (`Event::Captured`): a hidden view gives an empty one.
    ///
    /// It stays over the new page until that page has drawn
    /// (`cover_incoming`), as Chrome keeps the old tab until the new one has
    /// a frame. A view hidden a moment ago showed, for its first two frames
    /// on screen, a frame of another page of the same site: going quickly
    /// from a dark page to a Notion page, a third Notion page, never
    /// selected, flashed for 33 ms (seen in a recording).
    pub(super) fn leave_view(&mut self, id: u64) {
        let drawn = matches!(self.tabs.get(id).map(|t| &t.live), Some(Live::Ready(web)) if web.drawn && web.presented);
        // A view that did not draw yet would put an empty page over the picture.
        // `presented` too: left 45 ms after it came back, a view had no frame
        // yet, and held on top it showed the empty ground over the new page
        // for up to 200 ms (recorded while switching fast).
        if !drawn || !self.capture_thumb(id, true) {
            crate::diag::trace(|| format!("no hold tab={id} drawn={drawn}"));
            return;
        }
        // Under the new page, which may be an older view: Windows draws the
        // views in the order the engine made them.
        let known: Vec<isize> = self
            .tabs
            .all()
            .filter_map(|t| match &t.live {
                Live::Ready(web) => web.window,
                _ => None,
            })
            .collect();
        let parent = self.hwnd;
        let covers = self.tabs.active.is_none_or(|next| self.still_on_screen(next).is_none());
        if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) {
            web.held = true;
            if web.window.is_none()
                && let Some(at) = web.shown_at()
            {
                web.window = crate::web::view_window(parent, at, &known);
            }
            if covers {
                web.bring_to_front();
            }
            let known = web.window.is_some();
            crate::diag::trace(|| format!("hold tab={id} window={known}"));
        }
        // The picture of the new tab is up already (`select` shows it
        // before the views change).
        let held = if shown_for().is_some() { HELD_MS } else { HELD_BARE_MS };
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LOOK_HELD, held, Some(on_held_timer));
        }
    }

    /// Whether nothing would show when `id` comes back. A page that is left
    /// because a new tab opens is hidden at once, with no picture; one that
    /// has none at all waits for its first, one or two frames. Without it,
    /// the return showed the empty ground for 300 ms (recorded).
    pub(super) fn has_no_look(&self, id: u64) -> bool {
        self.tabs.get(id).is_some_and(|tab| {
            !tab.private
                && crate::look::wanted(&tab.url)
                && matches!(&tab.live, Live::Ready(web) if !web.held)
                && !crate::look::path(&crate::storage::data_dir().join(crate::look::DIR), &tab.url).exists()
        })
    }

    /// Before the tab `id` is shown: a view held there a moment ago is the
    /// page on screen now, not a view left.
    pub(super) fn unhold(&mut self, id: u64) {
        if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) {
            web.held = false;
        }
        CAPTURED.with(|c| c.borrow_mut().retain(|&t| t != id));
    }

    /// After the tab `id` is shown: the views held over it stay there until
    /// its page has drawn (`Event::Drawn`), and at the latest `HELD_MS`.
    pub(super) fn cover_incoming(&mut self, id: u64) {
        let shown = matches!(self.tabs.get(id).map(|t| &t.live), Some(Live::Ready(web)) if web.is_shown());
        let held: Vec<u64> =
            self.tabs.all().filter(|t| matches!(&t.live, Live::Ready(web) if web.held)).map(|t| t.id).collect();
        if !shown || held.is_empty() {
            INCOMING.with(|i| i.set(None));
            return;
        }
        // The picture of the new tab is over all the views, and the wheel and
        // clicks go through it to the view under it. That must be the new
        // page: a view left stays only for its own picture. Over the new page,
        // it took the wheel until the new page drew: 42 to 234 ms after the
        // change, median 88 ms, and 300 ms in 7 of 82 changes (traced in
        // real use).
        // The same for a page that never left the screen: the view left stood
        // over it for 290 to 320 ms, until a capture (traced).
        if shown_for() == Some(id) || self.still_on_screen(id).is_some() {
            INCOMING.with(|i| i.set(None));
            for tab in &held {
                if let Some(Live::Ready(web)) = self.tabs.get(*tab).map(|t| &t.live) {
                    web.send_to_back();
                }
            }
            crate::diag::trace(|| format!("held views under tab={id} at once"));
            return;
        }
        INCOMING.with(|i| i.set(Some(id)));
        TELLS.with(|t| t.set(false));
        INCOMING_AT.with(|i| i.set(Some(Instant::now())));
        // Showing the new view does not raise it, but the held ones go over
        // it again in case it did; the picture and the corners stay on top.
        for tab in &held {
            if let Some(Live::Ready(web)) = self.tabs.get(*tab).map(|t| &t.live) {
                web.bring_to_front();
            }
        }
        self.look_raise();
        self.place_corners();
        let mut starts = false;
        if let Some(Live::Ready(web)) = self.tabs.get(id).map(|t| &t.live) {
            web.after_frame(id);
            starts = !web.waits_for_first_page();
        }
        // Its document came before the tab was shown: a view made ahead.
        if starts {
            self.incoming_starts(id);
        }
    }

    /// `Event::Drawn` of the page just shown: its frame is on screen a moment later.
    fn incoming_drawn(&self, id: u64) {
        if INCOMING.with(|i| i.get()) != Some(id) {
            return;
        }
        // With no picture over it, the view left goes under the new page
        // when a capture shows that page. Its two animation frames do not
        // prove it: a heavy page showed the empty ground for 200 ms after
        // them (recorded).
        if shown_for() != Some(id) {
            // With no document there is nothing to capture: `incoming_starts`
            // follows. A page that tells is not captured before its time.
            let waits =
                matches!(self.tabs.get(id).map(|t| &t.live), Some(Live::Ready(web)) if web.waits_for_first_page());
            if !waits && !TELLS.with(|t| t.get()) {
                self.prove_incoming(id);
            }
            return;
        }
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_INCOMING, AFTER_INCOMING_MS, Some(on_incoming_timer));
        }
    }

    /// `Event::PageStarts`: the new page is asked to tell when it painted.
    pub(super) fn incoming_starts(&self, id: u64) {
        if INCOMING.with(|i| i.get()) != Some(id) || shown_for() == Some(id) {
            return;
        }
        if let Some(Live::Ready(web)) = self.tabs.get(id).map(|t| &t.live) {
            TELLS.with(|t| t.set(true));
            web.after_paint(id);
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    TIMER_INCOMING_PROOF,
                    PROOF_OF_A_PAGE_THAT_TELLS_MS,
                    Some(on_incoming_proof_timer),
                );
            }
        }
    }

    /// `Event::Painted`: the new page is on screen a moment later.
    /// One that painted before it was asked, out of sight, is captured.
    pub(super) fn incoming_painted(&self, id: u64, now: bool) {
        if INCOMING.with(|i| i.get()) != Some(id) {
            return;
        }
        crate::diag::trace(|| format!("incoming tab={id} painted now={now}"));
        if !now {
            TELLS.with(|t| t.set(false));
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_INCOMING_PROOF);
            }
            self.prove_incoming(id);
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_INCOMING_PROOF);
            SetTimer(Some(self.hwnd), TIMER_INCOMING, AFTER_INCOMING_MS, Some(on_incoming_timer));
        }
    }

    /// Captures the new page, which has no picture over it; `look_proof`
    /// tells what the capture showed. `HELD_BARE_MS` still lets the held
    /// views go if no capture ever shows the page.
    fn prove_incoming(&self, id: u64) {
        let started = match self.tabs.get(id).map(|t| &t.live) {
            Some(Live::Ready(web)) => web.capture_proof(id),
            _ => false,
        };
        if !started {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_INCOMING, AFTER_INCOMING_MS, Some(on_incoming_timer));
            }
        }
    }

    /// The new page is on screen: the held views go under it, and those whose
    /// picture already came go.
    fn incoming_on_screen(&mut self) {
        let Some(id) = INCOMING.with(|i| i.take()) else { return };
        if let Some(at) = INCOMING_AT.with(|i| i.take()) {
            crate::diag::trace(|| format!("held views under tab={id} after {} ms", at.elapsed().as_millis()));
        }
        for tab in self.tabs.all() {
            if let Live::Ready(web) = &tab.live
                && web.held
            {
                web.send_to_back();
            }
        }
        for id in CAPTURED.with(|c| std::mem::take(&mut *c.borrow_mut())) {
            self.release_views(Some(id));
        }
    }

    /// `Event::Captured`: a view held for its picture can go, once the new
    /// page has drawn.
    pub(super) fn view_captured(&mut self, id: u64) {
        if INCOMING.with(|i| i.get()).is_some() {
            CAPTURED.with(|c| c.borrow_mut().push(id));
            return;
        }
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

    /// `Event::Drawn`: the page ran its frames; a capture tells whether
    /// they are on screen.
    pub(super) fn look_drawn(&mut self, id: u64) {
        crate::diag::trace(|| format!("frames tab={id}: the page ran two, the screen may not have them"));
        if let Some(Live::Ready(web)) = self.tabs.get_mut(id).map(|t| &mut t.live) {
            web.frame_asked.set(false);
            web.presented |= web.shown_at().is_some();
        }
        self.incoming_drawn(id);
        if covers(id) {
            if SPOTS.with(|s| s.borrow().is_empty()) {
                self.prove_look(id);
                return;
            }
            watch_screen(self.hwnd);
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_LOOK_PROOF, PROOF_AFTER_MS, Some(on_proof_timer));
            }
        }
    }

    /// Captures the view under the picture; `Event::LookProof` tells what
    /// it showed. `look::HOLD` still takes the picture down if no capture
    /// ever shows the page.
    pub(super) fn prove_look(&self, id: u64) {
        let started = match self.tabs.get(id).map(|t| &t.live) {
            Some(Live::Ready(web)) => web.capture_proof(id),
            _ => false,
        };
        if !started {
            self.look_proof(id, false);
        }
    }

    /// `Event::LookProof`: the picture goes, or the page is captured again.
    pub(super) fn look_proof(&self, id: u64, shown: bool) {
        if !covers(id) {
            if INCOMING.with(|i| i.get()) == Some(id) {
                crate::diag::trace(|| format!("incoming tab={id} proof={shown}"));
                unsafe {
                    if shown {
                        SetTimer(Some(self.hwnd), TIMER_INCOMING, AFTER_PROOF_MS, Some(on_incoming_timer));
                    } else {
                        let again =
                            if TELLS.with(|t| t.get()) { PROOF_OF_A_PAGE_THAT_TELLS_MS } else { PROOF_AGAIN_MS };
                        SetTimer(Some(self.hwnd), TIMER_INCOMING_PROOF, again, Some(on_incoming_proof_timer));
                    }
                }
            }
            return;
        }
        crate::diag::trace(|| format!("look tab={id} proof={shown}"));
        if shown {
            UNPROVED.with(|u| u.borrow_mut().retain(|tab| *tab != id));
        }
        let all = UNPROVED.with(|u| u.borrow().is_empty());
        unsafe {
            if shown && !all {
                // The other page of the pair is still to come.
            } else if shown {
                PROVED_AT.with(|p| p.set(Some(Instant::now())));
                SetTimer(Some(self.hwnd), TIMER_LOOK, AFTER_PROOF_MS, Some(on_timer));
            } else {
                SetTimer(Some(self.hwnd), TIMER_LOOK_PROOF, PROOF_AGAIN_MS, Some(on_proof_timer));
            }
        }
    }

    /// The picture of the page that a torn tab had, over the page that loads.
    /// The file (`--look`) is in the profile's `looks` folder; it is deleted
    /// when the picture goes. Called once the window is laid out, before it
    /// shows; it tells `arrival_look_done` in every case.
    pub(super) fn show_launch_look(&mut self) {
        let Some(name) = self.torn.look.clone() else {
            self.arrival_look_done();
            return;
        };
        self.use_look_file(&name);
        self.arrival_look_done();
    }

    /// A tab docked in this window (`dock_ui`): its picture, from the file the
    /// other window wrote, stands over its page until the page paints, as for
    /// a window that a tear opened. The file is this window's from now on: it
    /// is deleted on every path (a private tab has no picture: the file goes
    /// at once).
    pub(super) fn show_dock_look(&mut self, name: &str, private: bool) {
        if private {
            let _ = std::fs::remove_file(crate::storage::data_dir().join(look::DIR).join(name));
            return;
        }
        self.use_look_file(name);
    }

    /// Puts the picture in `name` (a file of the looks folder, already
    /// checked) over the active tab's page, and keeps the file until the
    /// picture goes. Without a place for it the file goes now.
    fn use_look_file(&mut self, name: &str) {
        let file = crate::storage::data_dir().join(look::DIR).join(name);
        // A picture that is still up goes first, with its file.
        hide();
        if self.place_launch_look(&file) {
            LAUNCH_FILE.with(|f| *f.borrow_mut() = Some(file));
            crate::diag::trace(|| "look: the picture of the torn tab is up".to_string());
        } else {
            let _ = std::fs::remove_file(&file);
            crate::diag::trace(|| "look: the picture of the torn tab was not used".to_string());
        }
    }

    /// Shows the picture in `file` over the page area. The area is the
    /// active tab's pane; a window that waits for its tab (a tear) has none
    /// yet, and the picture stands over the whole page area, with no tab
    /// (`adopt_launch_look` gives it one).
    fn place_launch_look(&self, file: &std::path::Path) -> bool {
        let (id, pane) = match self.tabs.active {
            Some(id) => {
                let panes = self.shown_panes();
                let [(pane_id, pane)] = panes.as_slice() else { return false };
                if *pane_id != id {
                    return false;
                }
                (Some(id), *pane)
            }
            None if self.torn.expects_tab() => (None, self.layout.content.win()),
            None => return false,
        };
        // A window that a tab docks in can have a page of another size than
        // the one the picture was made at: the picture fills the pane's width.
        let width = (pane.right - pane.left).max(0) as u32;
        let Some(px) = read_capped(file).and_then(|bytes| image::decode_to_width(&bytes, width)) else {
            return false;
        };
        let Some(hwnd) = window(self.hwnd) else { return false };
        TAB.with(|t| *t.borrow_mut() = id);
        let (at, size) = ((pane.left, pane.top), (px.width, px.height));
        let (height, radii) = (pane.bottom - pane.top, self.pane_radii(pane));
        show_layered(self.hwnd, hwnd, at, size, height, |out| {
            let written = copy_rows(&px, out);
            round_corners(out, size.0 as i32, height.min(size.1 as i32), radii);
            written
        });
        UNPROVED.with(|u| *u.borrow_mut() = id.into_iter().collect());
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LOOK, LAUNCH_HOLD_MS, Some(on_timer));
        }
        true
    }

    /// The tab of a torn window came: the picture that stood over the empty
    /// page area is now its tab's, and goes after the page's first frame.
    pub(super) fn adopt_launch_look(&self, id: u64) {
        if launch_up() && shown_for().is_none() {
            TAB.with(|t| *t.borrow_mut() = Some(id));
            UNPROVED.with(|u| *u.borrow_mut() = vec![id]);
        }
    }

    /// A page loaded: when it is the torn tab's, the picture goes after the
    /// page's first frame.
    pub(super) fn launch_look_navigated(&self, id: u64) {
        if !launch_up() || shown_for() != Some(id) {
            return;
        }
        if let Some(Live::Ready(web)) = self.tabs.get(id).map(|t| &t.live) {
            web.after_frame(id);
        }
    }

    /// A new view stands over its siblings: the picture goes back on top of
    /// it (and the round corners over the picture).
    pub(super) fn launch_look_raise(&mut self) {
        if !launch_up() {
            return;
        }
        if let Some(hwnd) = WINDOW.with(|w| *w.borrow()) {
            unsafe {
                let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        self.place_corners();
    }

    /// The picture that is up goes back over the views. A view that wakes
    /// from a park can come over it, and then its first frame (a frame of
    /// another page, seen in a recording) showed for one refresh.
    pub(super) fn look_raise(&self) {
        if shown_for().is_none() {
            return;
        }
        if let Some(hwnd) = WINDOW.with(|w| *w.borrow()) {
            unsafe {
                let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    /// The window ends: the file of a picture that is still up goes.
    pub(super) fn drop_launch_look_file(&self) {
        delete_launch_file();
    }

    /// The tab was left, closed or moved: its picture goes at once.
    pub(super) fn drop_look(&self) {
        // The picture of a torn tab is for the page that has not drawn yet:
        // a layout (the window is sized) does not take it down, but it does
        // when the page it covers is not the one on screen (its tab closed).
        let strayed = launch_up() && shown_for() != self.tabs.active;
        if shown_for().is_some() && (!launch_up() || strayed) {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_LOOK);
            }
            hide();
        }
    }
}
