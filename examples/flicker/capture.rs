//! The frames that the screen showed: DXGI desktop duplication, one entry for
//! each frame that the compositor presented, with the time it did.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use windows::{
    Win32::{
        Foundation::{HMODULE, POINT, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Dxgi::{Common::DXGI_SAMPLE_DESC, *},
        },
        System::{
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL},
        },
        UI::WindowsAndMessaging::{
            FindWindowW, GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
            GetWindowThreadProcessId, IsWindowVisible, WS_EX_TRANSPARENT,
        },
    },
    core::{Interface, w},
};

use crate::pages;

/// Now, in microseconds of the performance counter: the clock of the
/// compositor's times.
pub fn now_us() -> i64 {
    let mut ticks = 0;
    unsafe {
        let _ = QueryPerformanceCounter(&mut ticks);
    }
    to_us(ticks)
}

fn to_us(ticks: i64) -> i64 {
    static FREQUENCY: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let per_second = *FREQUENCY.get_or_init(|| {
        let mut f = 0;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        f.max(1)
    });
    (ticks as i128 * 1_000_000 / per_second as i128) as i64
}

/// A small copy of the page area: what it looked like, in `GRID` colours.
pub const GRID: (usize, usize) = (24, 16);
pub type Look = Vec<[u8; 3]>;

/// What one frame had in the page area.
#[derive(Clone, Debug)]
pub struct Frame {
    /// When the compositor presented it.
    pub at: i64,
    /// Frames that it presented and that this program did not get.
    pub missed: u32,
    /// The bar codes, from the top: the page, its counter, and where.
    pub codes: Vec<Code>,
    pub look: Look,
    /// The most rows, one after the other, that are black from side to side:
    /// a part of the window that nobody painted.
    pub strip: u32,
    /// A window of another program was over the page area: the frame says
    /// nothing about Nea.
    pub covered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Code {
    pub page: u32,
    pub count: u32,
    pub x: i32,
    pub y: i32,
}

/// Where to look, and what the capture thread found.
#[derive(Default)]
struct Shared {
    /// The page area, in pixels of the screen.
    area: RECT,
    /// The size of a CSS pixel on the screen.
    scale: f32,
    /// The process whose window it is.
    owner: u32,
    frames: Vec<Frame>,
    error: Option<String>,
    /// The last pictures of the page area, for `--keep`.
    recent: std::collections::VecDeque<(i64, Picture)>,
}

#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

pub struct Recorder {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    /// `at`: a point on the screen that shows the window. `pictures`: how many
    /// whole pictures of the page area stay in memory.
    pub fn start(at: POINT, pictures: usize) -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (to, end) = (shared.clone(), stop.clone());
        let (ready, answer) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // A busy computer must not hide a frame from the test.
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            }
            let mut screen = match Screen::open(at) {
                Ok(screen) => {
                    let _ = ready.send(Ok(()));
                    screen
                }
                Err(e) => {
                    let _ = ready.send(Err(e.to_string()));
                    return;
                }
            };
            while !end.load(Ordering::Relaxed) {
                if let Err(e) = screen.next(&to, pictures) {
                    // A change of the display mode ends a duplication: a new
                    // one goes on. The secure desktop gives none.
                    match Screen::open(at) {
                        Ok(again) => screen = again,
                        Err(_) => {
                            if let Ok(mut s) = to.lock() {
                                s.error = Some(format!("the screen cannot be recorded: {e}"));
                            }
                            std::thread::sleep(std::time::Duration::from_millis(200));
                        }
                    }
                }
            }
        });
        answer
            .recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("the screen cannot be recorded (locked, or off?): {e}"))?;
        Ok(Self { shared, stop, thread: Some(thread) })
    }

    pub fn aim(&self, area: RECT, scale: f32, owner: u32) {
        if let Ok(mut s) = self.shared.lock() {
            s.area = area;
            s.scale = scale;
            s.owner = owner;
        }
    }

    /// The process whose windows are not foreign over the page area (0: any).
    pub fn belongs_to(&self, owner: u32) {
        if let Ok(mut s) = self.shared.lock() {
            s.owner = owner;
        }
    }

    /// The frames since the last call.
    pub fn take(&self) -> Result<Vec<Frame>, String> {
        let mut s = self.shared.lock().map_err(|e| e.to_string())?;
        if let Some(e) = s.error.take() {
            return Err(e);
        }
        Ok(std::mem::take(&mut s.frames))
    }

    /// Whether a window of another program is over the page area now.
    pub fn covered(&self) -> bool {
        let Ok((area, owner)) = self.shared.lock().map(|s| (s.area, s.owner)) else { return false };
        covered(&area, owner)
    }

    /// The last frame there is, without taking it.
    pub fn last(&self) -> Option<Frame> {
        self.shared.lock().ok()?.frames.last().cloned()
    }

    /// Writes the picture of the frame that was presented at `at`.
    pub fn save(&self, at: i64, file: &PathBuf) -> bool {
        let picture =
            self.shared.lock().ok().and_then(|s| s.recent.iter().find(|(t, _)| *t == at).map(|(_, p)| p.clone()));
        picture.is_some_and(|p| std::fs::write(file, bmp(&p)).is_ok())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Windows asks something of the person (a firewall, a permission) and dims
/// the whole screen. The window that stands for it has no size, and every
/// page under it counted as one that nobody can read.
pub fn system_dialog() -> bool {
    unsafe { FindWindowW(w!("Shell_SystemDialogProxy"), None).is_ok_and(|w| IsWindowVisible(w).as_bool()) }
}

/// Goes down the windows from the top to the main window of `owner`. The
/// windows of other tests of this computer also stay over all others: their
/// frames once counted as empty pages of Nea.
fn covered(area: &RECT, owner: u32) -> bool {
    // The invisible border of a window is some pixels wide.
    const EDGE: i32 = 12;
    if owner == 0 {
        return false;
    }
    if system_dialog() {
        return true;
    }
    unsafe {
        let mut next = GetTopWindow(None);
        while let Ok(window) = next {
            next = GetWindow(window, GW_HWNDNEXT);
            if !IsWindowVisible(window).as_bool() {
                continue;
            }
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == owner {
                if GetWindow(window, GW_OWNER).is_err() {
                    return false;
                }
                continue;
            }
            let through = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let mut r = RECT::default();
            let _ = GetWindowRect(window, &mut r);
            let over = r.left + EDGE < area.right
                && r.right - EDGE > area.left
                && r.top + EDGE < area.bottom
                && r.bottom - EDGE > area.top;
            if over && !through && cloaked == 0 {
                return true;
            }
        }
    }
    false
}

fn bmp(p: &Picture) -> Vec<u8> {
    let size = (54 + p.bgra.len()) as u32;
    let mut out = Vec::with_capacity(size as usize);
    out.extend(b"BM");
    out.extend(size.to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((p.width as i32).to_le_bytes());
    out.extend((-(p.height as i32)).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]);
    out.extend(&p.bgra);
    out
}

struct Screen {
    context: ID3D11DeviceContext,
    device: ID3D11Device,
    output: IDXGIOutputDuplication,
    origin: POINT,
    size: (i32, i32),
    staging: Option<(ID3D11Texture2D, i32, i32)>,
}

impl Screen {
    fn open(at: POINT) -> windows::core::Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut found = None;
            for a in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(a) else { break };
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else { break };
                    let r = output.GetDesc()?.DesktopCoordinates;
                    if at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom {
                        found = Some((adapter.clone(), output, r));
                    }
                }
            }
            let (adapter, output, r) =
                found.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let missing = || windows::core::Error::from(windows::Win32::Foundation::E_POINTER);
            let device: ID3D11Device = device.ok_or_else(missing)?;
            let output = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            Ok(Self {
                context: context.ok_or_else(missing)?,
                device,
                output,
                origin: POINT { x: r.left, y: r.top },
                size: (r.right - r.left, r.bottom - r.top),
                staging: None,
            })
        }
    }

    fn next(&mut self, shared: &Mutex<Shared>, pictures: usize) -> windows::core::Result<()> {
        unsafe {
            let (mut info, mut resource) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.output.AcquireNextFrame(50, &mut info, &mut resource) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(()),
                other => other?,
            }
            // Only the pointer moved.
            let result = if info.LastPresentTime == 0 { Ok(()) } else { self.read(&info, resource, shared, pictures) };
            let _ = self.output.ReleaseFrame();
            result
        }
    }

    unsafe fn read(
        &mut self,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        resource: Option<IDXGIResource>,
        shared: &Mutex<Shared>,
        pictures: usize,
    ) -> windows::core::Result<()> {
        let (area, scale, owner) = match shared.lock() {
            Ok(s) => (s.area, s.scale, s.owner),
            Err(_) => return Ok(()),
        };
        let left = (area.left - self.origin.x).clamp(0, self.size.0);
        let top = (area.top - self.origin.y).clamp(0, self.size.1);
        let width = (area.right - self.origin.x).clamp(0, self.size.0) - left;
        let height = (area.bottom - self.origin.y).clamp(0, self.size.1) - top;
        let Some(resource) = resource.filter(|_| width > 0 && height > 0 && scale > 0.0) else { return Ok(()) };
        unsafe {
            let texture: ID3D11Texture2D = resource.cast()?;
            if self.staging.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (width, height)) {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                desc.Width = width as u32;
                desc.Height = height as u32;
                desc.MipLevels = 1;
                desc.ArraySize = 1;
                desc.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
                desc.Usage = D3D11_USAGE_STAGING;
                desc.BindFlags = 0;
                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                desc.MiscFlags = 0;
                let mut made = None;
                self.device.CreateTexture2D(&desc, None, Some(&mut made))?;
                self.staging = made.map(|t| (t, width, height));
            }
            let Some((staging, ..)) = &self.staging else { return Ok(()) };
            let part = D3D11_BOX {
                left: left as u32,
                top: top as u32,
                front: 0,
                right: (left + width) as u32,
                bottom: (top + height) as u32,
                back: 1,
            };
            self.context.CopySubresourceRegion(staging, 0, 0, 0, 0, &texture, 0, Some(&part));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let data = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * height as usize);
            let view = View { data, pitch, width: width as usize, height: height as usize };
            let at = to_us(info.LastPresentTime);
            let frame = Frame {
                at,
                missed: info.AccumulatedFrames.saturating_sub(1),
                codes: codes(&view, scale),
                look: look(&view),
                strip: strip(&view),
                covered: covered(&area, owner),
            };
            let picture = (pictures > 0).then(|| view.copy());
            self.context.Unmap(staging, 0);
            if let Ok(mut s) = shared.lock() {
                s.frames.push(frame);
                if let Some(picture) = picture {
                    while s.recent.len() >= pictures {
                        s.recent.pop_front();
                    }
                    s.recent.push_back((at, picture));
                }
            }
        }
        Ok(())
    }
}

struct View<'a> {
    data: &'a [u8],
    pitch: usize,
    width: usize,
    height: usize,
}

impl View<'_> {
    fn bgr(&self, x: usize, y: usize) -> [u8; 3] {
        let at = y * self.pitch + x * 4;
        [self.data[at], self.data[at + 1], self.data[at + 2]]
    }

    fn light(&self, x: usize, y: usize) -> u8 {
        let [b, g, r] = self.bgr(x, y);
        ((u32::from(b) + 2 * u32::from(g) + u32::from(r)) / 4) as u8
    }

    fn copy(&self) -> Picture {
        let mut bgra = Vec::with_capacity(self.width * self.height * 4);
        for y in 0..self.height {
            bgra.extend(&self.data[y * self.pitch..y * self.pitch + self.width * 4]);
        }
        Picture { width: self.width, height: self.height, bgra }
    }
}

fn look(view: &View) -> Look {
    let (columns, rows) = GRID;
    // Not the edge: the round corners and the ring of the card are there.
    let place = |n: usize, of: usize, size: usize| (size * (2 * n + 1) / (2 * of)).min(size - 1);
    (0..rows)
        .flat_map(|r| (0..columns).map(move |c| (c, r)))
        .map(|(c, r)| view.bgr(place(c, columns, view.width), place(r, rows, view.height)))
        .collect()
}

/// Refer to `Frame::strip`. A page that is black everywhere has no strip.
fn strip(view: &View) -> u32 {
    let black = |y: usize| {
        (0..32).all(|n| {
            let x = view.width * (2 * n + 1) / 64;
            view.bgr(x, y).iter().all(|v| *v <= 2)
        })
    };
    let (mut longest, mut run) = (0, 0);
    for y in 0..view.height {
        run = if black(y) { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    if longest as usize * 10 >= view.height * 9 { 0 } else { longest }
}

/// The bar codes in the view. A code is some rows high, so a look at each
/// few rows finds it; in a row, its first black cell comes after a white
/// one, on a dark page and on a light one.
fn codes(view: &View, scale: f32) -> Vec<Code> {
    let cell = pages::CELL * scale;
    let step = (pages::CODE_HEIGHT * scale / 3.0) as usize;
    let whole = (pages::CELLS as f32 * cell).ceil() as usize;
    let before = cell.round() as usize;
    let mut found: Vec<Code> = Vec::new();
    if view.width < whole + 2 || step == 0 {
        return found;
    }
    for y in (step / 2..view.height).step_by(step) {
        let mut last = view.light(before, y);
        let mut x = before + 1;
        while x + whole - before < view.width {
            let light = view.light(x, y);
            let edge = last >= 200 && light < 56;
            last = light;
            if !edge {
                x += 1;
                continue;
            }
            let left = x - before;
            let mut cells = [false; pages::CELLS];
            let mut clear = true;
            for (i, bit) in cells.iter_mut().enumerate() {
                let light = view.light(left + ((i as f32 + 0.5) * cell) as usize, y);
                *bit = light > 128;
                // A picture is a JPEG: its white and black are near.
                clear &= !(56..=199).contains(&light);
            }
            if let Some((page, count)) = pages::decode(&cells).filter(|_| clear) {
                let near =
                    |c: &Code| (c.x - left as i32).abs() < 4 && (c.y - y as i32).unsigned_abs() < 3 * step as u32;
                if !found.iter().any(near) {
                    found.push(Code { page, count, x: left as i32, y: y as i32 });
                }
                x += whole - before;
                last = view.light(x.min(view.width - 1), y);
            }
            x += 1;
        }
    }
    found
}
