//! The side panel of an extension (`chrome.sidePanel`): a panel on the right
//! of the window, beside the page, with a view of the engine in it.
//!
//! The first part of this file is pure: what an extension set for its panel
//! (`Options`, one set for all tabs and one for each tab), which page the
//! panel shows for a tab (`resolve`), how wide it is (`clamp_width`), and
//! what the shim asks for (`parse_op`). The second part is the view. It is
//! made when the panel opens and destroyed when it closes: nothing stays
//! alive or warm between two openings.
//!
//! The panel page is an extension page like a pop-up: the engine counts its
//! view as one more tab, and the shim takes it out of the tabs of the
//! extension and gives its `tabs.query` the tab beside it (`page_script`,
//! `extension_shim.js`). The engine callbacks only queue an `Event` (as
//! `bubble` does): the app calls back into this file.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use serde_json::{Value, json};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::Foundation::{HWND, RECT},
    core::{HSTRING, Interface, PWSTR, Result},
};

use crate::{
    tabbar::Rect,
    web::{self, NewWindowRequest},
};

/// The width of a new panel, in CSS pixels.
pub const DEFAULT_WIDTH: f64 = 360.0;
/// The narrowest and the widest panel, in CSS pixels.
pub const MIN_WIDTH: f64 = 240.0;
pub const MAX_WIDTH: f64 = 720.0;
/// The page beside a panel keeps at least this width, in CSS pixels.
pub const MIN_PAGE: f64 = 360.0;
/// A window with less room than this (CSS pixels, the page area) shows no
/// panel: it would hide the page. The panel is not closed: it comes back
/// when the window is wide again.
pub const HIDE_BELOW: f64 = MIN_WIDTH + MIN_PAGE;

/// The width of the panel for a `wanted` width, in a page area that is
/// `available` wide (both CSS pixels): inside the limits, and leaving the
/// page its share. A number that is not a number is the default.
pub fn clamp_width(wanted: f64, available: f64) -> f64 {
    let wanted = if wanted.is_finite() && wanted > 0.0 { wanted } else { DEFAULT_WIDTH };
    let room = if available.is_finite() { available - MIN_PAGE } else { MAX_WIDTH };
    wanted.clamp(MIN_WIDTH, MAX_WIDTH.min(room).max(MIN_WIDTH))
}

/// Whether a page area of `available` CSS pixels has room for a panel.
pub fn fits(available: f64) -> bool {
    available.is_finite() && available >= HIDE_BELOW
}

/// The gap between the page and the panel, where the grip is, and the
/// height of the header, in CSS pixels.
pub const GRIP: f64 = 8.0;
pub const HEADER: f64 = 36.0;

/// Where the parts of an open panel are, in client pixels of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The page area that stays for the page: `content` less the panel and
    /// the grip.
    pub page: Rect,
    /// The gap that resizes the panel.
    pub grip: Rect,
    /// The whole panel: its header and its view.
    pub card: Rect,
    pub header: Rect,
    /// Where the view of the page goes.
    pub body: Rect,
}

fn device(css: f64, scale: f64) -> i32 {
    (css * scale).round() as i32
}

/// The parts of a panel `wanted_css` wide (CSS pixels, cut by `clamp_width`)
/// on the right of `content`, the page area, at `scale`. None when the
/// area has no room for a panel (`fits`).
pub fn frame(content: Rect, wanted_css: f64, scale: f64) -> Option<Frame> {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let available = f64::from(content.width()) / scale;
    if !fits(available) {
        return None;
    }
    let width = device(clamp_width(wanted_css, available - GRIP), scale);
    let grip = device(GRIP, scale);
    let card = Rect::new(content.right - width, content.top, content.right, content.bottom);
    let header = Rect::new(card.left, card.top, card.right, (card.top + device(HEADER, scale)).min(card.bottom));
    Some(Frame {
        page: Rect::new(content.left, content.top, card.left - grip, content.bottom),
        grip: Rect::new(card.left - grip, content.top, card.left, content.bottom),
        card,
        header,
        body: Rect::new(card.left, header.bottom, card.right, card.bottom),
    })
}

/// The width in CSS pixels that puts the middle of the grip at `x`, for a
/// panel on the right edge `right` of the page area (device pixels).
pub fn width_at(right: i32, x: i32, scale: f64) -> f64 {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    f64::from(right - x) / scale - GRIP / 2.0
}

/// What an extension set with `sidePanel.setOptions`. A field that was not
/// set is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub path: Option<String>,
    pub enabled: Option<bool>,
}

impl Options {
    /// The fields set in `change` replace the ones here.
    pub fn merge(&mut self, change: Options) {
        if change.path.is_some() {
            self.path = change.path;
        }
        if change.enabled.is_some() {
            self.enabled = change.enabled;
        }
    }
}

/// What one extension set: for all tabs, and for single tabs (by the
/// engine's tab id).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionOptions {
    pub default: Options,
    pub tabs: HashMap<i64, Options>,
}

impl ExtensionOptions {
    /// `sidePanel.setOptions({tabId, path, enabled})`.
    pub fn set(&mut self, tab: Option<i64>, change: Options) {
        match tab {
            Some(tab) => self.tabs.entry(tab).or_default().merge(change),
            None => self.default.merge(change),
        }
    }

    /// A tab that closed keeps no options.
    pub fn forget_tab(&mut self, tab: i64) {
        self.tabs.remove(&tab);
    }
}

/// The panel of an extension for one tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The page, relative to the extension; none when no page was named.
    pub path: Option<String>,
    pub enabled: bool,
}

impl Resolved {
    /// Whether a panel can show: it is enabled and has a page.
    pub fn usable(&self) -> bool {
        self.enabled && self.path.is_some()
    }
}

/// What the panel of an extension is for `tab`: the options of that tab,
/// then the ones for all tabs, then `default_path` of the manifest. A panel
/// is enabled unless an option says it is not (`enabled` defaults to true).
pub fn resolve(manifest: Option<&str>, options: Option<&ExtensionOptions>, tab: Option<i64>) -> Resolved {
    let of_tab = options.zip(tab).and_then(|(o, tab)| o.tabs.get(&tab));
    let default = options.map(|o| &o.default);
    let path = of_tab
        .and_then(|o| o.path.clone())
        .or_else(|| default.and_then(|o| o.path.clone()))
        .or_else(|| manifest.map(str::to_string));
    let enabled = of_tab.and_then(|o| o.enabled).or_else(|| default.and_then(|o| o.enabled)).unwrap_or(true);
    Resolved { path, enabled }
}

/// The longest path of a page that is accepted.
const MAX_PATH: usize = 2048;

/// A path of a page of the extension as the manifest and `setOptions` write
/// it (a query and a fragment are allowed), with no leading "/": never an
/// address with a scheme, never a way out of the folder.
pub fn page_path(path: &str) -> Option<String> {
    let path = path.trim_start_matches('/');
    if path.is_empty() || path.len() > MAX_PATH || path.chars().any(char::is_control) || path.contains('\\') {
        return None;
    }
    let name = path.split(['?', '#']).next().unwrap_or_default();
    // "https://x" and "javascript:x" have a colon before the first slash.
    let scheme = name.split('/').next().is_some_and(|first| first.contains(':'));
    let outside = name.split('/').any(|part| part == "..");
    (!scheme && !outside && !name.is_empty()).then(|| path.to_string())
}

/// What the shim asks for (`{"sidePanel": {"op": …}}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// `sidePanel.open({tabId})`: the panel for that tab, or for the tab on
    /// screen. `path`: the page the shim found for it, which the engine
    /// remembers (Nea only knows what was set during this run).
    Open { tab: Option<i64>, path: Option<String> },
    /// `sidePanel.close({tabId})`.
    Close { tab: Option<i64> },
    /// `sidePanel.setOptions`.
    Options { tab: Option<i64>, change: Options },
    /// `sidePanel.setPanelBehavior({openPanelOnActionClick})`.
    Behavior { on_click: bool },
}

/// The request of the shim in the body of its message; None for anything
/// that is not one.
pub fn parse_op(value: &Value) -> Option<Op> {
    let tab = || value.get("tab").and_then(Value::as_i64);
    let path = || value.get("path").and_then(Value::as_str).and_then(page_path);
    match value.get("op")?.as_str()? {
        "open" => Some(Op::Open { tab: tab(), path: path() }),
        "close" => Some(Op::Close { tab: tab() }),
        "options" => Some(Op::Options {
            tab: tab(),
            change: Options { path: path(), enabled: value.get("enabled").and_then(Value::as_bool) },
        }),
        "behavior" => Some(Op::Behavior { on_click: value.get("onClick")?.as_bool()? }),
        _ => None,
    }
}

/// Runs in the page before its own scripts: it gives the shim what Nea
/// knows of the tab beside the panel (`extension_shim.js`; the panel is a
/// pop-up that stays while the tab changes).
const PAGE_SCRIPT: &str = r#"(() => {
  if (window.top !== window) return;
  try {
    Object.defineProperty(globalThis, '__neaPopup', { value: Object.freeze(/*HINT*/) });
  } catch {}
})();"#;

/// The script of the page with what Nea knows of the tab beside the panel:
/// its engine tab id when an extension told it, its address and its title.
pub fn page_script(tab: Option<i64>, url: &str, title: &str) -> String {
    let hint = json!({ "tab": tab, "url": url, "title": title, "panel": true }).to_string();
    crate::inject::fill(PAGE_SCRIPT, &[("HINT", &hint)])
}

/// The script that tells an open panel which tab is beside it now.
pub fn follow_script(tab: Option<i64>, url: &str, title: &str) -> String {
    let told = json!({ "tab": tab, "url": url, "title": title }).to_string();
    format!("globalThis.__neaPanelUnder && globalThis.__neaPanelUnder({told})")
}

/// The longest message of the page that is passed on.
const MAX_MESSAGE_BYTES: usize = 128 * 1024;

/// Why the panel closes, as the trace tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The page called `window.close()`.
    PageClosed,
    /// The process of the page ended.
    Failed,
}

/// What the panel tells the app. Each carries the number of the panel it is
/// about: one of a panel that closed since is dropped.
pub enum Event {
    Ready(u64, Result<ICoreWebView2Controller>),
    Loaded(u64),
    Close(u64, Why),
    /// The page asked for a new window: its address and the held request.
    NewWindow(u64, String, NewWindowRequest),
    /// A message of the page: its address and the message (the shim of the
    /// extension tells Nea what its button shows and what failed).
    Message(u64, String, String),
}

struct Open {
    serial: u64,
    /// The engine id of the extension and the page it shows.
    extension: String,
    url: String,
    script: String,
    view: Option<(ICoreWebView2Controller, ICoreWebView2)>,
    /// The page told its load is done.
    loaded: bool,
    /// Where the view is, in client pixels of the window.
    bounds: RECT,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
    /// What other code may read while `OPEN` is in use.
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

/// What the app asks for to open the panel.
pub struct Request<'a> {
    pub owner: HWND,
    pub env: &'a ICoreWebView2Environment,
    pub extension: &'a str,
    pub url: &'a str,
    /// `page_script` for the tab beside the panel.
    pub script: String,
    pub bounds: RECT,
}

pub fn is_open() -> bool {
    SERIAL.get() != 0
}

/// The number of the open panel.
pub fn serial() -> Option<u64> {
    Some(SERIAL.get()).filter(|s| *s != 0)
}

/// The engine id of the extension whose page is open.
pub fn extension() -> Option<String> {
    OPEN.with(|o| o.try_borrow().ok().and_then(|o| o.as_ref().map(|o| o.extension.clone())))
}

/// Whether the page of the open panel is in.
pub fn is_loaded() -> bool {
    OPEN.with(|o| o.try_borrow().ok().is_some_and(|o| o.as_ref().is_some_and(|o| o.loaded)))
}

/// The page of the open panel, for script control.
pub fn webview() -> Option<ICoreWebView2> {
    OPEN.with(|o| o.try_borrow().ok().and_then(|o| o.as_ref().and_then(|o| o.view.as_ref().map(|(_, w)| w.clone()))))
}

/// For script control: what is open, and where.
pub fn state() -> Value {
    OPEN.with(|o| {
        let Ok(open) = o.try_borrow() else { return Value::Null };
        let Some(open) = open.as_ref() else { return json!({ "open": false }) };
        let b = open.bounds;
        json!({
            "open": true,
            "extension": open.extension,
            "url": open.url,
            "view": open.view.is_some(),
            "loaded": open.loaded,
            "bounds": [b.left, b.top, b.right, b.bottom],
        })
    })
}

/// Asks the engine for the view. A panel that is open closes first.
pub fn open(request: Request) -> Result<u64> {
    close();
    let serial = NEXT.get();
    NEXT.set(serial + 1);
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        crate::diag::trace(|| format!("side panel {serial}: view ready ok={}", result.is_ok()));
        let controller = result
            .and_then(|_| controller.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER)));
        web::push(web::Event::Panel(Event::Ready(serial, controller)));
        Ok(())
    }));
    crate::memory::unlimit_renderers();
    unsafe { request.env.CreateCoreWebView2Controller(request.owner, &handler) }?;
    SERIAL.set(serial);
    OPEN.with(|o| {
        *o.borrow_mut() = Some(Open {
            serial,
            extension: request.extension.to_string(),
            url: request.url.to_string(),
            script: request.script,
            view: None,
            loaded: false,
            bounds: request.bounds,
        });
    });
    crate::diag::trace(|| format!("side panel {serial}: open for {}", request.extension));
    Ok(serial)
}

/// Destroys the view. True when a panel was open.
pub fn close() -> bool {
    let Some(open) = OPEN.with(|o| o.try_borrow_mut().ok().and_then(|mut o| o.take())) else { return false };
    SERIAL.set(0);
    unsafe {
        if let Some((controller, _)) = &open.view {
            let _ = controller.Close();
        }
    }
    crate::diag::trace(|| format!("side panel {}: closed, view destroyed", open.serial));
    true
}

/// The view asked for by `open` is here: it is wired, and the page loads.
/// The view of a panel that closed since is closed.
pub fn view_ready(serial: u64, result: Result<ICoreWebView2Controller>) -> bool {
    let controller = match result {
        Ok(controller) => controller,
        Err(error) => {
            crate::diag::trace(|| format!("side panel {serial}: no view: {error}"));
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
        // Not the open panel's, or half wired: a view dropped without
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
                    web::push(web::Event::Panel(Event::Message(serial, source, json)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                web::push(web::Event::Panel(Event::Loaded(serial)));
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
                    web::push(web::Event::Panel(Event::NewWindow(serial, take_pwstr(uri), request)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                web::push(web::Event::Panel(Event::Close(serial, Why::PageClosed)));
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
                    web::push(web::Event::Panel(Event::Close(serial, Why::Failed)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        controller.SetBounds(open.bounds)?;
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

/// Moves the view to `bounds` (client pixels of the window). False when
/// no view is open.
pub fn place(bounds: RECT) -> bool {
    OPEN.with(|o| {
        let mut open = o.borrow_mut();
        let Some(open) = open.as_mut() else { return false };
        let same = open.bounds.left == bounds.left
            && open.bounds.top == bounds.top
            && open.bounds.right == bounds.right
            && open.bounds.bottom == bounds.bottom;
        open.bounds = bounds;
        if let Some((controller, _)) = &open.view
            && !same
        {
            unsafe {
                let _ = controller.SetBounds(bounds);
            }
        }
        true
    })
}

/// Loads another page in the open panel (the tab changed and has a panel of
/// its own). The page script of the first page stays.
pub fn navigate(extension: &str, url: &str) -> bool {
    OPEN.with(|o| {
        let mut open = o.borrow_mut();
        let Some(open) = open.as_mut().filter(|o| o.extension == extension) else { return false };
        if open.url == url {
            return true;
        }
        open.url = url.to_string();
        open.loaded = false;
        if let Some((_, view)) = &open.view {
            unsafe {
                let _ = view.Navigate(&HSTRING::from(url));
            }
        }
        true
    })
}

/// The page is in.
pub fn loaded(serial: u64) {
    OPEN.with(|o| {
        if let Some(open) = o.borrow_mut().as_mut().filter(|o| o.serial == serial) {
            open.loaded = true;
        }
    });
}

/// Runs a script in the page of the open panel.
pub fn run(script: &str) {
    if let Some(view) = webview() {
        crate::inject::execute(&view, script);
    }
}

/// The page takes the keyboard.
pub fn focus() {
    let view = OPEN.with(|o| o.borrow().as_ref().and_then(|o| o.view.clone()));
    if let Some((controller, _)) = view {
        unsafe {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/side_panel.rs"]
#[rustfmt::skip]
mod tests;
