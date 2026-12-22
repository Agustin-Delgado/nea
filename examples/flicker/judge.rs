//! Says what each frame of a change was, and which of them a person sees as
//! an error.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::capture::{Code, Frame, GRID, Look};

/// What a frame showed in the page area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The page that was there before the change.
    Old,
    /// A page that a burst of changes went through.
    Between,
    /// The new page, standing still: its picture.
    Picture,
    /// The new page, alive.
    Live,
    /// A part of the new page only.
    Part,
    /// One colour, no page.
    Empty,
    Black,
    White,
    /// No page can be read, and it is not one colour.
    Unknown,
    /// A page that has no place in this change.
    Wrong,
    /// Two pages at once, one over the other.
    Mixed,
    /// The old page again, after the new one was on screen.
    Back,
    /// A black strip from side to side, with a page in the rest.
    Strip,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Old => "old",
            Kind::Between => "between",
            Kind::Picture => "picture",
            Kind::Live => "live",
            Kind::Part => "part",
            Kind::Empty => "empty",
            Kind::Black => "black",
            Kind::White => "white",
            Kind::Unknown => "unknown",
            Kind::Wrong => "wrong",
            Kind::Mixed => "mixed",
            Kind::Back => "back",
            Kind::Strip => "strip",
        }
    }

    pub fn bad(self) -> bool {
        !matches!(self, Kind::Old | Kind::Between | Kind::Picture | Kind::Live)
    }
}

/// What a change is expected to do.
#[derive(Clone, Default)]
pub struct Change {
    /// The pages on screen before.
    pub old: Vec<u32>,
    /// The pages that a burst goes through, in order.
    pub through: Vec<u32>,
    /// The pages on screen after, each with its three codes.
    pub new: Vec<u32>,
    /// Nothing of the new page exists yet: an area with no page is right
    /// until it draws, unless it is black or white.
    pub loading: bool,
    /// The page that the person leaves did not come yet: one plain colour is
    /// what it looks like, until the new page is there.
    pub old_is_empty: bool,
    /// The window itself moves or changes size: only frames after the first
    /// good one count, and a part of a page is no error while it does.
    pub window_moves: bool,
}

/// The motion of Windows for a window that is maximized or restored.
const WINDOW_MOTION_MS: f64 = 400.0;

#[derive(Clone, Debug, Default)]
pub struct Verdict {
    /// The input, on the clock of the frames.
    pub at: i64,
    /// From the input to the first frame with the new page, and to the first
    /// one where it is alive, in milliseconds.
    pub picture_ms: Option<f64>,
    pub live_ms: Option<f64>,
    /// The bad frames: the kind, when after the input, for how long, and the
    /// time of the frame.
    pub bad: Vec<(Kind, f64, f64, i64)>,
    pub frames: usize,
    /// Frames of the compositor that the recorder did not get. A bad frame
    /// could hide there.
    pub missed: u32,
    /// How far the live page is from its picture, in pixels.
    pub shift: i32,
    /// The longest time between two frames of the live page.
    pub stall_ms: f64,
    /// What was on screen, and from when: one entry for each change of kind.
    pub timeline: Vec<(Kind, f64)>,
}

/// Fewer black rows than this can be the line of a design.
const STRIP_ROWS: u32 = 3;

/// One colour in nearly the whole grid.
fn flat(look: &Look) -> Option<[u8; 3]> {
    let near = |a: &[u8; 3], b: &[u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 4);
    let first = *look.get(look.len() / 2)?;
    let same = look.iter().filter(|c| near(c, &first)).count();
    (same * 100 >= look.len() * 97).then_some(first)
}

pub fn blank(look: &Look) -> Kind {
    match flat(look) {
        Some(c) if c.iter().all(|v| *v <= 6) => Kind::Black,
        Some(c) if c.iter().all(|v| *v >= 253) => Kind::White,
        Some(_) => Kind::Empty,
        None => Kind::Unknown,
    }
}

/// The mean difference of two looks, 0 to 255.
pub fn distance(a: &Look, b: &Look) -> f64 {
    let sum: u32 = a.iter().zip(b).flat_map(|(a, b)| (0..3).map(move |i| u32::from(a[i].abs_diff(b[i])))).sum();
    f64::from(sum) / (GRID.0 * GRID.1 * 3) as f64
}

/// Judges the frames from the input at `at` on.
pub fn judge(at: i64, frames: &[Frame], change: &Change) -> Verdict {
    let mut verdict = Verdict { at, ..Default::default() };
    let ms = |t: i64| (t - at) as f64 / 1000.0;
    // The counter that each new page had first. A picture keeps it; a page
    // that loads again starts at 0, so any other number means alive.
    let mut first: BTreeMap<u32, u32> = BTreeMap::new();
    let mut place: BTreeMap<u32, (i32, i32)> = BTreeMap::new();
    let mut seen_new = false;
    let mut last_live = None;
    // How far a burst has gone: it does not go back.
    let mut step = 0;
    let after: Vec<&Frame> = frames.iter().filter(|f| f.at >= at).collect();
    for (n, frame) in after.iter().enumerate() {
        verdict.frames += 1;
        verdict.missed += frame.missed;
        let has = |page: u32| frame.codes.iter().any(|c| c.page == page);
        let known = |c: &Code| [&change.old, &change.new, &change.through].iter().any(|list| list.contains(&c.page));
        let kind = if frame.codes.is_empty() {
            blank(&frame.look)
        } else if !frame.codes.iter().all(known) {
            Kind::Wrong
        } else if change.new.iter().any(|p| has(*p)) {
            let old_only = change.old.iter().any(|p| has(*p) && !change.new.contains(p));
            let new_only = change.new.iter().any(|p| has(*p) && !change.old.contains(p));
            if old_only && new_only {
                Kind::Mixed
            } else if change.new.iter().any(|p| frame.codes.iter().filter(|c| c.page == *p).count() < 3) {
                Kind::Part
            } else {
                let mut alive = true;
                for page in &change.new {
                    for code in frame.codes.iter().filter(|c| c.page == *page) {
                        alive &= *first.entry(*page).or_insert(code.count) != code.count;
                    }
                }
                if alive { Kind::Live } else { Kind::Picture }
            }
        } else if let Some(at) = change.through.iter().position(|p| has(*p)) {
            if at + 1 < step {
                Kind::Back
            } else {
                step = at + 1;
                Kind::Between
            }
        } else if seen_new || step > 0 {
            Kind::Back
        } else {
            Kind::Old
        };
        if matches!(kind, Kind::Picture | Kind::Live) {
            seen_new = true;
            verdict.picture_ms.get_or_insert(ms(frame.at));
            if kind == Kind::Live {
                verdict.live_ms.get_or_insert(ms(frame.at));
                if let Some(last) = last_live.replace(frame.at) {
                    verdict.stall_ms = verdict.stall_ms.max((frame.at - last) as f64 / 1000.0);
                }
            }
            for page in &change.new {
                let Some(top) = frame.codes.iter().filter(|c| c.page == *page).min_by_key(|c| c.y) else { continue };
                let from = *place.entry(*page).or_insert((top.x, top.y));
                verdict.shift = verdict.shift.max((top.x - from.0).abs()).max((top.y - from.1).abs());
            }
        }
        let kind = if frame.strip >= STRIP_ROWS && !matches!(kind, Kind::Black) { Kind::Strip } else { kind };
        if verdict.timeline.last().is_none_or(|(last, _)| *last != kind) {
            verdict.timeline.push((kind, ms(frame.at)));
        }
        let left = change.old_is_empty && !seen_new && matches!(kind, Kind::Empty | Kind::White);
        let waits = !seen_new && change.loading && matches!(kind, Kind::Empty | Kind::Part | Kind::Unknown);
        // Windows grows a window that is maximized out of a small picture of
        // it, over the old one: no page can be read in those frames.
        // The two sizes over each other can also read as a code of no page.
        let grows = matches!(kind, Kind::Unknown | Kind::Wrong) && ms(frame.at) < WINDOW_MOTION_MS;
        let moves = change.window_moves && kind != Kind::Strip && (!seen_new || kind == Kind::Part || grows);
        if kind.bad() && !waits && !moves && !left {
            // It stayed on screen until the next one.
            let long = after.get(n + 1).map_or(0.0, |next| (next.at - frame.at) as f64 / 1000.0);
            verdict.bad.push((kind, ms(frame.at), long, frame.at));
        }
    }
    if change.window_moves {
        // The codes go with the window.
        verdict.shift = 0;
    }
    verdict
}

pub fn stats(mut values: Vec<f64>) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    values.sort_by(f64::total_cmp);
    let at = |p: f64| (values[((values.len() - 1) as f64 * p).round() as usize] * 10.0).round() / 10.0;
    json!({ "n": values.len(), "median": at(0.5), "p95": at(0.95), "worst": at(1.0) })
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/examples/flicker_judge.rs"]
mod tests;
