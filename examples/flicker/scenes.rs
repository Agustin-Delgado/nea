//! The changes that a person makes, case by case, and the report on them.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::{GENERIC_READ, POINT, RECT},
        Graphics::Imaging::*,
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
        System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
        System::SystemInformation::GetTickCount,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                GetLastInputInfo, INPUT, INPUT_0, INPUT_MOUSE, LASTINPUTINFO, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
            },
            WindowsAndMessaging::{SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE},
        },
    },
    core::HSTRING,
};

use crate::{
    Options,
    capture::{Frame, GRID, Look, Recorder, now_us, system_dialog},
    judge::{Change, Kind, Verdict, blank, distance, judge, stats},
    nea::Nea,
    pages::{self, Server},
};

const ASKED: &str = "Windows asks something and dims the screen: answer it, then run again";
/// A page that is not alive after this long counts as one that stays empty.
const TIMEOUT: Duration = Duration::from_secs(8);
/// The frames after the page is alive are judged too: a late flash is one.
const AFTER: Duration = Duration::from_millis(450);
/// A tab that was left sleeps 400 ms after the change; then the next change
/// finds it as a person's does.
const REST: Duration = Duration::from_millis(350);
/// How much of the toolbar the window cases look at, at 100 %.
const TOOLBAR_PART: f32 = 40.0;

/// The pages: number, ground. 1 and 2 are dark as Notion is, 3 and 4 light.
/// No ground is pure black or white: a frame that is, is an error.
const PAGES: [(u32, &str); 6] =
    [(1, "191919"), (2, "1f1f24"), (3, "f4f1e8"), (4, "eaf0f4"), (5, "202a44"), (6, "2b2622")];
const ROWS: u32 = 500;

pub struct Report {
    pub json: Value,
    pub table: String,
    pub failed: bool,
}

/// One case: its verdicts and what the trace said of the same changes.
#[derive(Default)]
struct Case {
    name: &'static str,
    verdicts: Vec<Verdict>,
    /// Changes where the page did not come alive, with what the engine drew.
    dead: Vec<Value>,
    kept: Vec<String>,
    skipped: Option<String>,
    trace: Value,
    settle: Vec<f64>,
    /// Changes that do not count: a window of another program was over Nea.
    disturbed: usize,
}

struct Bench<'a> {
    options: &'a Options,
    recorder: Recorder,
    server: Server,
    cases: Vec<Case>,
    /// The tick of the input that this program made itself.
    our_input: u32,
}

pub fn run(options: &Options) -> Result<Report, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if let Some(dir) = &options.keep {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let started = now_us();
    screen_on();
    let input = last_input();
    let recorder = Recorder::start(POINT { x: 400, y: 400 }, if options.keep.is_some() { 12 } else { 0 })?;
    let server = pages::serve().map_err(|e| e.to_string())?;
    let mut bench = Bench { options, recorder, server, cases: Vec::new(), our_input: input };
    if options.sites.len() > 1 {
        bench.sites()?;
    } else {
        bench.main()?;
        // Each has a Nea of its own: one that fails does not lose the rest.
        for name in ["split", "panel", "start"] {
            let done = match name {
                "split" => bench.split(),
                "panel" => bench.panel(),
                _ => bench.starts(),
            };
            if let Err(why) = done {
                bench.cases.push(Case { name, skipped: Some(why), ..Default::default() });
            }
        }
    }
    let person = !options.real_input && last_input() != input;
    Ok(report(options, bench.cases, (now_us() - started) / 1_000_000, person))
}

/// A screen that went off composes no frame, and Chromium stops drawing its
/// pages. It stays on until this program ends. Only an input turns it on
/// again: a mouse move of 0 pixels, which moves nothing.
fn screen_on() {
    let still = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } },
    };
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        SendInput(&[still], std::mem::size_of::<INPUT>() as i32);
    }
    std::thread::sleep(Duration::from_secs(4));
}

/// The tick of the last key or mouse move of the person.
fn last_input() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        let _ = GetLastInputInfo(&mut info);
    }
    info.dwTime
}

impl Bench<'_> {
    fn wanted(&self, name: &str) -> bool {
        self.options.cases.is_empty() || self.options.cases.iter().any(|c| c == name)
    }

    fn any_wanted(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.wanted(n))
    }

    fn page(&self, number: u32) -> String {
        let ground = PAGES.iter().find(|p| p.0 == number).map_or("202020", |p| p.1);
        self.server.page(number, ground, ROWS, 0, 0)
    }

    fn aim(&self, nea: &mut Nea) -> Result<RECT, String> {
        let area = nea.page_area()?;
        let scale = nea.state()?["scale"].as_f64().unwrap_or(1.0) as f32;
        self.recorder.aim(area, scale, nea.id());
        Ok(area)
    }

    /// Starts Nea and waits until the screen shows the page of the active
    /// tab alive. Without that, the test sees nothing and says so.
    fn start(&self, tabs: &[u32], splits: &[(usize, usize)], extension: bool, front: &[u32]) -> Result<Nea, String> {
        let urls: Vec<String> = tabs.iter().map(|n| self.page(*n)).collect();
        let mut nea = Nea::start(&self.options.exe, &urls, splits, extension, self.options.real_input)?;
        let limit = Instant::now() + Duration::from_secs(60);
        let mut frames = Vec::new();
        let change = Change { new: front.to_vec(), window_moves: true, loading: true, ..Default::default() };
        let at = now_us();
        loop {
            self.aim(&mut nea)?;
            std::thread::sleep(Duration::from_millis(200));
            frames.extend(self.recorder.take()?);
            if judge(at, &frames, &change).live_ms.is_some() {
                break;
            }
            if Instant::now() > limit {
                if system_dialog() {
                    return Err(ASKED.into());
                }
                if let (Some(dir), Some(last)) = (&self.options.keep, frames.last()) {
                    self.recorder.save(last.at, &dir.join("not-seen.bmp"));
                }
                return Err("the page of the first tab is not on the screen (is a window over Nea?)".into());
            }
        }
        std::thread::sleep(Duration::from_millis(900));
        Ok(nea)
    }

    /// Does `act`, records until the page is alive and a little more, and
    /// judges the frames.
    fn change(
        &self,
        nea: &mut Nea,
        case: &mut Case,
        change: &Change,
        act: impl FnOnce(&mut Nea) -> Result<i64, String>,
    ) -> Result<bool, String> {
        if !change.window_moves {
            self.after_the_person(nea);
        }
        self.uncovered();
        if system_dialog() {
            return Err(ASKED.into());
        }
        self.recorder.take()?;
        let at = act(nea)?;
        self.follow(nea, case, change, at)
    }

    /// Somebody uses the computer: the window goes away, and comes back when
    /// there was no input for a minute.
    fn after_the_person(&self, nea: &mut Nea) {
        let away = |quiet: u32| {
            let last = last_input();
            last == self.our_input || unsafe { GetTickCount() }.wrapping_sub(last) > quiet
        };
        if self.options.real_input || away(5_000) {
            return;
        }
        nea.show(SW_SHOWMINNOACTIVE);
        while !away(60_000) {
            std::thread::sleep(Duration::from_secs(2));
        }
        nea.show(SW_SHOWNOACTIVATE);
        std::thread::sleep(Duration::from_secs(3));
    }

    /// Waits, for two minutes at most, for the other windows to go.
    fn uncovered(&self) {
        let limit = Instant::now() + Duration::from_secs(120);
        while self.recorder.covered() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn follow(&self, nea: &mut Nea, case: &mut Case, change: &Change, at: i64) -> Result<bool, String> {
        let limit = Instant::now() + TIMEOUT;
        let mut frames: Vec<Frame> = Vec::new();
        let mut end = None;
        let mut kept = 0;
        loop {
            std::thread::sleep(Duration::from_millis(30));
            frames.extend(self.recorder.take()?);
            if !change.window_moves && nea.minimized() {
                return Err("somebody minimized the window of the test".into());
            }
            if frames.iter().any(|f| f.covered && f.at >= at) || self.recorder.covered() {
                case.disturbed += 1;
                return Ok(true);
            }
            let verdict = judge(at, &frames, change);
            // Now, while the picture is still in memory.
            for (kind, after, _, when) in verdict.bad.iter().skip(kept) {
                kept += 1;
                self.keep(case, *kind, *after, *when);
            }
            if verdict.live_ms.is_some() {
                end.get_or_insert_with(|| Instant::now() + AFTER);
            }
            if end.is_some_and(|e| Instant::now() > e) || Instant::now() > limit {
                let alive = verdict.live_ms.is_some();
                if !alive {
                    let engine = self.engine_look(nea);
                    case.dead.push(json!({
                        "change": case.verdicts.len(),
                        "last_frame": frames.last().map(|f| blank(&f.look).name()),
                        "codes": frames.last().map(|f| f.codes.iter().map(|c| c.page).collect::<Vec<_>>()),
                        "engine_draws": engine.map(|l| blank(&l) == Kind::Unknown),
                    }));
                }
                case.verdicts.push(verdict);
                return Ok(alive);
            }
        }
    }

    fn keep(&self, case: &mut Case, kind: Kind, after: f64, when: i64) {
        let Some(dir) = self.options.keep.as_ref().filter(|_| case.kept.len() < 12) else { return };
        let name = format!("{}-{:03}-{}-{after:.0}ms.bmp", case.name, case.verdicts.len(), kind.name());
        if self.recorder.save(when, &dir.join(&name)) {
            case.kept.push(name);
        }
    }

    /// What the engine itself draws for the page on screen.
    fn engine_look(&self, nea: &mut Nea) -> Option<Look> {
        let file = nea.dir.join("engine.png");
        let asked = nea.ask(json!({ "cmd": "screenshot", "path": file })).inspect_err(|e| eprintln!("screenshot: {e}"));
        asked.ok()?;
        // For a moment after it is written, another process can hold the file.
        let look =
            (0..20).find_map(|_| read_look(&file).inspect_err(|_| std::thread::sleep(Duration::from_millis(100))).ok());
        if look.is_none() {
            eprintln!("cannot read {}", file.display());
        }
        look
    }

    /// `count` changes to and fro between two tabs.
    fn there_and_back(
        &mut self,
        nea: &mut Nea,
        name: &'static str,
        (a, b): (usize, usize),
        count: usize,
        hover: bool,
    ) -> Result<(), String> {
        if !self.wanted(name) {
            return Ok(());
        }
        let mut case = Case { name, ..Default::default() };
        let page = |place: usize| PAGES[place].0;
        nea.go(a)?;
        std::thread::sleep(Duration::from_millis(1500));
        for n in 0..count {
            let (from, to) = if n % 2 == 0 { (a, b) } else { (b, a) };
            if hover {
                nea.hover(to)?;
                std::thread::sleep(Duration::from_millis(120));
            }
            let change = Change { old: vec![page(from)], new: vec![page(to)], ..Default::default() };
            self.change(nea, &mut case, &change, |nea| nea.go(to))?;
            if hover {
                nea.ask(json!({ "cmd": "hover", "x": -1, "y": -1 }))?;
            }
            std::thread::sleep(REST);
        }
        self.finish(nea, case);
        Ok(())
    }

    fn finish(&mut self, nea: &mut Nea, mut case: Case) {
        let trace = nea.trace();
        if let Some(dir) = &self.options.keep {
            // On the clock of the frames, with the changes in their places.
            let mut lines: Vec<(i64, String)> = trace.clone();
            lines.extend(case.verdicts.iter().enumerate().map(|(n, v)| {
                let ms = |t: Option<f64>| t.map_or("never".into(), |t| format!("{t:.0} ms"));
                (v.at, format!("==== change {n}: picture {}, live {}", ms(v.picture_ms), ms(v.live_ms)))
            }));
            lines.sort_by_key(|l| l.0);
            let from = case.verdicts.first().map_or(0, |v| v.at);
            let text: String =
                lines.iter().map(|(at, what)| format!("{:>10.1} {what}\n", (at - from) as f64 / 1000.0)).collect();
            let _ = std::fs::write(dir.join(format!("trace-{}.txt", case.name)), text);
        }
        case.trace = trace_check(&trace, &case.verdicts);
        eprintln!("{}", line(&summary(&case)));
        self.cases.push(case);
    }

    fn main(&mut self) -> Result<(), String> {
        let names = [
            "two_dark",
            "dark_light",
            "hovered",
            "burst",
            "quick",
            "away_35s",
            "away_5min",
            "loading",
            "close",
            "fresh",
            "discarded",
            "minimize",
            "maximize",
            "resize",
        ];
        if !self.any_wanted(&names) {
            return Ok(());
        }
        let all: Vec<u32> = PAGES.iter().map(|p| p.0).collect();
        let mut nea = self.start(&all, &[], false, &[1])?;
        let nea = &mut nea;
        // Each page once, so that each has a picture.
        for place in [1, 2, 3, 4, 5, 0] {
            nea.go(place)?;
            std::thread::sleep(Duration::from_millis(2500));
        }
        let many = self.options.changes;
        self.there_and_back(nea, "two_dark", (0, 1), many, false)?;
        self.there_and_back(nea, "dark_light", (0, 2), many, false)?;
        self.there_and_back(nea, "hovered", (1, 3), many, true)?;
        self.burst(nea, many / 4)?;
        self.quick(nea, many / 4)?;
        self.away(nea, "away_35s", Duration::from_secs(36), 2)?;
        if self.options.long {
            self.away(nea, "away_5min", Duration::from_secs(301), 1)?;
        }
        self.loading(nea, many / 4)?;
        self.discarded(nea, many / 4)?;
        self.fresh(nea, many / 4)?;
        self.window(nea, many / 4)
    }

    /// Ctrl+Tab again and again, faster than a page comes.
    fn burst(&mut self, nea: &mut Nea, count: usize) -> Result<(), String> {
        if !self.wanted("burst") {
            return Ok(());
        }
        let mut case = Case { name: "burst", ..Default::default() };
        nea.go(0)?;
        std::thread::sleep(Duration::from_millis(1500));
        let mut place = 0;
        for n in 0..count {
            let steps = 3 + n % 3;
            let page = |k: usize| PAGES[(place + k) % PAGES.len()].0;
            let change = Change {
                old: vec![page(0)],
                through: (1..steps).map(page).collect(),
                new: vec![page(steps)],
                ..Default::default()
            };
            self.change(nea, &mut case, &change, |nea| {
                let mut last = 0;
                for _ in 0..steps {
                    last = nea.next()?;
                    std::thread::sleep(Duration::from_millis(60));
                }
                // The frames before the last key are judged by the next loop
                // too: the times count from the last one.
                Ok(last)
            })?;
            place = (place + steps) % PAGES.len();
            std::thread::sleep(REST);
        }
        self.finish(nea, case);
        Ok(())
    }

    /// There and back before the page left has gone to sleep.
    fn quick(&mut self, nea: &mut Nea, count: usize) -> Result<(), String> {
        if !self.wanted("quick") {
            return Ok(());
        }
        let mut case = Case { name: "quick", ..Default::default() };
        nea.go(0)?;
        std::thread::sleep(Duration::from_millis(1500));
        for n in 0..count {
            let there = 1 + n % 3;
            let (home, away) = (PAGES[0].0, PAGES[there].0);
            self.uncovered();
            self.recorder.take()?;
            let out = nea.go(there)?;
            std::thread::sleep(Duration::from_millis(150 + 60 * (n % 4) as u64));
            let back = nea.go(0)?;
            // The way there: its page need not be alive yet.
            let frames = self.recorder.take()?;
            if frames.iter().any(|f| f.covered) {
                case.disturbed += 1;
            } else {
                let mut first = judge(out, &frames, &Change { old: vec![home], new: vec![away], ..Default::default() });
                first.live_ms = None;
                for (kind, after, _, when) in &first.bad {
                    self.keep(&mut case, *kind, *after, *when);
                }
                case.verdicts.push(first);
            }
            self.follow(nea, &mut case, &Change { old: vec![away], new: vec![home], ..Default::default() }, back)?;
            std::thread::sleep(REST);
        }
        self.finish(nea, case);
        Ok(())
    }

    /// Back to tabs that nobody looked at for `long`: asleep and trimmed.
    fn away(&mut self, nea: &mut Nea, name: &'static str, long: Duration, rounds: usize) -> Result<(), String> {
        if !self.wanted(name) {
            return Ok(());
        }
        let mut case = Case { name, ..Default::default() };
        nea.go(0)?;
        for _ in 0..rounds {
            std::thread::sleep(long);
            for place in [1, 2, 3, 4, 5, 0] {
                let from = if place == 0 { PAGES.len() - 1 } else { place - 1 };
                let change = Change { old: vec![PAGES[from].0], new: vec![PAGES[place].0], ..Default::default() };
                self.change(nea, &mut case, &change, |nea| nea.go(place))?;
                std::thread::sleep(REST);
            }
        }
        self.finish(nea, case);
        Ok(())
    }

    /// A new page, a return to it while it loads, and its end.
    fn loading(&mut self, nea: &mut Nea, count: usize) -> Result<(), String> {
        if !self.any_wanted(&["loading", "close"]) {
            return Ok(());
        }
        let mut case = Case { name: "loading", ..Default::default() };
        let mut closed = Case { name: "close", ..Default::default() };
        nea.go(0)?;
        std::thread::sleep(Duration::from_millis(1500));
        let home = PAGES[0].0;
        for n in 0..count {
            let number = 10 + n as u32 % 40;
            let ground = if n % 2 == 0 { "f4f1e8" } else { "24221f" };
            let url = self.server.page(number, ground, ROWS, 300, 700);
            let coming = Change { old: vec![home], new: vec![number], loading: true, ..Default::default() };
            self.recorder.take()?;
            let at = now_us();
            let tab = nea.open(&url, false)?;
            if n % 2 == 0 {
                self.follow(nea, &mut case, &coming, at)?;
            } else {
                // Away while it loads, and back before it is there.
                std::thread::sleep(Duration::from_millis(300));
                let place = place_of(nea, tab)?;
                let back = Change { old: vec![number], new: vec![home], old_is_empty: true, ..Default::default() };
                self.change(nea, &mut case, &back, |nea| nea.go(0))?;
                self.change(nea, &mut case, &coming, |nea| nea.go(place))?;
            }
            std::thread::sleep(REST);
            self.recorder.take()?;
            let at = now_us();
            nea.ask(json!({ "cmd": "close", "tab": tab }))?;
            let next = active_page(nea)?;
            let change = Change { old: vec![number], new: vec![next], ..Default::default() };
            self.follow(nea, &mut closed, &change, at)?;
            nea.go(0)?;
            std::thread::sleep(Duration::from_millis(900));
        }
        self.finish(nea, case);
        self.finish(nea, closed);
        Ok(())
    }

    /// A new tab that is left once, soon after its page came, and then shown
    /// again: its picture can only come from that one time.
    fn fresh(&mut self, nea: &mut Nea, count: usize) -> Result<(), String> {
        if !self.wanted("fresh") {
            return Ok(());
        }
        let mut case = Case { name: "fresh", ..Default::default() };
        for n in 0..count {
            let number = 53 + n as u32 % 10;
            let ground = if n % 2 == 0 { "1d2430" } else { "ece8e0" };
            let tab = nea.open(&self.server.page(number, ground, ROWS, 0, 0), false)?;
            nea.wait(tab);
            std::thread::sleep(Duration::from_millis(700));
            let place = place_of(nea, tab)?;
            nea.go(0)?;
            std::thread::sleep(Duration::from_millis(1500));
            let change = Change { old: vec![PAGES[0].0], new: vec![number], ..Default::default() };
            self.change(nea, &mut case, &change, |nea| nea.go(place))?;
            std::thread::sleep(REST);
            nea.ask(json!({ "cmd": "close", "tab": tab }))?;
            nea.go(0)?;
            std::thread::sleep(Duration::from_millis(900));
        }
        self.finish(nea, case);
        Ok(())
    }

    /// Tabs whose view is gone: the picture, then a page that loads again.
    fn discarded(&mut self, nea: &mut Nea, count: usize) -> Result<(), String> {
        if !self.wanted("discarded") {
            return Ok(());
        }
        let mut case = Case { name: "discarded", ..Default::default() };
        let numbers = [51, 52];
        let mut tabs = Vec::new();
        for (number, ground) in numbers.iter().zip(["1c1c1c", "f0ede4"]) {
            let tab = nea.open(&self.server.page(*number, ground, ROWS, 120, 60), false)?;
            nea.wait(tab);
            std::thread::sleep(Duration::from_millis(1500));
            tabs.push(tab);
        }
        for n in 0..count {
            nea.go(0)?;
            std::thread::sleep(Duration::from_millis(1200));
            nea.ask(json!({ "cmd": "discard" }))?;
            std::thread::sleep(Duration::from_millis(400));
            let place = place_of(nea, tabs[n % 2])?;
            let change = Change { old: vec![PAGES[0].0], new: vec![numbers[n % 2]], ..Default::default() };
            self.change(nea, &mut case, &change, |nea| nea.go(place))?;
            std::thread::sleep(REST);
        }
        nea.go(0)?;
        for tab in tabs {
            nea.ask(json!({ "cmd": "close", "tab": tab }))?;
        }
        std::thread::sleep(Duration::from_millis(900));
        self.finish(nea, case);
        Ok(())
    }

    /// The window goes away, comes back, and changes its size.
    fn window(&mut self, nea: &mut Nea, count: usize) -> Result<(), String> {
        nea.go(0)?;
        std::thread::sleep(Duration::from_millis(1500));
        let change = Change { new: vec![PAGES[0].0], window_moves: true, ..Default::default() };
        if self.wanted("minimize") {
            let mut case = Case { name: "minimize", ..Default::default() };
            for n in 0..count {
                nea.show(SW_SHOWMINNOACTIVE);
                std::thread::sleep(Duration::from_millis(if n % 3 == 0 { 3000 } else { 700 }));
                self.change(nea, &mut case, &change, |nea| Ok(nea.show(SW_SHOWNOACTIVATE)))?;
            }
            self.finish(nea, case);
        }
        if self.wanted("maximize") {
            let mut case = Case { name: "maximize", ..Default::default() };
            // With a part of the toolbar: a strip that nobody painted is
            // where the page was or will be.
            let scale = nea.state()?["scale"].as_f64().unwrap_or(1.0) as f32;
            let above = |area: RECT| RECT { top: area.top - (TOOLBAR_PART * scale) as i32, ..area };
            let small = above(self.aim(nea)?);
            nea.show(SW_SHOWMAXIMIZED);
            std::thread::sleep(Duration::from_millis(1200));
            let large = above(self.aim(nea)?);
            for n in 0..count {
                let (how, area) = if n % 2 == 0 { (SW_SHOWNOACTIVATE, small) } else { (SW_SHOWMAXIMIZED, large) };
                self.recorder.aim(area, scale, nea.id());
                self.change(nea, &mut case, &change, |nea| Ok(nea.show(how)))?;
                std::thread::sleep(REST);
            }
            nea.show(SW_SHOWNOACTIVATE);
            std::thread::sleep(Duration::from_millis(900));
            self.aim(nea)?;
            self.finish(nea, case);
        }
        if self.wanted("resize") {
            let mut case = Case { name: "resize", ..Default::default() };
            for n in 0..count {
                let grow = n % 2 == 1;
                self.change(nea, &mut case, &change, |nea| {
                    let at = now_us();
                    for step in 0..=10 {
                        let k = if grow { step } else { 10 - step };
                        nea.size(1150 + 25 * k, 700 + 20 * k);
                        std::thread::sleep(Duration::from_millis(16));
                    }
                    Ok(at)
                })?;
                std::thread::sleep(REST);
            }
            self.finish(nea, case);
        }
        Ok(())
    }

    /// Two pages side by side, and a third tab alone.
    fn split(&mut self) -> Result<(), String> {
        if !self.wanted("split") {
            return Ok(());
        }
        let mut nea = self.start(&[1, 3, 5], &[(0, 1)], false, &[1, 3])?;
        let mut case = Case { name: "split", ..Default::default() };
        let (pair, lone) = (vec![1, 3], vec![5]);
        nea.go(2)?;
        std::thread::sleep(Duration::from_millis(2500));
        for n in 0..self.options.changes / 2 {
            let (old, new, place) = if n % 2 == 0 { (&lone, &pair, 0) } else { (&pair, &lone, 2) };
            let change = Change { old: old.clone(), new: new.clone(), ..Default::default() };
            self.change(&mut nea, &mut case, &change, |nea| nea.go(place))?;
            std::thread::sleep(REST);
        }
        self.finish(&mut nea, case);
        Ok(())
    }

    /// The same changes with the side panel of an extension open.
    fn panel(&mut self) -> Result<(), String> {
        if !self.wanted("panel") {
            return Ok(());
        }
        let mut nea = self.start(&[1, 2, 3], &[], true, &[1])?;
        let mut open = false;
        // The extension loads with the first view.
        for _ in 0..20 {
            let _ = nea.ask(json!({ "cmd": "run", "keys": "Alt+Shift+9" }));
            std::thread::sleep(Duration::from_millis(700));
            open = nea.state()?["side_panel"]["frame"].is_object();
            if open {
                break;
            }
        }
        if !open {
            let why = "this Nea did not open a side panel".to_string();
            self.cases.push(Case { name: "panel", skipped: Some(why), ..Default::default() });
            return Ok(());
        }
        // Each page once, so that each has a picture.
        for place in [2, 0] {
            nea.go(place)?;
            std::thread::sleep(Duration::from_millis(2500));
        }
        self.aim(&mut nea)?;
        self.there_and_back(&mut nea, "panel", (0, 2), self.options.changes / 2, false)
    }

    /// From the start of the process to a page that is alive.
    fn starts(&mut self) -> Result<(), String> {
        if !self.wanted("start") {
            return Ok(());
        }
        let mut case = Case { name: "start", ..Default::default() };
        // The window comes where it was: one start tells the place.
        drop(self.start(&[1, 3], &[], false, &[1])?);
        std::thread::sleep(Duration::from_millis(600));
        for n in 0..5u32 {
            self.recorder.take()?;
            std::thread::sleep(Duration::from_millis(300));
            // What is behind the window is no frame of Nea.
            let desktop = self.recorder.last().map(|f| f.look);
            let front = if n % 2 == 0 { 1 } else { 3 };
            let urls = [self.page(front), self.page(5)];
            // The Nea of before is over: no window is foreign until this one is there.
            self.recorder.belongs_to(0);
            let mut nea = Nea::start(&self.options.exe, &urls, &[], false, self.options.real_input)?;
            self.recorder.belongs_to(nea.id());
            let made = nea.created();
            let change = Change { new: vec![front], window_moves: true, loading: true, ..Default::default() };
            let mut black = Vec::new();
            let limit = Instant::now() + Duration::from_secs(30);
            let mut frames = Vec::new();
            while judge(made, &frames, &change).live_ms.is_none() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(40));
                let new = self.recorder.take()?;
                for frame in &new {
                    let kind = blank(&frame.look);
                    let behind = desktop.as_ref().is_some_and(|d| distance(d, &frame.look) < 2.0);
                    if frame.at > made && frame.codes.is_empty() && !behind && matches!(kind, Kind::Black | Kind::White)
                    {
                        let after = (frame.at - made) as f64 / 1000.0;
                        self.keep(&mut case, kind, after, frame.at);
                        black.push((kind, after, 0.0, frame.at));
                    }
                }
                frames.extend(new);
            }
            if frames.iter().any(|f| f.covered && f.at > made) {
                case.disturbed += 1;
                continue;
            }
            let mut verdict = judge(made, &frames, &change);
            verdict.bad.extend(black);
            if verdict.live_ms.is_none() {
                case.dead.push(json!({ "change": n }));
            }
            case.verdicts.push(verdict);
            case.trace = trace_check(&nea.trace(), &[]);
        }
        eprintln!("{}", line(&summary(&case)));
        self.cases.push(case);
        Ok(())
    }

    /// Real pages have no codes: a frame is compared with how each page
    /// looked when it was left, and the end with what the engine draws.
    fn sites(&mut self) -> Result<(), String> {
        let sites = self.options.sites.clone();
        let mut nea = Nea::start(&self.options.exe, &sites, &[], false, self.options.real_input)?;
        std::thread::sleep(Duration::from_millis(1500));
        self.aim(&mut nea)?;
        let mut looks: Vec<Look> = Vec::new();
        let count = sites.len().min(8);
        for (place, site) in sites.iter().enumerate().take(count) {
            nea.go(place)?;
            std::thread::sleep(Duration::from_secs(if place == 0 { 14 } else { 10 }));
            // A heavy page on a busy computer can miss one capture.
            let look = (0..5).find_map(|n| {
                std::thread::sleep(Duration::from_secs(n * 2));
                let look = self.engine_look(&mut nea);
                if look.is_none() {
                    eprintln!("no picture of {} at try {}", site, n + 1);
                }
                look
            });
            looks.push(look.ok_or_else(|| format!("the engine gives no picture of {site}"))?);
        }
        nea.go(0)?;
        std::thread::sleep(Duration::from_secs(2));
        let mut case = Case { name: "sites", ..Default::default() };
        let mut now = 0;
        for n in 0..self.options.changes {
            let to = if n % 2 == 0 { (n / 2) % (count - 1) + 1 } else { 0 };
            self.recorder.take()?;
            let at = nea.go(to)?;
            let mut frames: Vec<Frame> = Vec::new();
            let mut verdict = Verdict { at, ..Default::default() };
            let limit = Instant::now() + Duration::from_millis(1600);
            while Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(30));
                for frame in self.recorder.take()?.into_iter().filter(|f| f.at >= at) {
                    let after = (frame.at - at) as f64 / 1000.0;
                    verdict.missed += frame.missed;
                    let kind = blank(&frame.look);
                    let near_new = distance(&frame.look, &looks[to]);
                    let near_old = distance(&frame.look, &looks[now]);
                    if kind != Kind::Unknown && blank(&looks[to]) != kind {
                        self.keep(&mut case, kind, after, frame.at);
                        verdict.bad.push((kind, after, 0.0, frame.at));
                    } else if near_new < near_old && near_new < 16.0 {
                        verdict.picture_ms.get_or_insert(after);
                    } else if verdict.picture_ms.is_some() && near_old < 4.0 && near_new > 16.0 {
                        self.keep(&mut case, Kind::Back, after, frame.at);
                        verdict.bad.push((Kind::Back, after, 0.0, frame.at));
                    }
                    frames.push(frame);
                }
            }
            verdict.frames = frames.len();
            if frames.iter().any(|f| f.covered) {
                case.disturbed += 1;
                now = to;
                continue;
            }
            // The time from which the screen looked as it does at the end.
            if let Some(end) = frames.last() {
                let calm = frames.iter().rev().take_while(|f| distance(&f.look, &end.look) < 3.0).last();
                case.settle.extend(calm.map(|f| (f.at - at) as f64 / 1000.0));
                if let Some(engine) = self.engine_look(&mut nea) {
                    let apart = distance(&engine, &end.look);
                    if apart > 25.0 {
                        case.dead.push(json!({ "change": n, "site": sites[to], "apart": apart }));
                    }
                    looks[to] = engine;
                }
            } else {
                case.dead.push(json!({ "change": n, "site": sites[to], "last_frame": "none" }));
            }
            case.verdicts.push(verdict);
            now = to;
            std::thread::sleep(REST);
        }
        self.finish(&mut nea, case);
        Ok(())
    }
}

fn place_of(nea: &mut Nea, tab: u64) -> Result<usize, String> {
    let state = nea.state()?;
    let place = state["tabs"].as_array().and_then(|t| t.iter().position(|t| t["id"].as_u64() == Some(tab)));
    place.filter(|p| *p < 8).ok_or_else(|| "the tab has no number".into())
}

/// The number of the page of the active tab.
fn active_page(nea: &mut Nea) -> Result<u32, String> {
    let state = nea.state()?;
    let url = state["tabs"]
        .as_array()
        .and_then(|t| t.iter().find(|t| t["id"] == state["active"]))
        .and_then(|t| t["url"].as_str())
        .unwrap_or_default();
    let number = url.split("/page/").nth(1).and_then(|r| r.split('?').next()).and_then(|n| n.parse().ok());
    number.ok_or_else(|| format!("the active tab has no page of the test: {url}"))
}

/// The grid of a picture file.
fn read_look(file: &Path) -> windows::core::Result<Look> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(file.as_os_str()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnLoad,
        )?;
        let frame = decoder.GetFrame(0)?;
        let bgra = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame)?;
        let (mut width, mut height) = (0, 0);
        bgra.GetSize(&mut width, &mut height)?;
        let mut look = Vec::with_capacity(GRID.0 * GRID.1);
        for row in 0..GRID.1 as i32 {
            for column in 0..GRID.0 as i32 {
                let place =
                    |n: i32, of: usize, size: u32| (size as i32 * (2 * n + 1) / (2 * of as i32)).min(size as i32 - 1);
                let spot =
                    WICRect { X: place(column, GRID.0, width), Y: place(row, GRID.1, height), Width: 1, Height: 1 };
                let mut pixel = [0u8; 4];
                bgra.CopyPixels(&spot, 4, &mut pixel)?;
                look.push([pixel[0], pixel[1], pixel[2]]);
            }
        }
        Ok(look)
    }
}

/// Holds the words of the trace against the frames. `up` is when Nea put the
/// picture up, `down` when it took it down, `proof` when it had seen the page
/// in a capture of the engine.
/// Adds the trace of one change to `file` (`NEA_FLICKER_TRACE`), with each
/// line at its time after the input: it tells where the time goes.
fn write_steps(file: &str, n: usize, v: &Verdict, near: &[&(i64, String)]) {
    use std::io::Write;
    let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) else { return };
    let _ = writeln!(out, "--- change {n} picture={:?} live={:?}", v.picture_ms, v.live_ms);
    for (at, line) in near.iter().filter(|(at, _)| *at < v.at + 1_500_000) {
        let _ = writeln!(out, "{:8.1} {line}", (at - v.at) as f64 / 1000.0);
    }
}

fn trace_check(trace: &[(i64, String)], verdicts: &[Verdict]) -> Value {
    let (mut up, mut command, mut down, mut proof) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut early, mut refused, mut none) = (0, 0, 0);
    for (n, v) in verdicts.iter().enumerate() {
        let end = verdicts.get(n + 1).map_or(v.at + 5_000_000, |next| next.at);
        let near: Vec<&(i64, String)> = trace.iter().filter(|(at, _)| *at >= v.at - 1000 && *at < end).collect();
        let find = |what: &str| near.iter().find(|(_, l)| l.contains(what)).map(|(at, _)| *at);
        let after = |at: i64| (at - v.at) as f64 / 1000.0;
        if let Ok(file) = std::env::var("NEA_FLICKER_TRACE") {
            write_steps(&file, n, v, &near);
        }
        command.extend(find("command ").map(after));
        let shown = near.iter().find(|(_, l)| l.starts_with("look tab=") && l.contains(" up ")).map(|(at, _)| *at);
        // Before `up`, the picture that goes is the one of the change before.
        let later = |what: &str| near.iter().find(|(at, l)| Some(*at) > shown && l.contains(what)).map(|(at, _)| *at);
        match (shown, v.picture_ms) {
            (Some(at), Some(seen)) => up.push(seen - after(at)),
            _ => none += 1,
        }
        refused += near.iter().filter(|(_, l)| l.contains("proof=false")).count();
        if let (Some(at), Some(live)) = (later(" down after "), v.live_ms) {
            down.push(live - after(at));
            // Two frames of the screen: the page has to be there by then.
            early += usize::from(live - after(at) > 40.0);
        }
        if let (Some(at), Some(live)) = (later("proof=true"), v.live_ms) {
            proof.push(live - after(at));
        }
    }
    json!({
        "lines": trace.len(),
        "input_to_command_ms": stats(command),
        "trace_up_to_screen_ms": stats(up),
        "trace_proof_to_live_on_screen_ms": stats(proof),
        "trace_down_to_live_on_screen_ms": stats(down),
        "changes_with_no_picture": none,
        "proofs_refused": refused,
        "down_more_than_40_ms_before_live": early,
    })
}

fn summary(case: &Case) -> Value {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut worst = 0.0f64;
    for (kind, _, long, _) in case.verdicts.iter().flat_map(|v| &v.bad) {
        *kinds.entry(kind.name()).or_default() += 1;
        worst = worst.max(*long);
    }
    let failures: Vec<Value> = case
        .verdicts
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.bad.is_empty())
        .take(40)
        .map(|(n, v)| {
            let bad: Vec<Value> = v.bad.iter().take(12).map(|(k, at, long, _)| json!([k.name(), at, long])).collect();
            json!({ "change": n, "bad": bad })
        })
        .collect();
    let bad = case.verdicts.iter().filter(|v| !v.bad.is_empty()).count();
    // "old 0, picture 38, live 402": each kind and when it began.
    let timelines: Vec<String> = case
        .verdicts
        .iter()
        .take(60)
        .map(|v| {
            v.timeline.iter().take(24).map(|(k, at)| format!("{} {at:.0}", k.name())).collect::<Vec<_>>().join(", ")
        })
        .collect();
    json!({
        "case": case.name,
        "skipped": case.skipped,
        "changes": case.verdicts.len(),
        "disturbed": case.disturbed,
        "changes_with_bad_frames": bad,
        "bad_frames": kinds.values().sum::<usize>(),
        "bad_frames_by_kind": kinds,
        "longest_bad_frame_ms": worst,
        "not_alive": case.dead.len(),
        "not_alive_details": case.dead,
        "input_to_picture_ms": stats(case.verdicts.iter().filter_map(|v| v.picture_ms).collect()),
        "input_to_live_ms": stats(case.verdicts.iter().filter_map(|v| v.live_ms).collect()),
        "settled_ms": stats(case.settle.clone()),
        "longest_stall_when_live_ms": stats(case.verdicts.iter().map(|v| v.stall_ms).filter(|s| *s > 0.0).collect()),
        "picture_to_page_shift_px": case.verdicts.iter().map(|v| v.shift).max(),
        "frames": case.verdicts.iter().map(|v| v.frames).sum::<usize>(),
        "frames_not_recorded": case.verdicts.iter().map(|v| v.missed).sum::<u32>(),
        "trace": case.trace,
        "failures": failures,
        "timelines": timelines,
        "kept": case.kept,
    })
}

fn line(s: &Value) -> String {
    if let Some(why) = s["skipped"].as_str() {
        return format!("{:<11} skipped: {why}", s["case"].as_str().unwrap_or(""));
    }
    let times = |v: &Value| {
        let n = |k: &str| v[k].as_f64().map_or("-".into(), |n| format!("{n:.0}"));
        format!("{:>4}/{:>4}/{:>5}", n("median"), n("p95"), n("worst"))
    };
    let kinds = s["bad_frames_by_kind"].to_string().replace(['"', '{', '}'], "");
    format!(
        "{:<11} {:>4} {:>4} {:>5} {:>5}  {}  {}  {:>5}  {kinds}",
        s["case"].as_str().unwrap_or(""),
        s["changes"],
        s["changes_with_bad_frames"],
        s["bad_frames"],
        s["not_alive"],
        times(&s["input_to_picture_ms"]),
        times(if s["settled_ms"].is_null() { &s["input_to_live_ms"] } else { &s["settled_ms"] }),
        s["frames_not_recorded"],
    )
}

fn report(options: &Options, cases: Vec<Case>, seconds: i64, person: bool) -> Report {
    let cases: Vec<Value> = cases.iter().map(summary).collect();
    let sum = |key: &str| cases.iter().filter_map(|c| c[key].as_u64()).sum::<u64>();
    let (bad, dead) = (sum("bad_frames"), sum("not_alive"));
    let mut table = format!(
        "{:<11} {:>4} {:>4} {:>5} {:>5}  {:>15}  {:>15}  {:>5}  bad frames\n",
        "case", "chg", "bad", "frame", "dead", "picture ms", "live ms", "lost"
    );
    for case in &cases {
        table += &line(case);
        table.push('\n');
    }
    let disturbed = sum("disturbed");
    if disturbed > 0 {
        table += &format!("\n{disturbed} more changes do not count: a window of another program was over Nea.");
    }
    table += &format!(
        "\n{} changes, {} with bad frames ({bad} frames), {dead} pages not alive in {} s. Times: median/p95/worst.",
        sum("changes"),
        sum("changes_with_bad_frames"),
        TIMEOUT.as_secs()
    );
    if person {
        table += "\nSomebody used the computer during the run: look at the pictures before you believe a bad frame.";
    }
    let exe = PathBuf::from(&options.exe);
    let json = json!({
        "exe": exe,
        "exe_bytes": std::fs::metadata(&exe).map(|m| m.len()).ok(),
        "real_input": options.real_input,
        "person_used_the_computer": person,
        "seconds": seconds,
        "changes": sum("changes"),
        "changes_with_bad_frames": sum("changes_with_bad_frames"),
        "bad_frames": bad,
        "not_alive": dead,
        "disturbed": disturbed,
        "passed": bad == 0 && dead == 0,
        "cases": cases,
    });
    Report { json, table, failed: bad + dead > 0 }
}
