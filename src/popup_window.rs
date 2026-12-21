//! The pop-up windows of an extension: `windows.create({type: 'popup'})`.
//!
//! A small top-level window of Nea with a view of the engine in it and
//! nothing else: a title bar, no tab strip, no toolbar. The view is not a
//! tab of Nea, so the tabs of the window that opened it stay as they are. It
//! closes with its page (`window.close()`) or the person, and its view and
//! window are destroyed with it: nothing stays alive that is not on screen.
//!
//! The engine callbacks and the window procedure only queue an `Event` (as
//! `bubble` does): the app calls back into this file. The first part of this
//! file is pure (what was asked for, and where the window goes).

use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

use serde_json::{Value, json};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromWindow, WHITE_BRUSH,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_W},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Interface, PWSTR, Result, w},
};

use crate::{
    design::{Palette, dwm},
    web::{self, NewWindowRequest},
};

/// The most pop-up windows open at once. A request beyond it opens a tab.
pub const MAX_WINDOWS: usize = 8;

/// A rectangle in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// What the extension asked for, in CSS pixels. Anything can be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asked {
    pub left: Option<f64>,
    pub top: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

/// The size of a popup that asks for none, in CSS pixels.
pub const DEFAULT_WIDTH: f64 = 520.0;
pub const DEFAULT_HEIGHT: f64 = 640.0;
/// The smallest popup. A page that asks for less gets this.
pub const MIN_WIDTH: f64 = 160.0;
pub const MIN_HEIGHT: f64 = 120.0;

fn pixels(css: f64, scale: f64) -> i32 {
    (css * scale).round().clamp(0.0, 100_000.0) as i32
}

/// The rectangle of a popup: `asked` in CSS pixels, `scale` the DPI scale,
/// `work` the work area of the monitor that gets it (the part not under the
/// taskbar). A size is cut to the work area. A position that is missing
/// centres the window on `anchor` (the window that opened it); one that is
/// given is moved so the whole window stays on the screen.
pub fn place(asked: Asked, scale: f64, work: Bounds, anchor: Bounds) -> Bounds {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let finite = |v: Option<f64>| v.filter(|v| v.is_finite());
    let width = pixels(finite(asked.width).unwrap_or(DEFAULT_WIDTH).max(MIN_WIDTH), scale).min(work.width);
    let height = pixels(finite(asked.height).unwrap_or(DEFAULT_HEIGHT).max(MIN_HEIGHT), scale).min(work.height);
    let centred_left = anchor.left + (anchor.width - width) / 2;
    let centred_top = anchor.top + (anchor.height - height) / 2;
    let left = finite(asked.left).map_or(centred_left, |v| (v * scale).round().clamp(-100_000.0, 100_000.0) as i32);
    let top = finite(asked.top).map_or(centred_top, |v| (v * scale).round().clamp(-100_000.0, 100_000.0) as i32);
    Bounds {
        left: left.clamp(work.left, (work.left + work.width - width).max(work.left)),
        top: top.clamp(work.top, (work.top + work.height - height).max(work.top)),
        width,
        height,
    }
}

/// What kind of window an extension asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Popup,
    Panel,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Popup => "popup",
            Kind::Panel => "panel",
        }
    }
}

/// The state of a window, as `windows.update({state})` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Normal,
    Minimized,
    Maximized,
    /// Not on screen (a sign-in window until its first page is in, or one
    /// that is not interactive).
    Hidden,
}

/// What the shim asks for one window (`{"window": {"id", "op", ...}}`).
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Open { url: String, kind: Kind, asked: Asked, focused: bool, show: Show },
    Update { asked: Asked, focused: Option<bool>, show: Option<Show> },
    Close,
}

const MAX_URL: usize = 4096;

fn number(value: &Value, name: &str) -> Option<f64> {
    value.get(name)?.as_f64().filter(|v| v.is_finite())
}

/// The window that `extension` may open at `url`: a site, a page of its own,
/// or a blank page. Never a page of another extension, a file or `data:`.
pub fn url_allowed(url: &str, extension: &str) -> bool {
    if url.len() > MAX_URL {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    lower == "about:blank"
        || lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with(&format!("chrome-extension://{extension}/"))
}

fn show_of(text: Option<&str>) -> Option<Show> {
    match text? {
        "normal" => Some(Show::Normal),
        "minimized" => Some(Show::Minimized),
        "maximized" => Some(Show::Maximized),
        _ => None,
    }
}

/// The request of the shim in the body of its message: the number of the
/// window (the shim chooses it) and what to do. None for anything that is
/// not one.
pub fn parse_op(window: &Value, extension: &str) -> Option<(i64, Op)> {
    let id = window.get("id")?.as_i64()?;
    let asked = Asked {
        left: number(window, "left"),
        top: number(window, "top"),
        width: number(window, "width"),
        height: number(window, "height"),
    };
    let op = match window.get("op")?.as_str()? {
        "open" => {
            let url = window.get("url").and_then(Value::as_str).unwrap_or("about:blank");
            if !url_allowed(url, extension) {
                return None;
            }
            let kind =
                if window.get("type").and_then(Value::as_str) == Some("panel") { Kind::Panel } else { Kind::Popup };
            Op::Open {
                url: url.to_string(),
                kind,
                asked,
                focused: window.get("focused").and_then(Value::as_bool).unwrap_or(true),
                show: show_of(window.get("state").and_then(Value::as_str)).unwrap_or(Show::Normal),
            }
        }
        "update" => Op::Update {
            asked,
            focused: window.get("focused").and_then(Value::as_bool),
            show: show_of(window.get("state").and_then(Value::as_str)),
        },
        "close" => Op::Close,
        _ => return None,
    };
    Some((id, op))
}

/// Why a window closes, as the trace tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The page called `window.close()`.
    PageClosed,
    /// The close button, Alt+F4 or Ctrl+W.
    WindowClosed,
    /// The process of the page ended.
    Failed,
}

/// What a window tells the app. Each carries the number of the window it is
/// about: one of a window that closed since is dropped.
pub enum Event {
    Ready(u64, Result<ICoreWebView2Controller>),
    Loaded(u64),
    /// The title of the page changed.
    Title(u64),
    Close(u64, Why),
    /// The window got the keyboard: its page takes it.
    Front(u64),
    /// The page asked for a new window: its address and the held request.
    NewWindow(u64, String, NewWindowRequest),
    /// A message of the page: its address and the message.
    Message(u64, String, String),
    /// What a sign-in window saw (`web_auth`).
    Auth(u64, AuthEvent),
}

/// What a sign-in window tells the app.
pub enum AuthEvent {
    /// A navigation to the redirect address of the extension, which was
    /// cancelled: the whole address.
    Redirect(String),
    /// A page load ended, with or without an error.
    Loaded(bool),
}

/// A sign-in window (`identity.launchWebAuthFlow`): what Nea needs to end
/// the flow.
#[derive(Clone, Debug)]
pub struct Auth {
    /// The number the shim gave the flow (below zero).
    pub flow: i64,
    pub interactive: bool,
    pub abort_on_load: bool,
    /// Not interactive: when the flow gives up.
    pub deadline: Option<Instant>,
    /// The window is on screen (the first page is in).
    pub revealed: bool,
}

/// Runs in the page before its own scripts: it tells the shim which window
/// the page is in (`extension_shim.js`).
const PAGE_SCRIPT: &str = r#"(() => {
  if (window.top !== window) return;
  try {
    Object.defineProperty(globalThis, '__neaWindow', { value: Object.freeze(/*HINT*/) });
  } catch {}
})();"#;

/// The longest message of the page that is passed on.
const MAX_MESSAGE_BYTES: usize = 128 * 1024;

/// The hint of the page script: the number the shim chose for the window,
/// its kind and where it was put, in CSS pixels.
pub fn page_script(id: i64, kind: Kind, at: Bounds, scale: f64) -> String {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let css = |v: i32| (f64::from(v) / scale).round() as i64;
    let hint = json!({
        "id": id,
        "type": kind.name(),
        "left": css(at.left),
        "top": css(at.top),
        "width": css(at.width),
        "height": css(at.height),
    })
    .to_string();
    crate::inject::fill(PAGE_SCRIPT, &[("HINT", &hint)])
}

struct Open {
    serial: u64,
    hwnd: HWND,
    view: Option<(ICoreWebView2Controller, ICoreWebView2)>,
    /// The engine id of the extension, and the number its shim gave.
    extension: String,
    id: i64,
    kind: Kind,
    url: String,
    script: String,
    show: Show,
    focused: bool,
    auth: Option<Auth>,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

/// What the app asks for to open a window.
pub struct Request<'a> {
    pub owner: HWND,
    pub env: &'a ICoreWebView2Environment,
    pub extension: &'a str,
    pub id: i64,
    pub kind: Kind,
    pub url: &'a str,
    pub asked: Asked,
    pub focused: bool,
    pub show: Show,
    pub palette: &'a Palette,
    /// A sign-in window: its page script is the one given, not the hint of
    /// a window of the extension.
    pub auth: Option<Auth>,
}

pub fn count() -> usize {
    WINDOWS.with(|w| w.try_borrow().map_or(0, |w| w.len()))
}

/// The number of the window `id` of `extension`, when it is open.
pub fn serial_of(extension: &str, id: i64) -> Option<u64> {
    WINDOWS.with(|w| w.borrow().iter().find(|o| o.extension == extension && o.id == id).map(|o| o.serial))
}

pub fn is_open(serial: u64) -> bool {
    WINDOWS.with(|w| w.borrow().iter().any(|o| o.serial == serial))
}

/// For script control: what is open, and where.
pub fn state() -> Value {
    WINDOWS.with(|w| {
        let Ok(list) = w.try_borrow() else { return Value::Null };
        let windows: Vec<Value> = list
            .iter()
            .map(|o| {
                let mut rect = RECT::default();
                unsafe {
                    let _ = GetWindowRect(o.hwnd, &mut rect);
                }
                json!({
                    "extension": o.extension,
                    "id": o.id,
                    "type": o.kind.name(),
                    "url": o.url,
                    "view": o.view.is_some(),
                    "auth": o.auth.is_some(),
                    "shown": o.auth.as_ref().is_none_or(|a| a.revealed),
                    "rect": [rect.left, rect.top, rect.right, rect.bottom],
                    "hwnd": o.hwnd.0 as isize,
                })
            })
            .collect();
        json!({ "windows": windows })
    })
}

/// The page of the oldest open window, for script control.
pub fn first_webview() -> Option<ICoreWebView2> {
    WINDOWS.with(|w| w.try_borrow().ok()?.iter().find_map(|o| o.view.as_ref().map(|(_, v)| v.clone())))
}

/// The sign-in flow of window `serial`, when it is one that is still open.
pub fn auth_of(serial: u64) -> Option<(String, Auth)> {
    WINDOWS.with(|w| {
        let list = w.try_borrow().ok()?;
        let open = list.iter().find(|o| o.serial == serial)?;
        open.auth.clone().map(|auth| (open.extension.clone(), auth))
    })
}

/// The flow ended: the window closes, and the flow is returned once.
pub fn end_auth(serial: u64) -> Option<(String, Auth)> {
    let found = auth_of(serial)?;
    close(serial);
    Some(found)
}

/// Puts a sign-in window on screen (its first page is in). False when it is
/// not the window of an interactive flow, or is on screen already.
pub fn reveal(serial: u64) -> bool {
    let found = WINDOWS.with(|w| {
        let mut list = w.try_borrow_mut().ok()?;
        let open = list.iter_mut().find(|o| o.serial == serial)?;
        let auth = open.auth.as_mut().filter(|a| a.interactive && !a.revealed)?;
        auth.revealed = true;
        // A window that is on screen is the person's: a flow that is not
        // interactive never gets here.
        auth.deadline = None;
        Some((open.hwnd, open.focused))
    });
    let Some((hwnd, focused)) = found else { return false };
    show_window(hwnd, Show::Normal, focused);
    focus(serial);
    true
}

/// The windows of flows that are not interactive and gave up by `now`.
pub fn expired_auth(now: Instant) -> Vec<u64> {
    WINDOWS.with(|w| {
        w.try_borrow()
            .map(|list| {
                list.iter()
                    .filter(|o| o.auth.as_ref().and_then(|a| a.deadline).is_some_and(|d| d <= now))
                    .map(|o| o.serial)
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Whether a flow is waiting for its deadline (a timer runs while it is).
pub fn auth_waiting() -> bool {
    WINDOWS.with(|w| {
        w.try_borrow().is_ok_and(|list| list.iter().any(|o| o.auth.as_ref().is_some_and(|a| a.deadline.is_some())))
    })
}

fn work_and_anchor(owner: HWND, at: Option<(i32, i32)>) -> (Bounds, Bounds, f64) {
    unsafe {
        let monitor = match at {
            Some((x, y)) => MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
        };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let work = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let r = info.rcWork;
            Bounds { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top }
        } else {
            Bounds { left: 0, top: 0, width: 1280, height: 720 }
        };
        let mut rect = RECT::default();
        let anchor = if GetWindowRect(owner, &mut rect).is_ok() {
            Bounds { left: rect.left, top: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top }
        } else {
            work
        };
        let scale = f64::from(GetDpiForWindow(owner).max(96)) / 96.0;
        (work, anchor, scale)
    }
}

/// Makes the window and asks the engine for its view. The window shows
/// when the view is in (`view_ready`). Errors when there is no room (see
/// `MAX_WINDOWS`) or the system refuses: the shim opens a tab then.
pub fn open(request: Request) -> Result<(u64, Bounds, f64)> {
    if count() >= MAX_WINDOWS {
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
    }
    // A position asked for decides the screen the window goes to.
    let at = match (request.asked.left, request.asked.top) {
        (Some(l), Some(t)) => Some((l as i32, t as i32)),
        _ => None,
    };
    let (work, anchor, scale) = work_and_anchor(request.owner, at);
    let bounds = place(request.asked, scale, work, anchor);
    let hwnd = make_window(request.owner, request.palette, bounds)?;
    let serial = NEXT.get();
    NEXT.set(serial + 1);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, serial as isize);
    }
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        crate::diag::trace(|| format!("popup window {serial}: view ready ok={}", result.is_ok()));
        let controller = result
            .and_then(|_| controller.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER)));
        web::push(web::Event::Popup(Event::Ready(serial, controller)));
        Ok(())
    }));
    crate::memory::unlimit_renderers();
    if let Err(error) = unsafe { request.env.CreateCoreWebView2Controller(hwnd, &handler) } {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return Err(error);
    }
    // A sign-in page is a web page: it gets no hint of the extension.
    // A sign-in page gets no hint (it is a site, not an extension), but the
    // engine refuses an empty script, and the page loads after it.
    let script = if request.auth.is_some() {
        "void 0;".to_string()
    } else {
        page_script(request.id, request.kind, bounds, scale)
    };
    WINDOWS.with(|w| {
        w.borrow_mut().push(Open {
            serial,
            hwnd,
            view: None,
            extension: request.extension.to_string(),
            id: request.id,
            kind: request.kind,
            url: request.url.to_string(),
            script,
            show: request.show,
            focused: request.focused,
            auth: request.auth,
        });
    });
    crate::diag::trace(|| {
        format!(
            "popup window {serial}: open for {} (shim id {}) {}x{} at {},{}",
            request.extension, request.id, bounds.width, bounds.height, bounds.left, bounds.top
        )
    });
    Ok((serial, bounds, scale))
}

/// Destroys the view and the window. True when it was open.
pub fn close(serial: u64) -> bool {
    let taken = WINDOWS.with(|w| {
        let mut list = w.try_borrow_mut().ok()?;
        let at = list.iter().position(|o| o.serial == serial)?;
        Some(list.remove(at))
    });
    let Some(open) = taken else { return false };
    unsafe {
        if let Some((controller, _)) = &open.view {
            let _ = controller.Close();
        }
        let _ = DestroyWindow(open.hwnd);
    }
    crate::diag::trace(|| format!("popup window {serial}: closed, view and window destroyed"));
    true
}

/// Closes every window of `extension` (it was removed or turned off), or
/// all of them when it is None. Returns how many closed.
pub fn close_all(extension: Option<&str>) -> usize {
    let serials: Vec<u64> = WINDOWS
        .with(|w| w.borrow().iter().filter(|o| extension.is_none_or(|e| o.extension == e)).map(|o| o.serial).collect());
    serials.into_iter().filter(|s| close(*s)).count()
}

/// The view asked for by `open` is here: it is wired, the page loads and
/// the window shows. The view of a window that closed since is closed.
pub fn view_ready(serial: u64, result: Result<ICoreWebView2Controller>) -> bool {
    let controller = match result {
        Ok(controller) => controller,
        Err(error) => {
            crate::diag::trace(|| format!("popup window {serial}: no view: {error}"));
            return false;
        }
    };
    let wired = WINDOWS.with(|w| {
        let mut list = w.borrow_mut();
        let open = list.iter_mut().find(|o| o.serial == serial && o.view.is_none())?;
        Some(wire(open, controller.clone()).map(|()| (open.hwnd, open.show, open.focused)))
    });
    match wired {
        Some(Ok((hwnd, show, focused))) => {
            fit_view(hwnd, &controller);
            show_window(hwnd, show, focused);
            true
        }
        _ => {
            unsafe {
                let _ = controller.Close();
            }
            false
        }
    }
}

fn fit_view(hwnd: HWND, controller: &ICoreWebView2Controller) {
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_ok() {
            let _ = controller.SetBounds(rect);
        }
    }
}

fn show_window(hwnd: HWND, show: Show, focused: bool) {
    // A scripted run must not take the foreground from the person.
    let quiet = !focused || crate::bench::from_env();
    let command = match (show, quiet) {
        (Show::Hidden, _) => return,
        (Show::Minimized, _) => SW_SHOWMINNOACTIVE,
        (Show::Maximized, true) => SW_SHOWMAXIMIZED,
        (Show::Maximized, false) => SW_SHOWMAXIMIZED,
        (Show::Normal, true) => SW_SHOWNOACTIVATE,
        (Show::Normal, false) => SW_SHOWNORMAL,
    };
    unsafe {
        let _ = ShowWindow(hwnd, command);
    }
}

fn wire(open: &mut Open, controller: ICoreWebView2Controller) -> Result<()> {
    let serial = open.serial;
    unsafe {
        let webview = controller.CoreWebView2()?;
        if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 });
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
                if json.len() <= MAX_MESSAGE_BYTES {
                    let mut source = PWSTR::null();
                    let source = if args.Source(&mut source).is_ok() { take_pwstr(source) } else { String::new() };
                    web::push(web::Event::Popup(Event::Message(serial, source, json)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let watching = open.auth.is_some();
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                web::push(web::Event::Popup(Event::Loaded(serial)));
                if watching {
                    let mut ok = windows::core::BOOL::default();
                    if let Some(args) = args {
                        let _ = args.IsSuccess(&mut ok);
                    }
                    web::push(web::Event::Popup(Event::Auth(serial, AuthEvent::Loaded(ok.as_bool()))));
                }
                Ok(())
            })),
            &mut token,
        )?;
        // A sign-in window ends at its first navigation to the redirect
        // address of the extension, redirects of the server included. The
        // navigation is cancelled: the address is never requested.
        if watching {
            let extension = open.extension.clone();
            webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    if crate::web_auth::is_redirect(&uri, &extension) {
                        args.SetCancel(true)?;
                        web::push(web::Event::Popup(Event::Auth(serial, AuthEvent::Redirect(uri))));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        webview.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
                web::push(web::Event::Popup(Event::Title(serial)));
                Ok(())
            })),
            &mut token,
        )?;
        // A link or `window.open`: a tab of Nea, never a window of the engine.
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    args.SetHandled(true)?;
                    let request = web::hold_new_window(&args, false);
                    web::push(web::Event::Popup(Event::NewWindow(serial, take_pwstr(uri), request)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                web::push(web::Event::Popup(Event::Close(serial, Why::PageClosed)));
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
                if kind != COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED {
                    web::push(web::Event::Popup(Event::Close(serial, Why::Failed)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Ctrl+W closes the window, as in any browser window.
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let down =
                    kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
                if down && vk == u32::from(VK_W.0) && GetKeyState(i32::from(VK_CONTROL.0)) < 0 {
                    args.SetHandled(true)?;
                    web::push(web::Event::Popup(Event::Close(serial, Why::WindowClosed)));
                }
                Ok(())
            })),
            &mut token,
        )?;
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

/// What the shim asked to change in an open window: the position and the
/// size asked for (CSS pixels), whether it comes to the front, its state.
/// The bounds go through `place`, so the window stays on the screen.
pub fn update(serial: u64, asked: Asked, focused: Option<bool>, show: Option<Show>) {
    let found = WINDOWS.with(|w| w.borrow().iter().find(|o| o.serial == serial).map(|o| (o.hwnd, o.view.clone())));
    let Some((hwnd, view)) = found else { return };
    unsafe {
        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        let now =
            Bounds { left: rect.left, top: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top };
        let scale = f64::from(GetDpiForWindow(hwnd).max(96)) / 96.0;
        if asked != Asked::default() {
            let (work, _, _) = work_and_anchor(hwnd, Some((now.left + now.width / 2, now.top + now.height / 2)));
            let css = |v: i32| f64::from(v) / scale;
            // What is not asked for stays where it is.
            let full = Asked {
                left: asked.left.or(Some(css(now.left))),
                top: asked.top.or(Some(css(now.top))),
                width: asked.width.or(Some(css(now.width))),
                height: asked.height.or(Some(css(now.height))),
            };
            let to = place(full, scale, work, now);
            let _ = SetWindowPos(hwnd, None, to.left, to.top, to.width, to.height, SWP_NOZORDER | SWP_NOACTIVATE);
            if let Some((controller, _)) = &view {
                fit_view(hwnd, controller);
            }
        }
        match show {
            Some(Show::Minimized) => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            Some(Show::Maximized) => {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            Some(Show::Normal) => {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            Some(Show::Hidden) | None => {}
        }
        if focused == Some(true) && !crate::bench::from_env() {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// The page is in: the title is the page's.
pub fn loaded(serial: u64) {
    retitle(serial);
}

/// Gives the window the title of its page.
pub fn retitle(serial: u64) {
    let found = WINDOWS.with(|w| {
        w.borrow().iter().find(|o| o.serial == serial).map(|o| (o.hwnd, o.view.as_ref().map(|(_, v)| v.clone())))
    });
    let Some((hwnd, Some(view))) = found else { return };
    unsafe {
        let mut title = PWSTR::null();
        if view.DocumentTitle(&mut title).is_ok() {
            let text = take_pwstr(title);
            let text = if text.trim().is_empty() { "Extension window".to_string() } else { text };
            let _ = SetWindowTextW(hwnd, &HSTRING::from(text));
        }
    }
}

/// The window got the keyboard: its page takes it.
pub fn focus(serial: u64) {
    let view = WINDOWS.with(|w| w.borrow().iter().find(|o| o.serial == serial).and_then(|o| o.view.clone()));
    if let Some((controller, _)) = view {
        unsafe {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

fn make_window(owner: HWND, palette: &Palette, at: Bounds) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: w!("NeaPopupWindow"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("NeaPopupWindow"),
            w!("Extension window"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            at.left,
            at.top,
            at.width,
            at.height,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        crate::app_icon::apply(hwnd);
        dwm::set(hwnd, dwm::DARK_MODE, palette.dark as u32);
        dwm::set(hwnd, dwm::CAPTION_COLOR, palette.chrome.colorref().0);
        dwm::set(hwnd, dwm::TEXT_COLOR, palette.ink_muted.colorref().0);
        Ok(hwnd)
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let serial = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as u64;
    match msg {
        WM_SIZE => {
            // Not while `open` or `update` hold the list: they fit the view.
            let view = WINDOWS.with(|w| {
                w.try_borrow().ok().and_then(|w| w.iter().find(|o| o.hwnd == hwnd).and_then(|o| o.view.clone()))
            });
            if let Some((controller, _)) = view {
                fit_view(hwnd, &controller);
            }
            LRESULT(0)
        }
        WM_SETFOCUS if serial != 0 => {
            // The engine call waits on its process: not from here.
            web::push(web::Event::Popup(Event::Front(serial)));
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DPICHANGED => {
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            crate::app_icon::apply(hwnd);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            let scale = f64::from(unsafe { GetDpiForWindow(hwnd) }.max(96)) / 96.0;
            info.ptMinTrackSize.x = (MIN_WIDTH * scale) as i32;
            info.ptMinTrackSize.y = (MIN_HEIGHT * scale) as i32;
            LRESULT(0)
        }
        WM_CLOSE => {
            if serial != 0 {
                web::push(web::Event::Popup(Event::Close(serial, Why::WindowClosed)));
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/popup_window.rs"]
#[rustfmt::skip]
mod tests;
