//! The pop-up of an extension (`action.default_popup`), as the bubble of
//! Chrome: a small window under the button of the extension, with a view
//! of the engine in it. The view is not a tab of Nea, so the page under
//! the bubble stays the active tab (docs/extensions.md).
//!
//! The window and the view are made at the click and destroyed at the
//! close: nothing stays alive or warm between two pop-ups.
//!
//! The engine callbacks and the window procedure only queue an `Event`
//! (as `web`): the app calls back into this file.

use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH, HDC,
            MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, WHITE_BRUSH,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{SetActiveWindow, VK_ESCAPE},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Interface, PWSTR, Result, w},
};

use crate::{
    design::{Palette, dwm},
    web::{self, NewWindowRequest},
};

/// The smallest and the largest pop-up, in CSS pixels: those of Chrome.
pub const MIN_SIZE: (i32, i32) = (25, 25);
pub const MAX_SIZE: (i32, i32) = (800, 600);
/// The ring around the view, in device pixels.
const RING: i32 = 1;
/// From the button to the bubble, at 100 %.
const GAP: f32 = 6.0;
/// A click on the button of the open pop-up first takes the front from the
/// bubble (which closes it), then reaches the button: within this time,
/// that click is the second one and opens nothing.
const SECOND_CLICK: Duration = Duration::from_millis(400);

/// Why the bubble closes, as the trace tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Escape,
    /// The page called `window.close()`.
    PageClosed,
    /// Another window took the front: a click outside.
    LostFront,
    /// The process of the page ended.
    Failed,
    /// Alt+F4 on the bubble.
    WindowClosed,
}

/// What the bubble tells the app. Each one carries the number of the
/// bubble it is about: one of a bubble that closed since is dropped.
pub enum Event {
    Ready(u64, Result<ICoreWebView2Controller>),
    /// The size of the document, in CSS pixels.
    Size(u64, i32, i32),
    /// The page is in (`NavigationCompleted`).
    Loaded(u64),
    Close(u64, Why),
    /// The window of the bubble got the keyboard: its page takes it.
    Front(u64),
    /// The page asked for a new window: its address and the held request.
    NewWindow(u64, String, NewWindowRequest),
    /// A message of the page that is not its size: the address of the
    /// page and the message (the shim of the extension tells Nea what its
    /// button shows and what failed).
    Message(u64, String, String),
}

/// Runs in the page of the bubble before its own scripts. It gives the
/// shim what Nea knows of the tab under the bubble (`extension_shim.js`),
/// and tells Nea the size of the document.
///
/// Chrome sizes the pop-up to the smallest width of the document and the
/// height the document has at that width. Here the root element gets that
/// width (`min-content`, a rule that any rule of the page replaces), and
/// its box is the size. A document larger than the largest pop-up scrolls;
/// a smaller one must show no scroll bar while the bubble follows it.
const PAGE_SCRIPT: &str = r#"(() => {
  if (window.top !== window) return;
  try {
    Object.defineProperty(globalThis, '__neaPopup', { value: Object.freeze(/*HINT*/) });
  } catch {}
  const MAX_W = /*MAX_W*/, MAX_H = /*MAX_H*/;
  const sheet = new CSSStyleSheet();
  let bars = null;
  const setBars = (on) => {
    if (on === bars) return;
    bars = on;
    try {
      sheet.replaceSync(':where(html) { width: min-content; }' + (on ? '' : ' html { scrollbar-width: none; }'));
    } catch {}
  };
  setBars(false);
  try {
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  } catch {}
  let last = '';
  const measure = () => {
    const root = document.documentElement;
    if (!root || document.readyState === 'loading') return;
    const box = root.getBoundingClientRect();
    let w = Math.ceil(box.width);
    let h = Math.ceil(box.height);
    if (root.scrollWidth > root.clientWidth) w = Math.max(w, root.scrollWidth);
    if (root.scrollHeight > root.clientHeight) h = Math.max(h, root.scrollHeight);
    setBars(w > MAX_W || h > MAX_H);
    const now = w + 'x' + h;
    if (now === last) return;
    last = now;
    try {
      window.chrome.webview.postMessage({ nea: 'popup-size', w, h });
    } catch {}
  };
  globalThis.__neaPopupMeasure = () => {
    last = '';
    measure();
  };
  const start = () => {
    const watch = new ResizeObserver(measure);
    watch.observe(document.documentElement);
    if (document.body) watch.observe(document.body);
    measure();
  };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', start, { once: true });
  else start();
  addEventListener('load', measure);
})();"#;

/// The script of the page with what Nea knows of the tab under the bubble:
/// its engine tab id when an extension told it, its address and its title.
pub fn page_script(tab: Option<i64>, url: &str, title: &str) -> String {
    let hint = json!({ "tab": tab, "url": url, "title": title }).to_string();
    crate::inject::fill(
        PAGE_SCRIPT,
        &[("MAX_W", &MAX_SIZE.0.to_string()), ("MAX_H", &MAX_SIZE.1.to_string()), ("HINT", &hint)],
    )
}

/// The longest message of the page that is passed on (an icon of 64
/// pixels as text is 22 KB).
const MAX_MESSAGE_BYTES: usize = 128 * 1024;

/// The size message of the page script, in CSS pixels; None for any other
/// message.
pub fn parse_size(json: &str) -> Option<(i32, i32)> {
    let value: Value = serde_json::from_str(json).ok()?;
    if value.get("nea")?.as_str()? != "popup-size" {
        return None;
    }
    let side = |name: &str| value.get(name)?.as_f64().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100_000.0) as i32);
    Some((side("w")?, side("h")?))
}

/// The size of the pop-up for a document of `size`, as Chrome limits it.
pub fn clamp_size(size: (i32, i32)) -> (i32, i32) {
    (size.0.clamp(MIN_SIZE.0, MAX_SIZE.0), size.1.clamp(MIN_SIZE.1, MAX_SIZE.1))
}

/// CSS pixels as device pixels at `scale`, never less than a whole pixel
/// of content cut off.
pub fn device(css: i32, scale: f64) -> i32 {
    (css as f64 * scale.max(0.25)).ceil() as i32
}

/// The top-left corner of a bubble of `size` for the button at `button`
/// (screen pixels). Under the button with their right edges in line, over
/// it when there is no room below. `beside` (the button at the foot of the
/// tab column): from the right edge of the button, upwards. Always inside
/// `work`.
pub fn place(button: RECT, size: (i32, i32), work: RECT, gap: i32, beside: bool) -> (i32, i32) {
    let (w, h) = size;
    let (x, y) = if beside {
        (button.right + gap, button.bottom - h)
    } else {
        let below = button.bottom + gap;
        let over = button.top - gap - h;
        (button.right - w, if below + h <= work.bottom || over < work.top { below } else { over })
    };
    (x.min(work.right - w).max(work.left), y.min(work.bottom - h).max(work.top))
}

/// Whether a click on the button of pop-up `key` at `now` is the second
/// click, which only closes: its bubble is open, or lost the front to
/// that same click (`lost`: the pop-up that last lost the front, and when).
pub fn is_second_click(open: Option<usize>, lost: Option<(usize, Instant)>, key: usize, now: Instant) -> bool {
    open == Some(key) || lost.is_some_and(|(k, at)| k == key && now.saturating_duration_since(at) < SECOND_CLICK)
}

struct Open {
    serial: u64,
    hwnd: HWND,
    view: Option<(ICoreWebView2Controller, ICoreWebView2)>,
    url: String,
    script: String,
    /// The button, in screen pixels.
    button: RECT,
    beside: bool,
    /// The document, in CSS pixels, once the page told it.
    size: Option<(i32, i32)>,
    /// Device pixels for each CSS pixel of the view.
    scale: f64,
    shown: bool,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// What the window procedure may read while `OPEN` is in use: the
    /// number of the open bubble (0: none), its window, the extension it
    /// belongs to and the tab under it.
    static SERIAL: Cell<u64> = const { Cell::new(0) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static KEY: Cell<Option<usize>> = const { Cell::new(None) };
    static TAB: Cell<Option<u64>> = const { Cell::new(None) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static LOST: Cell<Option<(usize, Instant)>> = const { Cell::new(None) };
    /// The ring's colour (a COLORREF).
    static RING_COLOR: Cell<u32> = const { Cell::new(0) };
}

/// What the app asks for to open a bubble.
pub struct Request<'a> {
    pub owner: HWND,
    pub env: &'a ICoreWebView2Environment,
    /// The extension, by its place in the list.
    pub key: usize,
    /// The tab of Nea under the bubble.
    pub tab: Option<u64>,
    pub url: &'a str,
    /// `page_script` for that tab.
    pub script: String,
    /// The button of the extension, in screen pixels.
    pub button: RECT,
    pub beside: bool,
    pub palette: &'a Palette,
}

pub fn is_open() -> bool {
    SERIAL.get() != 0
}

/// The number of the open bubble.
pub fn serial() -> Option<u64> {
    Some(SERIAL.get()).filter(|s| *s != 0)
}

/// The window of the open bubble.
pub fn hwnd() -> Option<HWND> {
    is_open().then(|| HWND(WINDOW.get() as *mut _))
}

/// The tab of Nea under the open bubble.
pub fn tab() -> Option<u64> {
    is_open().then(|| TAB.get()).flatten()
}

/// Whether a click on the button of extension `key` only closes its
/// pop-up (`is_second_click`).
pub fn second_click(key: usize) -> bool {
    is_second_click(KEY.get().filter(|_| is_open()), LOST.get(), key, Instant::now())
}

/// The page of the open bubble, for script control.
pub fn webview() -> Option<ICoreWebView2> {
    OPEN.with(|o| o.try_borrow().ok().and_then(|o| o.as_ref().and_then(|o| o.view.as_ref().map(|(_, w)| w.clone()))))
}

/// For script control: what is open, and where.
pub fn state() -> Value {
    OPEN.with(|o| {
        let Ok(open) = o.try_borrow() else { return Value::Null };
        let Some(open) = open.as_ref() else { return json!({ "open": false }) };
        let mut rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(open.hwnd, &mut rect);
        }
        json!({
            "open": true,
            "extension": KEY.get(),
            "tab": TAB.get(),
            "url": open.url,
            "view": open.view.is_some(),
            "shown": open.shown,
            "document": open.size.map(|(w, h)| [w, h]),
            "scale": open.scale,
            "rect": [rect.left, rect.top, rect.right, rect.bottom],
            "button": [open.button.left, open.button.top, open.button.right, open.button.bottom],
            "hwnd": open.hwnd.0 as isize,
        })
    })
}

/// Makes the window (hidden until the page told its size) and asks the
/// engine for its view. A bubble that is open closes first.
pub fn open(request: Request) -> Result<u64> {
    close();
    let hwnd = make_window(request.owner, request.palette)?;
    let serial = NEXT.get();
    NEXT.set(serial + 1);
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        crate::diag::trace(|| format!("pop-up bubble {serial}: view ready ok={}", result.is_ok()));
        let controller = result
            .and_then(|_| controller.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER)));
        web::push(web::Event::Bubble(Event::Ready(serial, controller)));
        Ok(())
    }));
    crate::memory::unlimit_renderers();
    if let Err(error) = unsafe { request.env.CreateCoreWebView2Controller(hwnd, &handler) } {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return Err(error);
    }
    SERIAL.set(serial);
    WINDOW.set(hwnd.0 as isize);
    KEY.set(Some(request.key));
    TAB.set(request.tab);
    LOST.set(None);
    OPEN.with(|o| {
        *o.borrow_mut() = Some(Open {
            serial,
            hwnd,
            view: None,
            url: request.url.to_string(),
            script: request.script,
            button: request.button,
            beside: request.beside,
            size: None,
            scale: 1.0,
            shown: false,
        });
    });
    crate::diag::trace(|| format!("pop-up bubble {serial}: open extension={}", request.key));
    Ok(serial)
}

/// Destroys the view and the window. True when a bubble was open.
pub fn close() -> bool {
    let Some(open) = OPEN.with(|o| o.try_borrow_mut().ok().and_then(|mut o| o.take())) else { return false };
    // First: the window procedure then takes its own end for nothing.
    SERIAL.set(0);
    WINDOW.set(0);
    unsafe {
        if let Some((controller, _)) = &open.view {
            let _ = controller.Close();
        }
        let _ = DestroyWindow(open.hwnd);
    }
    crate::diag::trace(|| format!("pop-up bubble {}: closed, view and window destroyed", open.serial));
    true
}

/// The view asked for by `open` is here: it is wired, and the page loads.
/// The view of a bubble that closed since is closed.
pub fn view_ready(serial: u64, result: Result<ICoreWebView2Controller>) -> bool {
    let controller = match result {
        Ok(controller) => controller,
        Err(error) => {
            crate::diag::trace(|| format!("pop-up bubble {serial}: no view: {error}"));
            return false;
        }
    };
    let wired = OPEN.with(|o| {
        let mut open = o.borrow_mut();
        let open = open.as_mut().filter(|o| o.serial == serial && o.view.is_none())?;
        Some(wire(open, controller.clone()))
    });
    match wired {
        Some(Ok(())) => true,
        // Not the open bubble's, or half wired: a view dropped without
        // `Close` stays in its window.
        _ => {
            unsafe {
                let _ = controller.Close();
            }
            false
        }
    }
}

fn wire(open: &mut Open, controller: ICoreWebView2Controller) -> Result<()> {
    let serial = open.serial;
    unsafe {
        let webview = controller.CoreWebView2()?;
        if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 });
        }
        if let Ok(c3) = controller.cast::<ICoreWebView2Controller3>() {
            let mut scale = 1.0f64;
            if c3.RasterizationScale(&mut scale).is_ok() && scale.is_finite() && scale > 0.0 {
                open.scale = scale;
            }
        }
        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetIsStatusBarEnabled(false);
        }
        let mut token = 0i64;
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut json = PWSTR::null();
                if args.WebMessageAsJson(&mut json).is_err() {
                    return Ok(());
                }
                let json = take_pwstr(json);
                if let Some((w, h)) = parse_size(&json) {
                    web::push(web::Event::Bubble(Event::Size(serial, w, h)));
                } else if json.len() <= MAX_MESSAGE_BYTES {
                    let mut source = PWSTR::null();
                    let source = if args.Source(&mut source).is_ok() { take_pwstr(source) } else { String::new() };
                    web::push(web::Event::Bubble(Event::Message(serial, source, json)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                web::push(web::Event::Bubble(Event::Loaded(serial)));
                Ok(())
            })),
            &mut token,
        )?;
        // A link, `tabs.create` or `window.open`: a tab of Nea, never a
        // window of the engine.
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    args.SetHandled(true)?;
                    let request = web::hold_new_window(&args, false);
                    web::push(web::Event::Bubble(Event::NewWindow(serial, take_pwstr(uri), request)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                web::push(web::Event::Bubble(Event::Close(serial, Why::PageClosed)));
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    let _ = args.ProcessFailedKind(&mut kind);
                }
                // The engine makes a new GPU process by itself.
                if kind != COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED {
                    web::push(web::Event::Bubble(Event::Close(serial, Why::Failed)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && vk == u32::from(VK_ESCAPE.0) {
                    args.SetHandled(true)?;
                    web::push(web::Event::Bubble(Event::Close(serial, Why::Escape)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        // The smallest pop-up until the page tells its size: a document
        // that takes the width of its window then starts narrow, as in Chrome.
        let (w, h) = (device(MIN_SIZE.0, open.scale), device(MIN_SIZE.1, open.scale));
        controller.SetBounds(RECT { left: RING, top: RING, right: RING + w, bottom: RING + h })?;
        controller.SetIsVisible(true)?;
        // The page loads once its first script is in place.
        let (view, url) = (webview.clone(), HSTRING::from(open.url.as_str()));
        webview.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(open.script.as_str()),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, _| {
                let _ = view.Navigate(&url);
                Ok(())
            })),
        )?;
        open.view = Some((controller, webview));
    }
    Ok(())
}

/// The page told the size of its document: the bubble takes it, and shows
/// when it is the first size. True when this is the open bubble.
pub fn resize(serial: u64, size: (i32, i32)) -> bool {
    OPEN.with(|o| {
        let mut open = o.borrow_mut();
        let Some(open) = open.as_mut().filter(|o| o.serial == serial) else { return false };
        let Some((controller, _)) = open.view.clone() else { return false };
        let size = clamp_size(size);
        if open.shown && open.size == Some(size) {
            return true;
        }
        open.size = Some(size);
        let (w, h) = (device(size.0, open.scale), device(size.1, open.scale));
        let window = (w + 2 * RING, h + 2 * RING);
        let gap = (GAP as f64 * open.scale).round() as i32;
        let (x, y) = place(open.button, window, work_area(open.button), gap, open.beside);
        let first = !open.shown;
        open.shown = true;
        let hwnd = open.hwnd;
        unsafe {
            let show = if first { SWP_SHOWWINDOW } else { SET_WINDOW_POS_FLAGS(0) };
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), x, y, window.0, window.1, SWP_NOACTIVATE | show);
            let _ = controller.SetBounds(RECT { left: RING, top: RING, right: RING + w, bottom: RING + h });
            let _ = controller.NotifyParentWindowPositionChanged();
            if first {
                crate::diag::trace(|| format!("pop-up bubble {serial}: shown {}x{} at {x},{y}", size.0, size.1));
                // The keyboard goes to the pop-up when its owner has it. A
                // window in the back does not take the front.
                let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
                if GetForegroundWindow() == owner || crate::bench::acts_in_front() {
                    let _ = SetActiveWindow(hwnd);
                    let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        }
        true
    })
}

/// The page is in. A page that told no size yet is asked for it one time.
pub fn loaded(serial: u64) {
    let view = OPEN.with(|o| {
        let open = o.borrow();
        open.as_ref().filter(|o| o.serial == serial && o.size.is_none()).and_then(|o| o.view.clone())
    });
    if let Some((_, webview)) = view {
        crate::inject::execute(&webview, "globalThis.__neaPopupMeasure && globalThis.__neaPopupMeasure()");
    }
}

/// The bubble's window got the keyboard: its page takes it.
pub fn focus(serial: u64) {
    let view = OPEN.with(|o| o.borrow().as_ref().filter(|o| o.serial == serial).and_then(|o| o.view.clone()));
    if let Some((controller, _)) = view {
        unsafe {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

fn work_area(near: RECT) -> RECT {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: near.right, y: near.bottom }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            return info.rcWork;
        }
    }
    RECT { left: i32::MIN / 2, top: i32::MIN / 2, right: i32::MAX / 2, bottom: i32::MAX / 2 }
}

fn make_window(owner: HWND, palette: &Palette) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: w!("NeaExtensionPopup"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("NeaExtensionPopup"),
            w!("Extension pop-up"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        // The corners, the ring and the shadow of the other small windows
        // (the account list, the tab card).
        RING_COLOR.set(palette.line.colorref().0);
        dwm::set(hwnd, dwm::CORNERS, dwm::ROUND);
        dwm::set(hwnd, dwm::BORDER_COLOR, palette.line.colorref().0);
        dwm::set(hwnd, dwm::DARK_MODE, palette.dark as u32);
        Ok(hwnd)
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ours = SERIAL.get() != 0 && WINDOW.get() == hwnd.0 as isize;
    match msg {
        WM_ACTIVATE if ours => {
            let serial = SERIAL.get();
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                if let Some(key) = KEY.get() {
                    LOST.set(Some((key, Instant::now())));
                }
                web::push(web::Event::Bubble(Event::Close(serial, Why::LostFront)));
            }
            LRESULT(0)
        }
        WM_SETFOCUS if ours => {
            // The engine call waits on its process: not from here.
            web::push(web::Event::Bubble(Event::Front(SERIAL.get())));
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            if ours {
                web::push(web::Event::Bubble(Event::Close(SERIAL.get(), Why::WindowClosed)));
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            // The ring, and white under the view until the page draws.
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rect);
                let hdc = HDC(wparam.0 as _);
                let ring = CreateSolidBrush(COLORREF(RING_COLOR.get()));
                FillRect(hdc, &rect, ring);
                let _ = DeleteObject(ring.into());
                let inner = RECT {
                    left: rect.left + RING,
                    top: rect.top + RING,
                    right: rect.right - RING,
                    bottom: rect.bottom - RING,
                };
                FillRect(hdc, &inner, HBRUSH(GetStockObject(WHITE_BRUSH).0));
            }
            LRESULT(1)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/bubble.rs"]
#[rustfmt::skip]
mod tests;
