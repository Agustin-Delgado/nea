//! What makes a Chrome extension work on the engine's windows and tabs
//! (`extension_shim.js`). Every tab of the engine is a window of its own,
//! of type "popup", and the engine keeps no tab groups: Claude in Chrome
//! stopped at "Failed to create fallback window for session group".
//!
//! Only folders Nea owns (store installs) are changed; a developer's folder
//! is loaded as it is. The service worker becomes `nea-sw.js`, beside the
//! extension's own worker, which loads the shim and then that worker; every
//! page of the extension, in any folder, loads the shim first. Applying it
//! again changes nothing.
//!
//! The shim also tells Nea what the extension sets on its toolbar button
//! (`action_look`) and what fails in it (`extension_errors`).

use std::{fs, path::Path, sync::OnceLock};

use serde_json::Value;
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

pub const SHIM_FILE: &str = "nea-shim.js";
pub const WORKER_FILE: &str = "nea-sw.js";
/// Opened for a click on the button of an extension with no pop-up.
pub const ACTION_PAGE: &str = "nea-action.html";
const ACTION_SCRIPT: &str = "nea-action.js";
const SHIM: &str = include_str!("extension_shim.js");
const ACTION: &str = include_str!("extension_action.js");
const TAG: &str = "<script src=\"/nea-shim.js\"></script>";
/// In the shim, replaced by `token()`.
const TOKEN_SLOT: &str = "__NEA_TOKEN__";
/// In the shim, replaced by `capture::BEAT_EVERY` and
/// `capture::START_AGAIN_EVERY` in milliseconds.
const BEAT_SLOT: &str = "__NEA_BEAT_MS__";
const START_AGAIN_SLOT: &str = "__NEA_START_AGAIN_MS__";
/// A message is late after this: one from a page that slept meanwhile
/// must not take the screen.
const SHOW_WITHIN_MS: u64 = 3000;

/// What `token` is when Windows gives no random bytes. The shim signs with
/// it, so that the extension keeps working, but `parse` refuses every
/// message that carries it: Nea never trusts a key that anybody can know.
const NO_TOKEN: &str = "no-random-key";

/// The secret written into the shim: the key that signs its messages.
/// 128 bits from the system generator (CNG, the one that `crx.rs` uses for
/// its hashes), made once and kept in `extension-key` of the data folder.
/// Pages cannot read the shim (it is not a web-accessible file of the
/// extension), and the key is no more exposed in that file than in the
/// shim itself. It must stay the same between runs: the engine keeps the
/// worker it loaded and does not read the shim again until the extension
/// is reloaded (`apply` says when). A new key for each run left the old
/// key in the worker, and every message was refused.
///
/// If the generator fails (it does not, in practice), the answer is
/// `NO_TOKEN`: no message of the shim is accepted, so the extension cannot
/// show a tab or open a side panel through Nea, and everything else of it
/// works. It is never a guessable key.
pub fn token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| kept_token(&crate::storage::data_dir().join("extension-key"), random_bytes))
}

/// The key kept in `path`; a new one is made and kept when there is none
/// or it is not a key. A key made from no random bytes is never kept.
fn kept_token(path: &Path, draw: impl FnOnce() -> Option<[u8; 16]>) -> String {
    if let Ok(text) = fs::read_to_string(path) {
        let text = text.trim();
        if text.len() == 32 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return text.to_string();
        }
    }
    let text = token_text(draw());
    if text != NO_TOKEN {
        let _ = fs::write(path, &text);
    }
    text
}

fn random_bytes() -> Option<[u8; 16]> {
    let mut bytes = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok().then_some(bytes)
}

fn token_text(bytes: Option<[u8; 16]>) -> String {
    bytes.map_or_else(|| NO_TOKEN.to_string(), |bytes| hex(&bytes))
}

/// What the shim tells Nea through a page (`chrome.webview.postMessage`).
#[derive(Debug, PartialEq)]
pub enum Message {
    /// The page that sent it is the engine's tab with this id.
    Tab(i64),
    /// Show the engine's tab with this id: the extension acts on it, and a
    /// tab out of sight draws nothing.
    Show(i64),
    /// The extension asks for something of its side panel (`side_panel`):
    /// open or close it, set its options, or set what its button does.
    SidePanel { extension: String, op: crate::side_panel::Op },
    /// The extension starts a sign-in window (`web_auth`).
    Auth { extension: String, flow: i64, op: crate::web_auth::Op },
    /// The extension with this id called `action.openPopup()`: Nea opens
    /// its pop-up bubble.
    Popup(String),
    /// A page of the extension starts a recording of a tab, a window or the
    /// screen, still records, or ended its last one (`capture`). The text
    /// is the name of that page: random, one for each page load.
    Capture(String, crate::capture::Told),
    /// The extension changed the look of its toolbar button, for all tabs
    /// or for the engine tab `tab`. `via`: the message came through the
    /// page of that engine tab. `url`: the address of `tab`, when the
    /// extension can see it and no page of the tab could tell.
    Look {
        extension: String,
        tab: Option<i64>,
        via: Option<i64>,
        url: Option<String>,
        change: crate::action_look::Change,
    },
    /// Something failed in the extension.
    Failed { extension: String, error: crate::extension_errors::Reported },
    /// The extension opens, changes or closes one of its pop-up windows
    /// (`windows.create({type: 'popup'})`). `id` is the number its shim
    /// chose for the window.
    Window { extension: String, id: i64, op: crate::popup_window::Op },
}

/// HMAC-SHA-256 (RFC 2104) of `message` with `key`.
pub fn hmac(key: &[u8], message: &[u8]) -> Option<[u8; 32]> {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&crate::crx::sha256(&[key])?);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner_pad: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    let outer_pad: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();
    let inner = crate::crx::sha256(&[&inner_pad, message])?;
    crate::crx::sha256(&[&outer_pad, &inner])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A message of the shim: `{"nea": <HMAC of body>, "body": "<json>"}`.
/// The page it goes through sees it but cannot make or change one: it has
/// no key. Read with the secret `token` at `now_ms` (since 1970, as the
/// page's clock); an old one is not taken.
pub fn parse(json: &str, token: &str, now_ms: u64) -> Option<Message> {
    if token == NO_TOKEN {
        return None;
    }
    let value: Value = serde_json::from_str(json).ok()?;
    let mac = value.get("nea")?.as_str()?;
    let body = value.get("body")?.as_str()?;
    if hex(&hmac(token.as_bytes(), body.as_bytes())?) != mac {
        return None;
    }
    let body: Value = serde_json::from_str(body).ok()?;
    let at = body.get("at")?.as_u64()?;
    if now_ms.abs_diff(at) > SHOW_WITHIN_MS {
        return None;
    }
    let extension = || body.get("ext").and_then(Value::as_str).filter(|id| is_extension_id(id)).map(str::to_string);
    if let Some(look) = body.get("look") {
        return Some(Message::Look {
            extension: extension()?,
            tab: look.get("tab").and_then(Value::as_i64),
            via: body.get("via").and_then(Value::as_i64),
            url: look.get("url").and_then(Value::as_str).filter(|url| url.len() <= 4096).map(str::to_string),
            change: crate::action_look::parse(look)?,
        });
    }
    if let Some(window) = body.get("window") {
        let extension = extension()?;
        let (id, op) = crate::popup_window::parse_op(window, &extension)?;
        return Some(Message::Window { extension, id, op });
    }
    if let Some(error) = body.get("error") {
        return Some(Message::Failed { extension: extension()?, error: crate::extension_errors::parse(error)? });
    }
    if let Some(tab) = body.get("tab").and_then(Value::as_i64) {
        return Some(Message::Tab(tab));
    }
    if let Some(panel) = body.get("sidePanel") {
        return Some(Message::SidePanel { extension: extension()?, op: crate::side_panel::parse_op(panel)? });
    }
    if let Some(auth) = body.get("auth") {
        let (flow, op) = crate::web_auth::parse_op(auth)?;
        return Some(Message::Auth { extension: extension()?, flow, op });
    }
    if let Some(id) = body.get("popup").and_then(Value::as_str) {
        return is_extension_id(id).then(|| Message::Popup(id.to_string()));
    }
    if let Some(told) = body.get("capture").and_then(Value::as_str) {
        let page = body.get("page").and_then(Value::as_str).filter(|page| is_page_name(page))?;
        return Some(Message::Capture(page.to_string(), crate::capture::Told::from_name(told)?));
    }
    Some(Message::Show(body.get("show")?.as_i64()?))
}

/// An extension id as the engine writes it: 32 letters from a to p.
pub fn is_extension_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// The name the shim gives to a page that records: letters, digits and
/// "-", not long.
fn is_page_name(text: &str) -> bool {
    (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A path of the manifest as a path in the folder, with "/" between its
/// parts: no query, no fragment, and never a path out of the folder.
pub fn inside_path(path: &str) -> Option<String> {
    let path = path.split(['?', '#']).next()?.replace('\\', "/");
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let inside = !parts.is_empty() && parts.iter().all(|part| *part != ".." && !part.contains(':'));
    inside.then(|| parts.join("/"))
}

/// The worker that loads the shim, then the extension's `original` worker
/// (a path in the folder). A failure of the shim does not stop the worker
/// of the extension, and a failure of that worker is told to the shim
/// before the engine gets it (`__neaWorkerFailed`: Settings shows it). A
/// module worker has no way to catch either: the shim catches its own.
pub fn worker_source(original: &str, module: bool) -> String {
    if module {
        format!("import '/{SHIM_FILE}';\nimport '/{original}';\n")
    } else {
        format!(
            "try {{\n  importScripts('/{SHIM_FILE}');\n}} catch (e) {{}}\ntry {{\n  importScripts('/{original}');\n}} catch (e) {{\n  try {{\n    self.__neaWorkerFailed(e);\n  }} catch (_) {{}}\n  throw e;\n}}\n"
        )
    }
}

/// The worker that a wrapper made by `worker_source` loads: the last
/// address in it.
fn wrapped_worker(wrapper: &str) -> Option<String> {
    let mut found = None;
    for part in wrapper.split('\'').skip(1).step_by(2) {
        if part != format!("/{SHIM_FILE}") {
            found = inside_path(part);
        }
    }
    found
}

/// Where the wrapper of the worker `original` goes: beside it. A worker
/// resolves `importScripts("rules.js")` and `fetch("data.json")` from its
/// own address, so a wrapper at the top of the folder sent a worker in
/// `data/` to `/rules.js` ("I don't care about cookies" did not start).
fn wrapper_path(original: &str) -> String {
    match original.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{WORKER_FILE}"),
        None => WORKER_FILE.to_string(),
    }
}

/// What `apply` does for the worker of a manifest.
#[derive(Debug, PartialEq, Eq)]
pub struct Worker {
    /// The manifest with the wrapper as its worker; `None` when it names
    /// the wrapper already.
    pub manifest: Option<String>,
    /// The wrapper, as a path in the folder, and its text.
    pub wrapper: String,
    pub source: String,
    /// The extension's own worker.
    pub original: String,
    /// A wrapper of an older Nea, in another place: deleted.
    pub old_wrapper: Option<String>,
}

/// The worker of `manifest` wrapped; `None` when it has no service worker.
/// `read` gives the text of a file of the folder: a manifest that names a
/// wrapper already has its own worker in that wrapper.
pub fn with_worker(manifest: &str, read: &dyn Fn(&str) -> Option<String>) -> Result<Option<Worker>, String> {
    let mut value: Value = serde_json::from_str(manifest).map_err(|e| format!("manifest.json is not valid: {e}"))?;
    let Some(background) = value.get_mut("background").and_then(Value::as_object_mut) else { return Ok(None) };
    let Some(named) = background.get("service_worker").and_then(Value::as_str).and_then(inside_path) else {
        return Ok(None);
    };
    let wrapped = named.rsplit('/').next() == Some(WORKER_FILE);
    let original = if wrapped {
        read(&named).as_deref().and_then(wrapped_worker).ok_or("the worker wrapper names no worker")?
    } else {
        named.clone()
    };
    let module = background.get("type").and_then(Value::as_str) == Some("module");
    let wrapper = wrapper_path(&original);
    let manifest = if named == wrapper {
        None
    } else {
        background.insert("service_worker".into(), Value::String(wrapper.clone()));
        Some(serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?)
    };
    let old_wrapper = (wrapped && named != wrapper).then_some(named);
    Ok(Some(Worker { manifest, source: worker_source(&original, module), wrapper, original, old_wrapper }))
}

/// A manifest of version 2 with the shim as the first of its background
/// scripts; `None` when it has none or has the shim already. Its
/// background page, as every page, gets the tag.
pub fn with_background_script(manifest: &str) -> Option<String> {
    let mut value: Value = serde_json::from_str(manifest).ok()?;
    let scripts = value.get_mut("background")?.get_mut("scripts")?.as_array_mut()?;
    if scripts.is_empty() || scripts.iter().any(|s| s.as_str().and_then(inside_path).as_deref() == Some(SHIM_FILE)) {
        return None;
    }
    scripts.insert(0, Value::String(SHIM_FILE.into()));
    serde_json::to_string_pretty(&value).ok()
}

/// Where a tag goes in a page: after the start tag `name`, when the page
/// has one ("<head>", not "<header>").
fn after_tag(lower: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let start = from + found;
        let rest = &lower[start + name.len()..];
        if rest.starts_with(|c: char| c == '>' || c == '/' || c.is_ascii_whitespace()) {
            return rest.find('>').map(|end| start + name.len() + end + 1);
        }
        from = start + name.len();
    }
    None
}

/// A page with the shim as its first script: in its head, else after
/// `<html>`, else after its doctype (a script before the doctype puts the
/// page in quirks mode), else first.
pub fn with_tag(html: &str) -> Option<String> {
    if html.contains(TAG) {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    let at = after_tag(&lower, "<head")
        .or_else(|| after_tag(&lower, "<html"))
        .or_else(|| after_tag(&lower, "<!doctype"))
        .unwrap_or(0);
    Some(format!("{}{TAG}{}", &html[..at], &html[at..]))
}

/// The sandboxed pages of `manifest`: they have no `chrome` API and an
/// origin of their own, so the shim is of no use in them.
fn sandbox_pages(manifest: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(manifest) else { return Vec::new() };
    let pages = value.get("sandbox").and_then(|s| s.get("pages")).and_then(Value::as_array);
    pages.map(|list| list.iter().filter_map(|p| p.as_str().and_then(inside_path)).collect()).unwrap_or_default()
}

/// Folders deeper than this, pages past this count and pages larger than
/// this are left as they are: a package is not trusted to be small.
const MAX_DEPTH: usize = 12;
const MAX_PAGES: usize = 2000;
const MAX_PAGE_BYTES: u64 = 8 * 1024 * 1024;

/// The pages of the folder (".html", ".htm"), as paths in it.
fn pages(folder: &Path) -> Vec<String> {
    fn walk(root: &Path, inside: &str, depth: usize, found: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(if inside.is_empty() { root.to_path_buf() } else { root.join(inside) }) else {
            return;
        };
        for entry in entries.flatten() {
            if found.len() >= MAX_PAGES {
                return;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            let path = if inside.is_empty() { name.clone() } else { format!("{inside}/{name}") };
            if kind.is_dir() {
                // The store's own folder and the messages hold no pages.
                if depth < MAX_DEPTH && name != "_metadata" && name != "_locales" {
                    walk(root, &path, depth + 1, found);
                }
            } else if kind.is_file()
                && Path::new(&name)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
                && entry.metadata().is_ok_and(|m| m.len() <= MAX_PAGE_BYTES)
            {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, "", 0, &mut found);
    found.sort();
    found
}

/// The shim with its slots filled.
fn shim_source(token: &str) -> String {
    SHIM.replace(TOKEN_SLOT, token)
        .replace(BEAT_SLOT, &crate::capture::BEAT_EVERY.as_millis().to_string())
        .replace(START_AGAIN_SLOT, &crate::capture::START_AGAIN_EVERY.as_millis().to_string())
}

/// Puts the shim in an extension folder. The shim file is written each
/// time, so a new Nea brings its new shim. True when a file changed: the
/// engine reads the files only when it loads the extension, so it must
/// load it again.
pub fn apply(folder: &Path) -> Result<bool, String> {
    let changed = std::cell::Cell::new(false);
    let write = |name: &str, text: &str| -> Result<(), String> {
        let path = folder.join(name);
        if fs::read_to_string(&path).ok().as_deref() == Some(text) {
            return Ok(());
        }
        changed.set(true);
        fs::write(&path, text).map_err(|e| format!("cannot write {name}: {e}"))
    };
    let manifest_path = folder.join("manifest.json");
    let mut manifest = fs::read_to_string(&manifest_path).map_err(|e| format!("cannot read manifest.json: {e}"))?;
    write(SHIM_FILE, &shim_source(token()))?;
    write(ACTION_SCRIPT, ACTION)?;
    write(ACTION_PAGE, "<!doctype html><meta charset=utf-8><script src=\"/nea-action.js\"></script>")?;
    if let Some(worker) = with_worker(&manifest, &|path| fs::read_to_string(folder.join(path)).ok())? {
        write(&worker.wrapper, &worker.source)?;
        if let Some(text) = worker.manifest {
            write("manifest.json", &text)?;
            manifest = text;
        }
        if let Some(old) = worker.old_wrapper {
            let _ = fs::remove_file(folder.join(old));
        }
    }
    if let Some(text) = with_background_script(&manifest) {
        write("manifest.json", &text)?;
        manifest = text;
    }
    // Every page of the extension, in any folder: its pop-up, its options,
    // its side panel, its offscreen documents and the frames it puts in
    // sites. Without the shim a page sees the windows of the engine, and
    // gets the messages of this file. The tag names the shim from the top
    // of the folder, so it is right at any depth.
    let sandboxed = sandbox_pages(&manifest);
    for page in pages(folder) {
        if page == ACTION_PAGE || sandboxed.contains(&page) {
            continue;
        }
        let path = folder.join(&page);
        if let Some(html) = fs::read_to_string(&path).ok().and_then(|html| with_tag(&html)) {
            changed.set(true);
            let _ = fs::write(&path, html);
        }
    }
    Ok(changed.get())
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/extension_shim.rs"]
#[rustfmt::skip]
mod tests;

/// How long a request to show a tab that Nea does not know yet stays
/// good. A new tab tells its id when its page has loaded; a slow page can
/// take some seconds. Later than that, the person has moved on.
pub const SHOW_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Whether a request to show a tab, made at `asked`, is still good at `now`.
pub fn show_still_wanted(asked: std::time::Instant, now: std::time::Instant) -> bool {
    now.saturating_duration_since(asked) <= SHOW_WAIT
}
