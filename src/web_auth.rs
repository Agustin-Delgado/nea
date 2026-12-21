//! `chrome.identity.launchWebAuthFlow`: a sign-in window that ends when the
//! page goes to the extension's redirect address, `https://<id>.chromiumapp.org/…`.
//!
//! Nothing listens on that address and the network is never asked for it.
//! The window is a pop-up window (`popup_window`); its navigations are
//! watched, and the first one to the redirect address is cancelled, the
//! window is closed and the extension gets the whole address (the fragment
//! included). This file is the pure part: what the shim asks for, which
//! address ends a flow, and what the extension is told.

use std::time::Duration;

use serde_json::Value;

/// The size of the sign-in window, in CSS pixels: the size of the window of
/// a sign-in page (Google, GitHub, Microsoft), as Chrome opens it.
pub const WIDTH: f64 = 520.0;
pub const HEIGHT: f64 = 700.0;

/// How long a flow that is not interactive waits for the redirect when the
/// extension names no limit, and the longest it waits.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
pub const MAX_TIMEOUT: Duration = Duration::from_secs(120);

/// The words of Chrome for the end of a flow that did not give an address.
pub const DENIED: &str = "The user did not approve access.";
pub const NEEDS_USER: &str = "User interaction required.";
pub const NOT_LOADED: &str = "Authorization page could not be loaded.";

/// The longest address of a sign-in page that is accepted.
const MAX_URL: usize = 4096;

/// Whether `url` is the redirect address of `extension`: `https`, the host
/// `<id>.chromiumapp.org`, and a path that starts at its root. Case does
/// not matter in the scheme and the host.
pub fn is_redirect(url: &str, extension: &str) -> bool {
    let Some(rest) = url.get(..8).filter(|scheme| scheme.eq_ignore_ascii_case("https://")).map(|_| &url[8..]) else {
        return false;
    };
    let host = format!("{extension}.chromiumapp.org");
    let Some(head) = rest.get(..host.len()).filter(|head| head.eq_ignore_ascii_case(&host)) else { return false };
    let after = &rest[head.len()..];
    after.is_empty() || after.starts_with(['/', '?', '#'])
}

/// What the shim asks for (`{"auth": {"op": "start", …}}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub url: String,
    pub interactive: bool,
    /// Not interactive: the page is done when it has loaded without going to
    /// the redirect address, and the flow fails then.
    pub abort_on_load: bool,
    pub timeout: Duration,
}

/// What the shim asks for in a flow: its number (the shim chooses it, and it
/// is below zero, so no window of `windows.create` has it) and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Start(Start),
}

/// The address of a page that a flow may open: http or https, nothing else
/// (never a `data:` page, a file or a page of an extension).
pub fn url_allowed(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    url.len() <= MAX_URL
        && (lower.starts_with("https://") || lower.starts_with("http://"))
        && !url.chars().any(char::is_control)
}

/// The request of the shim: the number of the flow and what to do.
pub fn parse_op(value: &Value) -> Option<(i64, Op)> {
    let id = value.get("id")?.as_i64().filter(|id| *id < 0)?;
    match value.get("op")?.as_str()? {
        "start" => {
            let url = value.get("url")?.as_str().filter(|url| url_allowed(url))?.to_string();
            let timeout = value
                .get("timeoutMs")
                .and_then(Value::as_f64)
                .filter(|ms| ms.is_finite() && *ms > 0.0)
                .map_or(DEFAULT_TIMEOUT, |ms| Duration::from_millis(ms as u64).min(MAX_TIMEOUT));
            Some((
                id,
                Op::Start(Start {
                    url,
                    interactive: value.get("interactive").and_then(Value::as_bool).unwrap_or(false),
                    abort_on_load: value.get("abortOnLoad").and_then(Value::as_bool).unwrap_or(true),
                    timeout,
                }),
            ))
        }
        _ => None,
    }
}

/// How a flow ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The page went to the redirect address: the whole address.
    Url(String),
    Error(&'static str),
}

/// The query of `nea-action.html` that gives the extension the end of flow
/// `flow` (`extension_action.js`).
pub fn action_query(flow: i64, outcome: &Outcome) -> String {
    use crate::omnibox::encode_query;
    match outcome {
        Outcome::Url(url) => format!("auth={flow}&result={}", encode_query(url)),
        Outcome::Error(text) => format!("auth={flow}&error={}", encode_query(text)),
    }
}

/// What the end of a page load means for a flow. A flow that is not
/// interactive fails at the load of a page that did not redirect, when it
/// asked for that; a page that failed to load is an error that the person
/// does not see. An interactive flow goes on: the window shows the page
/// (the first load shows the window), or the error page of the engine.
pub fn on_loaded(interactive: bool, abort_on_load: bool, ok: bool) -> Option<Outcome> {
    match (interactive, abort_on_load, ok) {
        (false, _, false) => Some(Outcome::Error(NOT_LOADED)),
        (false, true, true) => Some(Outcome::Error(NEEDS_USER)),
        _ => None,
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/web_auth.rs"]
#[rustfmt::skip]
mod tests;
