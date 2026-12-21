//! What fails in each extension, for the extensions page of Settings: the
//! worker that does not start, an uncaught exception, a promise refused
//! with no handler, `console.error`, a load that the engine refuses, and a
//! call of an API that Nea does not have.
//!
//! The shim of the extension tells them (`extension_shim.js`, "errors"):
//! it listens to the `error` and `unhandledrejection` events and wraps
//! `console.error` in the worker and in each page. Nea keeps no debugger
//! session open for this: a session for each extension costs memory and
//! keeps its worker awake, and the shim is there already.
//!
//! A short list for each extension, in memory only: nothing is written to
//! disk, and the list is empty again at the next start.

use std::collections::HashMap;

use serde_json::Value;

/// The errors kept for one extension. Past it, the oldest go.
pub const MAX_ERRORS: usize = 50;
const MAX_TEXT_CHARS: usize = 600;
const MAX_FILE_CHARS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The engine did not load the extension (`AddBrowserExtension`).
    Load,
    /// The worker failed at its start.
    Start,
    Exception,
    Rejection,
    Console,
    /// A call of an API that Nea does not have.
    Api,
}

impl Kind {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "start" => Kind::Start,
            "exception" => Kind::Exception,
            "rejection" => Kind::Rejection,
            "console" => Kind::Console,
            "api" => Kind::Api,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Load => "Not loaded",
            Kind::Start => "Worker did not start",
            Kind::Exception => "Uncaught exception",
            Kind::Rejection => "Unhandled rejection",
            Kind::Console => "console.error",
            Kind::Api => "Not supported",
        }
    }
}

/// One error as it is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reported {
    pub kind: Kind,
    pub text: String,
    /// The file of the extension, as a path in its folder, and the line.
    pub file: Option<String>,
    pub line: Option<u32>,
    /// From the worker; else from a page.
    pub worker: bool,
    /// How many times since the last message.
    pub count: u32,
}

/// One error as it is kept: the same error again only adds to `count`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub text: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub worker: bool,
    pub count: u32,
    /// The last time, in seconds since 1970.
    pub last: u64,
}

impl Entry {
    /// "background.js:120", "worker" or "page".
    pub fn place(&self) -> String {
        match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{file}:{line}"),
            (Some(file), None) => file.clone(),
            _ if self.kind == Kind::Load => String::new(),
            _ if self.worker => "worker".to_string(),
            _ => "page".to_string(),
        }
    }
}

fn cut(text: &str, chars: usize) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.trim();
    if clean.chars().count() <= chars {
        return clean.to_string();
    }
    let mut short: String = clean.chars().take(chars - 1).collect();
    short.push('…');
    short
}

/// A file that Nea adds to the extension (the wrapper of the worker, the
/// shim): an error is never the extension's own there.
fn is_nea_file(file: &str) -> bool {
    let name = file.split(['?', '#']).next().unwrap_or(file).rsplit('/').next().unwrap_or(file);
    name == crate::extension_shim::WORKER_FILE || name == crate::extension_shim::SHIM_FILE
}

/// The `error` part of a message of the shim. Every text is cut: the shim
/// is trusted no more than the extension it runs in.
pub fn parse(error: &Value) -> Option<Reported> {
    let kind = Kind::from_name(error.get("kind")?.as_str()?)?;
    let text = cut(error.get("text")?.as_str()?, MAX_TEXT_CHARS);
    if text.is_empty() {
        return None;
    }
    let file = error
        .get("file")
        .and_then(Value::as_str)
        .map(|f| cut(f, MAX_FILE_CHARS))
        .filter(|f| !f.is_empty() && !is_nea_file(f));
    // A line with no file says nothing.
    let line = error
        .get("line")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0 && file.is_some());
    Some(Reported {
        kind,
        text,
        file,
        line,
        worker: error.get("where").and_then(Value::as_str) == Some("worker"),
        count: error.get("count").and_then(Value::as_u64).map_or(1, |n| n.clamp(1, 1_000_000) as u32),
    })
}

/// The errors of every extension, by the id that the engine gives it.
#[derive(Debug, Default)]
pub struct Errors {
    lists: HashMap<String, Vec<Entry>>,
}

impl Errors {
    /// Keeps one error of `extension`, told at `now` (seconds since 1970).
    pub fn add(&mut self, extension: &str, error: Reported, now: u64) {
        let list = self.lists.entry(extension.to_string()).or_default();
        let same = list
            .iter()
            .position(|e| e.kind == error.kind && e.text == error.text && e.file == error.file && e.line == error.line);
        match same {
            Some(at) => {
                // The newest is last.
                let mut entry = list.remove(at);
                entry.count = entry.count.saturating_add(error.count);
                entry.last = now;
                list.push(entry);
            }
            None => {
                if list.len() >= MAX_ERRORS {
                    list.remove(0);
                }
                list.push(Entry {
                    kind: error.kind,
                    text: error.text,
                    file: error.file,
                    line: error.line,
                    worker: error.worker,
                    count: error.count,
                    last: now,
                });
            }
        }
    }

    /// The engine did not load the extension: `why` is its own text.
    pub fn add_load(&mut self, extension: &str, why: &str, now: u64) {
        let error = Reported {
            kind: Kind::Load,
            text: cut(why, MAX_TEXT_CHARS),
            file: None,
            line: None,
            worker: false,
            count: 1,
        };
        self.add(extension, error, now);
    }

    /// The errors of `extension`, the oldest first.
    pub fn of(&self, extension: &str) -> &[Entry] {
        self.lists.get(extension).map_or(&[], Vec::as_slice)
    }

    pub fn count(&self, extension: &str) -> usize {
        self.of(extension).len()
    }

    /// "Clear", and an extension that is removed or loads again.
    pub fn clear(&mut self, extension: &str) {
        self.lists.remove(extension);
    }
}

/// "14:03:27" of a time in seconds since 1970, with the offset of the
/// local time in seconds.
pub fn clock(at: u64, offset_secs: i64) -> String {
    let local = (at as i64 + offset_secs).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", local / 3600, local / 60 % 60, local % 60)
}

/// One error on one line: "14:03:27  Uncaught exception  x is not defined
/// (background.js:120)  ×3".
pub fn line(entry: &Entry, offset_secs: i64) -> String {
    let mut text = format!("{}  {}: {}", clock(entry.last, offset_secs), entry.kind.label(), entry.text);
    let place = entry.place();
    if !place.is_empty() {
        text.push_str(&format!("  ({place})"));
    }
    if entry.count > 1 {
        text.push_str(&format!("  ×{}", entry.count));
    }
    text
}

/// The whole of one error, for the box under the list: its text, then
/// where it happened and when. Lines end with CR LF, as an edit control
/// wants them.
pub fn detail(entry: &Entry, offset_secs: i64) -> String {
    let mut text = entry.text.clone();
    let side = if entry.worker { "service worker" } else { "page" };
    match (&entry.file, entry.line) {
        (Some(file), Some(line)) => text.push_str(&format!("\r\n\r\nSource: {file}, line {line} ({side})")),
        (Some(file), None) => text.push_str(&format!("\r\n\r\nSource: {file} ({side})")),
        // A load that failed has no side: it never ran.
        (None, _) if entry.kind != Kind::Load => text.push_str(&format!("\r\n\r\nFile not told ({side})")),
        (None, _) => text.push_str("\r\n"),
    }
    let times = if entry.count > 1 { format!("{} times, last", entry.count) } else { "once, at".to_string() };
    text.push_str(&format!("\r\n{}: {times} {}", entry.kind.label(), clock(entry.last, offset_secs)));
    text
}

/// The list as text, for "Copy": the name of the extension, then one line
/// for each error, the newest first.
pub fn copy_text(name: &str, version: &str, entries: &[Entry], offset_secs: i64) -> String {
    let mut text = format!("{name} {version}").trim().to_string();
    text.push_str(&format!(" — {} error(s)\r\n", entries.len()));
    for entry in entries.iter().rev() {
        text.push_str(&line(entry, offset_secs));
        text.push_str("\r\n");
    }
    text
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/extension_errors.rs"]
#[rustfmt::skip]
mod tests;
