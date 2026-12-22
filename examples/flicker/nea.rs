//! One isolated Nea: its own data folder and its own pipe. Only what this
//! program started is closed at the end.

use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    os::windows::io::AsRawHandle,
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use windows::Win32::{
    Foundation::{FILETIME, HANDLE, HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    System::{JobObjects::*, SystemInformation::GetSystemTimePreciseAsFileTime, Threading::GetProcessTimes},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows::core::BOOL;

use crate::capture::now_us;

pub struct Nea {
    process: Child,
    pipe: BufReader<File>,
    pub dir: PathBuf,
    pub window: HWND,
    /// Real keys and clicks, not the pipe.
    real_input: bool,
    /// The commands that were sent, to set the clock of the trace.
    sent: Vec<(i64, String)>,
}

fn name_part(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

impl Nea {
    /// `tabs`: the saved tabs that it starts with.
    /// `splits`: the places of the tabs that are side by side. `extension`:
    /// with one that has a side panel, on Alt+Shift+9.
    pub fn start(
        exe: &str,
        tabs: &[String],
        splits: &[(usize, usize)],
        extension: bool,
        real_input: bool,
    ) -> Result<Self, String> {
        let stamp = format!("{}-{}", std::process::id(), now_us());
        let dir = std::env::temp_dir().join(format!("nea-flicker-{stamp}"));
        std::fs::create_dir_all(dir.join("shield")).map_err(|e| e.to_string())?;
        let write = |name: &str, text: String| std::fs::write(dir.join(name), text).map_err(|e| e.to_string());
        write("settings.json", json!({ "bench_enabled": true, "check_updates": false }).to_string())?;
        // The lists count as fresh: nothing is downloaded.
        write("shield/updated", String::new())?;
        let saved: Vec<Value> = tabs.iter().map(|url| json!({ "url": url, "title": "", "pinned": false })).collect();
        let session = json!({ "tabs": saved, "active": 0, "vertical_tabs": false, "sidebar_collapsed": false,
                              "window": [80, 60, 1480, 960], "maximized": false,
                              "splits": splits.iter().map(|(l, r)| json!({ "left": l, "right": r, "ratio": 0.5 })).collect::<Vec<_>>() });
        write("session.json", session.to_string())?;
        if extension {
            let folder = dir.join("panel-extension");
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let manifest = json!({
                "manifest_version": 3, "name": "Panel of the flicker test", "version": "1.0",
                "permissions": ["sidePanel"], "action": {}, "side_panel": { "default_path": "panel.html" },
                "commands": { "_execute_action": { "suggested_key": { "default": "Alt+Shift+9" } } },
            });
            write("panel-extension/manifest.json", manifest.to_string())?;
            write("panel-extension/panel.html", "<body style='background:#345'>panel</body>".to_string())?;
            let entry = json!({ "path": folder, "name": "Panel", "version": "1.0", "enabled": true, "pinned": true,
                                "side_panel": "panel.html" });
            write("extensions.json", json!({ "extensions": [entry], "removed": [] }).to_string())?;
        }
        let suffix = format!("flicker-{stamp}");
        let mut command = Command::new(exe);
        command
            .env("NEA_DATA_DIR", &dir)
            .env("NEA_BENCH", "1")
            .env("NEA_BENCH_PIPE", &suffix)
            .env("NEA_TRACE", "1")
            .env("NEA_CREDENTIAL_PREFIX", "nea-flicker-test");
        if real_input {
            command.env("NEA_BENCH_FRONT", "1");
        }
        let mut process = command.spawn().map_err(|e| format!("cannot start {exe}: {e}"))?;
        ends_with_us(&process);
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let path = format!(r"\\.\pipe\nea-bench-{}-{}", name_part(&user), name_part(&suffix));
        let limit = Instant::now() + Duration::from_secs(30);
        let pipe = loop {
            match File::options().read(true).write(true).open(&path) {
                Ok(pipe) => break pipe,
                Err(e) if Instant::now() > limit => {
                    let _ = process.kill();
                    return Err(format!("Nea does not answer: {e}"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let mut nea =
            Self { process, pipe: BufReader::new(pipe), dir, window: HWND::default(), real_input, sent: Vec::new() };
        let limit = Instant::now() + Duration::from_secs(15);
        while nea.window.is_invalid() {
            nea.window = main_window(nea.process.id()).unwrap_or_default();
            if Instant::now() > limit {
                return Err("Nea has no window".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // Over the other windows, with no activation: the screen shows what
        // is recorded, and the keyboard stays where it is.
        unsafe {
            let _ = SetWindowPos(nea.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        if real_input {
            unsafe {
                let _ = SetForegroundWindow(nea.window);
            }
        }
        Ok(nea)
    }

    /// When the process was made, on the clock of the frames.
    pub fn created(&self) -> i64 {
        let (mut made, mut a, mut b, mut c) = Default::default();
        let ticks = |t: FILETIME| (i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime);
        unsafe {
            let _ = GetProcessTimes(HANDLE(self.process.as_raw_handle()), &mut made, &mut a, &mut b, &mut c);
            now_us() - (ticks(GetSystemTimePreciseAsFileTime()) - ticks(made)) / 10
        }
    }

    pub fn minimized(&self) -> bool {
        unsafe { IsIconic(self.window) }.as_bool()
    }

    pub fn id(&self) -> u32 {
        self.process.id()
    }

    pub fn ask(&mut self, request: Value) -> Result<Value, String> {
        writeln!(self.pipe.get_mut(), "{request}").map_err(|e| e.to_string())?;
        let mut line = String::new();
        self.pipe.read_line(&mut line).map_err(|e| e.to_string())?;
        let answer: Value = serde_json::from_str(&line).map_err(|e| format!("Nea closed ({e})"))?;
        if answer["ok"] == json!(true) { Ok(answer["result"].clone()) } else { Err(answer["error"].to_string()) }
    }

    pub fn open(&mut self, url: &str, behind: bool) -> Result<u64, String> {
        let tab = self.ask(json!({ "cmd": "open", "url": url, "background": behind }))?["tab"].as_u64();
        tab.ok_or_else(|| "no tab".to_string())
    }

    pub fn wait(&mut self, tab: u64) -> bool {
        self.ask(json!({ "cmd": "wait", "tab": tab, "timeout_ms": 45000 })).is_ok()
    }

    pub fn state(&mut self) -> Result<Value, String> {
        self.ask(json!({ "cmd": "state" }))
    }

    /// Runs a command by its name. The time is just before it was sent.
    pub fn run(&mut self, name: &str) -> Result<i64, String> {
        let at = now_us();
        self.ask(json!({ "cmd": "run", "name": name }))?;
        self.sent.push((at, name.to_string()));
        Ok(at)
    }

    /// Goes to the tab at `place` (from 0), as a person does: with the pipe,
    /// or with a real click or real keys. The time is that of the input.
    pub fn go(&mut self, place: usize) -> Result<i64, String> {
        if !self.real_input {
            return self.run(&format!("go_to_tab_{}", place + 1));
        }
        let state = self.state()?;
        let r: Vec<i32> = state["tabs"][place]["rect"]
            .as_array()
            .map(|r| r.iter().filter_map(|v| v.as_i64().map(|v| v as i32)).collect())
            .unwrap_or_default();
        let [left, top, right, bottom] = r[..] else { return Err("the tab has no place".into()) };
        // The middle of the tab, not its close button.
        let mut at = POINT { x: left + (right - left) / 3, y: (top + bottom) / 2 };
        unsafe {
            let _ = ClientToScreen(self.window, &mut at);
            let _ = SetCursorPos(at.x, at.y);
        }
        // A hand comes to rest on the tab before it presses.
        std::thread::sleep(Duration::from_millis(90));
        let mouse = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } },
        };
        let sent = now_us();
        send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)])?;
        Ok(sent)
    }

    /// The pointer over a tab, as before a click. Not the real one.
    pub fn hover(&mut self, place: usize) -> Result<(), String> {
        let state = self.state()?;
        let side = |n: usize| state["tabs"][place]["rect"][n].as_i64().ok_or("the tab has no place");
        let (x, y) = ((side(0)? * 2 + side(2)?) / 3, (side(1)? + side(3)?) / 2);
        self.ask(json!({ "cmd": "hover", "x": x, "y": y })).map(|_| ())
    }

    /// The next tab, as Ctrl+Tab.
    pub fn next(&mut self) -> Result<i64, String> {
        if !self.real_input {
            return self.run("next_tab");
        }
        let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                    ..Default::default()
                },
            },
        };
        let sent = now_us();
        send(&[key(VK_CONTROL, false), key(VK_TAB, false), key(VK_TAB, true), key(VK_CONTROL, true)])?;
        Ok(sent)
    }

    /// The page area on the screen.
    pub fn page_area(&mut self) -> Result<RECT, String> {
        let state = self.state()?;
        let r: Vec<i32> = state["content"]
            .as_array()
            .map(|r| r.iter().filter_map(|v| v.as_i64().map(|v| v as i32)).collect())
            .unwrap_or_default();
        let [left, top, right, bottom] = r[..] else { return Err("no page area".into()) };
        let mut at = POINT { x: left, y: top };
        unsafe {
            let _ = ClientToScreen(self.window, &mut at);
        }
        Ok(RECT { left: at.x, top: at.y, right: at.x + right - left, bottom: at.y + bottom - top })
    }

    pub fn show(&self, how: SHOW_WINDOW_CMD) -> i64 {
        let at = now_us();
        unsafe {
            let _ = ShowWindowAsync(self.window, how);
        }
        at
    }

    pub fn size(&self, width: i32, height: i32) -> i64 {
        let at = now_us();
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            let _ = SetWindowPos(self.window, None, 0, 0, width, height, flags);
        }
        at
    }

    /// The lines of the trace with their time on the clock of the frames.
    /// The watchdog writes them each second.
    pub fn trace(&mut self) -> Vec<(i64, String)> {
        std::thread::sleep(Duration::from_millis(1300));
        let mut text = String::new();
        for name in ["trace.log.old", "trace.log"] {
            text += &std::fs::read(self.dir.join(name))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
        }
        let lines: Vec<(i64, &str)> = text
            .lines()
            .filter_map(|l| {
                let (at, what) = l.trim_start().split_once(' ')?;
                Some(((at.parse::<f64>().ok()? * 1000.0) as i64, what))
            })
            .collect();
        // A command cannot be in the trace before it was sent, and the pipe
        // is quick: the smallest delay of them all sets the clock. The start
        // of the process does it when no command was sent.
        let heard = lines
            .iter()
            .filter_map(|(at, what)| Some((*at, what.strip_prefix("command ")?)))
            .filter(|(_, name)| !name.contains(' '));
        let mut sent = self.sent.iter();
        let zero = heard
            .filter_map(|(at, name)| sent.find(|(_, n)| n == name).map(|(real, _)| real - at))
            .max()
            .or_else(|| {
                lines.iter().find_map(|(at, what)| {
                    let before = what.strip_prefix("process started ")?.split(' ').next()?.parse::<f64>().ok()?;
                    Some(self.created() + (before * 1000.0) as i64 - at)
                })
            })
            .unwrap_or(0);
        lines.into_iter().map(|(at, what)| (at + zero, what.to_string())).collect()
    }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() { Ok(()) } else { Err("Windows refused the input".into()) }
}

impl Drop for Nea {
    fn drop(&mut self) {
        let _ = self.ask(json!({ "cmd": "quit" }));
        let limit = Instant::now() + Duration::from_secs(12);
        while Instant::now() < limit && matches!(self.process.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.process.kill();
        // The engine lets go of its folder a moment after the window.
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// Windows ends `process` and all that it starts when this program ends, in
/// any way: stopped in the middle, the test left its window over the others.
fn ends_with_us(process: &Child) {
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    unsafe {
        let job = *JOB.get_or_init(|| {
            let Ok(job) = CreateJobObjectW(None, None) else { return 0 };
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of_val(&limits) as u32;
            let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size);
            job.0 as usize
        });
        let _ = AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(process.as_raw_handle()));
    }
}

/// The large visible window of the process that no other window owns.
fn main_window(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut pid = 0;
        let mut rect = RECT::default();
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let _ = GetWindowRect(hwnd, &mut rect);
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if pid == search.pid && !owned && IsWindowVisible(hwnd).as_bool() && rect.right - rect.left > 300 {
                search.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut search = Search { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}
