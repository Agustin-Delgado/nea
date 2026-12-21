//! Tabs that stay awake while a page of an extension records a tab, a
//! window or the screen (`getUserMedia` with a desktop source,
//! `getDisplayMedia`, `tabCapture`).
//!
//! The engine draws a view only while it is visible. In Chrome a hidden tab
//! that is recorded is drawn on; here each tab is a view of its own, and a
//! hidden view gives no frame: the recording does not start ("Timeout
//! starting video source"), or it stops at the last frame when the person
//! goes to another tab. A parked view (`memory::parked_bounds`) gives frames
//! 1 pixel high.
//!
//! The shim of the extension (`extension_shim.js`) tells when a recording
//! starts, that it goes on, and when it ends. While one is live:
//!
//! - The tab of the page that records is not lowered, suspended or
//!   discarded.
//! - The recorded tab is found: the engine tells its page that it is
//!   visible (`document.visibilityState`) while its view is hidden. Each
//!   hidden view is asked (a suspended page answers too, and stays
//!   suspended), and the one that says "visible" is the recorded tab. It
//!   wakes and is shown again out of the window at its full size
//!   (`out_of_window`), so that the engine draws it, and it is not lowered,
//!   suspended or discarded.
//!
//! All other tabs sleep as always. When the last recording ends, the
//! recorded tab is hidden again and sleeps as any other tab.
//!
//! A recording of a window or of the screen needs no tab drawn: no hidden
//! view says "visible", and only the page that records stays awake.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;

/// What the shim says about the recordings of one page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The page starts a recording (before the engine is asked).
    Start,
    /// The page still records. Sent every `BEAT_EVERY`.
    Live,
    /// No recording of the page is left.
    End,
}

impl Told {
    pub fn from_name(name: &str) -> Option<Told> {
        match name {
            "start" => Some(Told::Start),
            "live" => Some(Told::Live),
            "end" => Some(Told::End),
            _ => None,
        }
    }
}

/// How often the shim says that its page still records. The engine lets a
/// timer of a page out of sight for more than 5 minutes run only one time
/// each minute, so the real time between two can be 60 s.
pub const BEAT_EVERY: Duration = Duration::from_secs(20);

/// A recording that said nothing for this long is over: its page went away
/// with no word (an offscreen document closed, the extension was turned
/// off, its process died). More than two of the slowest beats.
pub const EXPIRES_AFTER: Duration = Duration::from_secs(150);

/// While a call that starts a recording has no answer yet, the shim says
/// "start" again this often: the person can take any time to pick a tab in
/// the engine's list, and the questions of `ASK_AT` start again each time.
pub const START_AGAIN_EVERY: Duration = Duration::from_secs(3);

/// When the hidden views are asked whether they are recorded: these times
/// after a recording starts, and after a view is hidden while one is live
/// (the recorded tab can be the one on screen). The engine waits
/// approximately 10 s for the first frame of a recorded tab; a tab found
/// in the first second gives it in time. Not at once: the page of a view
/// just hidden can still say that it is visible.
pub const ASK_AT: [Duration; 6] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

/// While a recording is live, this often: the recordings that said nothing
/// end (`EXPIRES_AFTER`), and a recorded view out of sight follows the size
/// of the window.
pub const CHECK_EVERY: Duration = Duration::from_secs(5);

/// One page that records.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    /// The name the shim gave to its page: random, one for each page load.
    page: String,
    /// The tab of the page, when the page itself told Nea. `None` when the
    /// word came through another page (an offscreen document has no view).
    tab: Option<u64>,
    beat: Instant,
}

/// What a word of the shim changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// A recording started: ask the hidden views.
    Started,
    /// One recording ended and others are live: the recorded tabs must be
    /// found again.
    FewerSources,
    /// The last recording ended.
    Ended,
}

/// The recordings that are live, and the tabs they record.
#[derive(Debug, Default)]
pub struct Captures {
    sources: Vec<Source>,
    /// The recorded tabs, as found.
    targets: Vec<u64>,
    /// The questions that are left: since when `ASK_AT` counts, and which
    /// of its times comes next.
    asking: Option<(Instant, usize)>,
}

impl Captures {
    pub fn live(&self) -> bool {
        !self.sources.is_empty()
    }

    /// The shim of `page` said `told`. `tab` is the tab of that page, when
    /// the page itself sent the word.
    pub fn told(&mut self, page: &str, tab: Option<u64>, told: Told, now: Instant) -> Change {
        let at = self.sources.iter().position(|s| s.page == page);
        match (told, at) {
            (Told::End, Some(at)) => {
                self.sources.remove(at);
                self.fewer(now)
            }
            (Told::End, None) => Change::Nothing,
            (_, Some(at)) => {
                self.sources[at].beat = now;
                if told == Told::Start {
                    // One more recording of the same page, or the same
                    // call still waits for its answer.
                    self.asking = Some((now, 0));
                    return Change::Started;
                }
                Change::Nothing
            }
            // A beat of a recording that Nea does not know (it expired, or
            // its start was lost) starts it again.
            (_, None) => {
                self.sources.push(Source { page: page.to_string(), tab, beat: now });
                self.asking = Some((now, 0));
                Change::Started
            }
        }
    }

    /// A tab closed, lost its view or loaded another page: its recordings
    /// are over, and it is no longer a recorded tab.
    pub fn tab_gone(&mut self, tab: u64, now: Instant) -> Change {
        self.targets.retain(|t| *t != tab);
        let before = self.sources.len();
        self.sources.retain(|s| s.tab != Some(tab));
        if self.sources.len() == before { Change::Nothing } else { self.fewer(now) }
    }

    /// The recordings that said nothing for `EXPIRES_AFTER` are over.
    pub fn expire(&mut self, now: Instant) -> Change {
        let before = self.sources.len();
        self.sources.retain(|s| now.saturating_duration_since(s.beat) < EXPIRES_AFTER);
        if self.sources.len() == before { Change::Nothing } else { self.fewer(now) }
    }

    fn fewer(&mut self, now: Instant) -> Change {
        if self.sources.is_empty() {
            self.asking = None;
            Change::Ended
        } else {
            self.asking = Some((now, 0));
            Change::FewerSources
        }
    }

    /// The recorded tabs. Emptied by `take_targets`.
    pub fn targets(&self) -> &[u64] {
        &self.targets
    }

    pub fn is_target(&self, tab: u64) -> bool {
        self.targets.contains(&tab)
    }

    /// A hidden view said that it is visible: it is recorded. False when
    /// no recording is live or the tab is known already.
    pub fn found(&mut self, tab: u64) -> bool {
        if !self.live() || self.is_target(tab) {
            return false;
        }
        self.targets.push(tab);
        true
    }

    /// The recorded tabs are no longer known (a recording ended).
    pub fn take_targets(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.targets)
    }

    /// Whether the tab stays awake: its page records, or it is recorded.
    pub fn keeps(&self, tab: u64) -> bool {
        self.live() && (self.is_target(tab) || self.sources.iter().any(|s| s.tab == Some(tab)))
    }

    /// A view was hidden while a recording is live: it can be the recorded
    /// tab (picked while it was on screen), so the questions start again.
    pub fn view_hidden(&mut self, now: Instant) {
        if self.live() {
            self.asking = Some((now, 0));
        }
    }

    /// Whether the hidden views are asked now: a time of `ASK_AT` came.
    /// Each time is told once.
    pub fn ask_due(&mut self, now: Instant) -> bool {
        let Some((since, next)) = self.asking else { return false };
        let passed = now.saturating_duration_since(since);
        let done = ASK_AT.iter().filter(|at| **at <= passed).count();
        if done <= next {
            return false;
        }
        self.asking = (done < ASK_AT.len()).then_some((since, done));
        self.live()
    }

    /// How long until the next tick (a question or a check), or `None`
    /// when no recording is live.
    pub fn tick_in(&self, now: Instant) -> Option<Duration> {
        if !self.live() {
            return None;
        }
        let ask = self.asking.map(|(since, next)| (since + ASK_AT[next]).saturating_duration_since(now));
        Some(ask.map_or(CHECK_EVERY, |ask| ask.min(CHECK_EVERY)).max(TICK_AT_LEAST))
    }
}

/// The shortest wait of the timer.
const TICK_AT_LEAST: Duration = Duration::from_millis(10);

/// Asked of a hidden view: the engine says "visible" to the page of a view
/// that is recorded.
pub const ASK_SCRIPT: &str = "document.visibilityState";

/// Whether the answer to `ASK_SCRIPT` (JSON) says that the page is visible.
pub fn says_visible(json: &str) -> bool {
    json.trim() == "\"visible\""
}

/// Where a recorded view is while its tab is out of sight: above the
/// window's client area, where the system clips it away, at its full size.
/// The engine draws it there, and the recording gets its frames.
pub fn out_of_window(bounds: RECT) -> RECT {
    let width = (bounds.right - bounds.left).max(1);
    let height = (bounds.bottom - bounds.top).max(1);
    RECT { left: 0, top: -OFFSET - height, right: width, bottom: -OFFSET }
}

/// How far above the client area the lower edge of a recorded view is.
const OFFSET: i32 = 1000;

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/capture.rs"]
#[rustfmt::skip]
mod tests;
