//! "Who's using Nea?": the window that asks for a profile at startup, when
//! there are two or more (the rules are `profiles::start`), and where one is
//! added, edited and deleted. It runs before the profile's folders are
//! chosen and before anything of the browser is made: no engine, no tabs,
//! no settings but the theme. What it looks like is in `picker_view`.
//!
//! `run` has a message loop of its own and answers with the profile chosen.
//! This same process then goes on as that profile, and the picker stays on
//! screen, idle, until the browser's window drew itself (`leave`): there is
//! no moment without a window, and no other program comes to the front.
//!
//! A locked profile opens on its own lock screen; the picker only marks it.
//! To edit or delete one, the person proves who they are first, with the
//! same prompts that unlock it (`hello`).

use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmExtendFrameIntoClientArea,
            Gdi::{
                BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, GetMonitorInfoW, HBRUSH, HDC, HFONT,
                InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, ScreenToClient,
                SetBkColor, SetTextColor, UpdateWindow,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    anim::{self, Levels, specs},
    app::make_font_sized,
    bench::{self, protocol::Action},
    design::{self, Palette, dwm, size},
    gfx::{self, RectF, Surface},
    hello::{self, Step},
    picker_view::{self as view, Arrow, Card, Content, Item, Labels, Layout, Page, Paint},
    profile_delete, profile_launch,
    profile_lock::{self, HelloNext},
    profiles::{self, Registry},
    settings::Theme,
    storage,
    tab_groups::GroupColor,
};

/// Windows opens a window with a fade of about 200 ms.
const OPENING_FADE_MS: u32 = 250;
/// The picker goes by itself this long after the choice, should the
/// browser's window never say that it drew.
const TIMER_LEAVE: usize = 1;
const LEAVE_AT_LATEST_MS: u32 = 5_000;
/// DWMWA_CLOAK: the window is there but not on screen, so its first frame
/// is a drawn one.
const CLOAK: i32 = 13;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_SETSEL: u32 = 0x00B1;
const EM_SETCUEBANNER: u32 = 0x1501;
const EN_SETFOCUS: u32 = 0x0100;
const EN_CHANGE: u32 = 0x0300;
/// Between the well's edge and its text, in DIPs.
const FIELD_PAD: f32 = 10.0;

const NOTE_HIDDEN: &str = "You can still open this from the profile button.";
const NOTE_FIRST: &str = "This is Nea’s first profile, so it cannot be deleted.";
const NOTE_WAIT: &str = "Confirm it is you in the Windows prompt…";

/// How the picker ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Open(u32),
    Closed,
}

#[derive(Clone, Debug, Default)]
struct Form {
    /// None: a new profile.
    id: Option<u32>,
    name: String,
    /// The place of the colour in `GroupColor::ALL`.
    color: usize,
    shortcut: bool,
}

enum Screen {
    Choose,
    Form(Form),
    /// The question before `id` is deleted. The form it came from comes
    /// back with "Cancel".
    Confirm {
        id: u32,
        from: Option<Form>,
    },
}

/// What a verification of a locked profile is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Edit(u32),
    Delete(u32),
}

impl Purpose {
    fn id(self) -> u32 {
        match self {
            Purpose::Edit(id) | Purpose::Delete(id) => id,
        }
    }
}

struct Picker {
    hwnd: HWND,
    registry: Registry,
    /// The profiles, as the cards show them.
    ids: Vec<u32>,
    cards: Vec<Card>,
    screen: Screen,
    layout: Layout,
    labels: Labels,
    palette: Palette,
    theme: Theme,
    scale: f32,
    /// The size of the client area.
    width: i32,
    height: i32,
    /// How far the cards scrolled, and what the wheel still owes.
    scroll: f32,
    wheel: i32,
    focus: Item,
    /// The ring shows: the last input was a key.
    focus_shown: bool,
    hover: Option<Item>,
    pressed: Option<Item>,
    tracking: bool,
    hovers: Levels<Item>,
    presses: Levels<Item>,
    surface: Surface,
    edit: HWND,
    font: HFONT,
    note: Option<String>,
    verifying: Option<Purpose>,
    request: u64,
    /// The locked profile whose person was verified, until the cards show
    /// again.
    verified: Option<u32>,
    done: Option<Outcome>,
    /// From the start of the process to the first frame.
    first_paint_ms: Option<f64>,
}

thread_local! {
    static PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) };
    /// The field's ink, ground and brush: it asks for them while the picker
    /// is borrowed.
    static FIELD: Cell<(u32, u32, isize)> = const { Cell::new((0, 0, 0)) };
}

/// None when there is no picker, or while it is busy (a message that
/// arrives inside a call of its own).
fn with_picker<R>(f: impl FnOnce(&mut Picker) -> R) -> Option<R> {
    PICKER.with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.as_mut().map(f)))
}

/// Asks for a profile. None: the person closed the picker, or chose a
/// profile that is open (its window came to the front).
pub fn run(registry: Registry) -> Option<u32> {
    // One picker for the same profiles: the one that is open comes forward.
    if let Some(open) = profile_launch::find_picker() {
        profile_launch::bring_forward(open);
        return None;
    }
    gfx::warm_up();
    anim::refresh_reduced();
    if !open_window(registry) {
        // Never without a browser for want of a picker.
        return Some(profile_launch::last_used(&profile_launch::load()));
    }
    profile_delete::sweep();
    match message_loop() {
        Outcome::Open(id) => Some(id),
        Outcome::Closed => {
            close();
            profile_delete::wait();
            None
        }
    }
}

/// The browser's window is on screen: the picker, if there was one, goes as
/// soon as Windows ends the fade that opens that window. Any earlier and
/// both windows are half clear at once, and the desktop shows through.
pub fn leave() {
    let hwnd = PICKER.with(|cell| cell.try_borrow().ok().and_then(|slot| slot.as_ref().map(|p| p.hwnd)));
    if let Some(hwnd) = hwnd {
        unsafe {
            SetTimer(Some(hwnd), TIMER_LEAVE, OPENING_FADE_MS, None);
        }
    }
}

/// Destroys the window and everything it holds.
fn close() {
    let Some(picker) = PICKER.with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.take())) else { return };
    unsafe {
        let _ = DestroyWindow(picker.hwnd);
        let _ = DeleteObject(picker.font.into());
        let (_, _, brush) = FIELD.replace((0, 0, 0));
        let _ = DeleteObject(HBRUSH(brush as _).into());
    }
}

/// The theme of the profile used last: the picker belongs to none.
fn theme_of(id: u32) -> Theme {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Look {
        theme: Theme,
    }
    let dir = profiles::profile_dir(&storage::default_roaming_root(), id).unwrap_or_else(storage::shared_data_dir);
    storage::read_json::<Look>(&dir.join("settings.json")).theme
}

/// The window, off screen, and its field.
fn make_window() -> windows::core::Result<(HWND, HWND)> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("NeaPicker"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(instance), PCWSTR(crate::app_icon::ICON_ID as usize as _)).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
        // Where the person is looking: the screen with the pointer.
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("NeaPicker"),
            &HSTRING::from(format!("{} — {}", view::TITLE, storage::DISPLAY_NAME)),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            at.x,
            at.y,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            0,
            0,
            Some(hwnd),
            None,
            Some(instance),
            None,
        )
        .inspect_err(|_| {
            let _ = DestroyWindow(hwnd);
        })?;
        SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(profiles::MAX_NAME)), None);
        SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(w!("Name").as_ptr() as isize)));
        Ok((hwnd, edit))
    }
}

fn open_window(registry: Registry) -> bool {
    let last = profile_launch::last_used(&registry);
    let theme = theme_of(last);
    let Ok((hwnd, edit)) = make_window() else { return false };
    profile_launch::tag_picker(hwnd);
    let mut picker = Picker {
        hwnd,
        registry,
        ids: Vec::new(),
        cards: Vec::new(),
        screen: Screen::Choose,
        layout: Layout::default(),
        labels: Labels::default(),
        palette: design::palette(theme),
        theme,
        scale: design::window_scale(hwnd),
        width: 0,
        height: 0,
        scroll: 0.0,
        wheel: 0,
        focus: Item::Card(0),
        // The ring says from the start what Enter does.
        focus_shown: true,
        hover: None,
        pressed: None,
        tracking: false,
        hovers: Levels::default(),
        presses: Levels::default(),
        surface: Surface::default(),
        edit,
        font: HFONT::default(),
        note: None,
        verifying: None,
        request: 0,
        verified: None,
        done: None,
        first_paint_ms: None,
    };
    picker.read_cards();
    picker.focus_profile(last);
    picker.apply_scale();
    picker.fit_window(None);
    picker.apply_theme();
    picker.reveal_focus();
    PICKER.with(|cell| *cell.borrow_mut() = Some(picker));
    crate::app_icon::apply(hwnd);
    // A scripted run must not take the foreground from the person.
    let scripted = bench::from_env();
    if scripted {
        bench::set_enabled(hwnd, true);
    }
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        dwm::set(hwnd, CLOAK, 1);
        let _ = ShowWindow(hwnd, if scripted { SW_SHOWNOACTIVATE } else { SW_SHOW });
        let _ = UpdateWindow(hwnd);
        dwm::set(hwnd, CLOAK, 0);
        if !scripted {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    true
}

fn message_loop() -> Outcome {
    let mut msg = MSG::default();
    loop {
        if let Some(done) = with_picker(|p| p.done).flatten() {
            return done;
        }
        if !unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            return Outcome::Closed;
        }
        if msg.message == WM_KEYDOWN {
            let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
            let repeat = (msg.lParam.0 >> 30) & 1 == 1;
            // With Ctrl or Alt it is an editing chord of the field, or none.
            if !held(VK_CONTROL)
                && !held(VK_MENU)
                && with_picker(|p| p.key(VIRTUAL_KEY(msg.wParam.0 as u16), held(VK_SHIFT), repeat)) == Some(true)
            {
                continue;
            }
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl Picker {
    // ---------- what it shows ----------

    fn read_cards(&mut self) {
        let list = self.registry.list();
        self.ids = list.iter().map(|p| p.id).collect();
        self.cards = list
            .into_iter()
            .map(|p| Card {
                initial: profiles::initial(&p.name),
                color: p.color,
                locked: self.registry.lock_of(p.id).locks(),
                name: p.name,
            })
            .collect();
    }

    /// Reads the registry again: another window may have changed it.
    fn reload(&mut self) {
        let registry = profile_launch::load();
        if registry == self.registry {
            return;
        }
        let rows = self.ids.len();
        self.registry = registry;
        self.read_cards();
        if matches!(self.focus, Item::Card(n) if n >= self.ids.len()) {
            self.focus = Item::Add;
        }
        if self.ids.len() != rows {
            self.fit_window(Some(self.hwnd));
        }
        self.changed();
    }

    fn focus_profile(&mut self, id: u32) {
        self.focus = self.ids.iter().position(|i| *i == id).map_or(Item::Add, Item::Card);
    }

    fn page(&self) -> Page {
        match &self.screen {
            Screen::Choose => Page::Choose { profiles: self.ids.len() },
            Screen::Form(form) => {
                Page::Form { new: form.id.is_none(), deletable: form.id.is_some_and(|id| self.registry.deletable(id)) }
            }
            Screen::Confirm { .. } => Page::Confirm,
        }
    }

    /// Lays the page out again and draws it.
    fn changed(&mut self) {
        self.layout = view::layout(self.page(), self.width, self.height, self.scale, self.scroll, self.labels);
        self.scroll = self.scroll.clamp(0.0, self.layout.scroll_max);
        self.place_field();
        self.redraw();
    }

    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// The field sits in its well, on the form only.
    fn place_field(&self) {
        let well = matches!(self.screen, Screen::Form(_)).then(|| self.layout.rect(Item::Name)).flatten();
        unsafe {
            let Some(well) = well else {
                let _ = ShowWindow(self.edit, SW_HIDE);
                return;
            };
            let pad = (FIELD_PAD * self.scale).round();
            let line = (size::TEXT * self.scale * 1.45).round();
            let top = (well.top + (well.height() - line) / 2.0).round();
            let _ = SetWindowPos(
                self.edit,
                None,
                (well.left + pad) as i32,
                top as i32,
                (well.width() - 2.0 * pad) as i32,
                line as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    /// The window at the size its profiles need, inside the work area: in
    /// the middle of the screen it is on, or around the middle of `around`.
    fn fit_window(&mut self, around: Option<HWND>) {
        let (w, h) = view::window_size(self.ids.len());
        let px = |v: f32| (v * self.scale).round() as i32;
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let work = info.rcWork;
            let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
            let (w, h) = (px(w).min(work_w.max(1)), px(h).min(work_h.max(1)));
            let mut middle = POINT { x: work.left + work_w / 2, y: work.top + work_h / 2 };
            let mut now = RECT::default();
            if around.is_some_and(|hwnd| GetWindowRect(hwnd, &mut now).is_ok()) {
                middle = POINT { x: (now.left + now.right) / 2, y: (now.top + now.bottom) / 2 };
            }
            let left = (middle.x - w / 2).clamp(work.left, (work.right - w).max(work.left));
            let top = (middle.y - h / 2).clamp(work.top, (work.bottom - h).max(work.top));
            (self.width, self.height) = (w, h);
            let _ = SetWindowPos(self.hwnd, None, left, top, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        self.changed();
    }

    fn apply_scale(&mut self) {
        let label = view::label_font(self.scale);
        self.labels = Labels {
            startup: gfx::measure(view::STARTUP_LABEL, label),
            shortcut: gfx::measure(view::SHORTCUT_LABEL, label),
            delete: gfx::measure(view::DELETE_LABEL, view::link_font(self.scale)),
        };
        let font = make_font_sized(size::TEXT, self.scale);
        unsafe {
            SendMessageW(self.edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            let _ = DeleteObject(std::mem::replace(&mut self.font, font).into());
        }
    }

    fn apply_theme(&mut self) {
        self.palette = design::palette(self.theme);
        let pal = &self.palette;
        dwm::set(self.hwnd, dwm::DARK_MODE, pal.dark as u32);
        dwm::set(self.hwnd, dwm::CORNERS, dwm::ROUND);
        dwm::set(self.hwnd, dwm::BORDER_COLOR, pal.line.colorref().0);
        unsafe {
            // The well's own fill (`widgets::draw_well`).
            let brush = CreateSolidBrush(pal.selection.colorref());
            let (_, _, old) = FIELD.replace((pal.ink.colorref().0, pal.selection.colorref().0, brush.0 as isize));
            let _ = DeleteObject(HBRUSH(old as _).into());
            let _ = InvalidateRect(Some(self.edit), None, true);
        }
        self.redraw();
    }

    fn content(&self) -> Content<'_> {
        match &self.screen {
            Screen::Choose => Content::Choose { cards: &self.cards, startup: !self.registry.no_picker },
            Screen::Form(form) => Content::Form {
                new: form.id.is_none(),
                // Empty until there is a name: a disc of the colour alone.
                initial: if form.name.trim().is_empty() { ' ' } else { profiles::initial(&form.name) },
                color: GroupColor::ALL[form.color],
                chosen: form.color,
                shortcut: form.shortcut,
                ready: profiles::clean_name(&form.name).is_some(),
            },
            Screen::Confirm { id, .. } => {
                let place = self.ids.iter().position(|i| i == id).unwrap_or(0);
                Content::Confirm { card: &self.cards[place] }
            }
        }
    }

    fn paint(&mut self, hdc: HDC, dirty: RECT) {
        let now = Instant::now();
        let mut surface = std::mem::take(&mut self.surface);
        let level = |item: Item| (self.hovers.get(item, now), self.presses.get(item, now));
        // The field shows that it has the keyboard also after a click.
        let focus = (self.focus_shown || self.focus == Item::Name).then_some(self.focus);
        let paint = Paint {
            palette: &self.palette,
            scale: self.scale,
            width: self.width,
            height: self.height,
            layout: &self.layout,
            content: self.content(),
            focus,
            note: self.note.as_deref(),
            waiting: self.verifying.is_some(),
            level: &level,
        };
        for rect in gfx::visible_rects(hdc, self.hwnd, dirty) {
            if !surface.paint(hdc, rect, |g| view::paint(g, &paint)) {
                gfx::fill_gdi(hdc, rect, self.palette.chrome);
            }
        }
        self.surface = surface;
        if self.hovers.moving(now) || self.presses.moving(now) {
            anim::repaint(self.hwnd, None);
        } else {
            self.hovers.prune(now);
            self.presses.prune(now);
        }
        if self.first_paint_ms.is_none() {
            self.first_paint_ms = Some(crate::diag::since_process_start_ms());
        }
    }

    // ---------- pages ----------

    fn show(&mut self, screen: Screen, focus: Item) {
        self.screen = screen;
        self.focus = focus;
        self.note = None;
        self.hover = None;
        self.pressed = None;
        self.hovers = Levels::default();
        self.presses = Levels::default();
        self.changed();
        self.give_keyboard();
        self.rehover();
    }

    /// The cards, with the keyboard on the one of `id` (or on "Add").
    fn show_cards(&mut self, id: Option<u32>) {
        self.verified = None;
        self.focus = Item::Add;
        if let Some(id) = id {
            self.focus_profile(id);
        }
        self.show(Screen::Choose, self.focus);
        self.reveal_focus();
    }

    fn show_form(&mut self, form: Form) {
        unsafe {
            let _ = SetWindowTextW(self.edit, &HSTRING::from(form.name.as_str()));
        }
        let first = form.id == Some(profiles::DEFAULT_ID);
        self.show(Screen::Form(form), Item::Name);
        if first {
            self.note = Some(NOTE_FIRST.to_owned());
        }
        unsafe {
            SendMessageW(self.edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    fn new_form(&mut self) {
        let color = place_of(self.registry.next_color());
        self.show_form(Form { id: None, name: String::new(), color, shortcut: false });
    }

    /// The form of `id`, once the person is known when it is locked.
    fn edit_profile(&mut self, id: u32) {
        if self.must_verify(Purpose::Edit(id)) {
            return;
        }
        let profile = self.registry.get(id);
        let color = place_of(profile.color);
        self.show_form(Form { id: Some(id), name: profile.name, color, shortcut: false });
    }

    /// The question before `id` is deleted, unless it cannot be.
    fn ask_delete(&mut self, id: u32) {
        if !self.registry.deletable(id) {
            self.say(NOTE_FIRST);
            return;
        }
        if profile_launch::find_window(id).is_some() {
            self.say(&profile_delete::open_note(&self.registry.get(id).name));
            return;
        }
        if self.must_verify(Purpose::Delete(id)) {
            return;
        }
        let from = match std::mem::replace(&mut self.screen, Screen::Choose) {
            Screen::Form(form) => Some(form),
            _ => None,
        };
        // The button that destroys is never the one the keyboard is on.
        self.show(Screen::Confirm { id, from }, Item::Cancel);
    }

    fn back(&mut self) {
        match std::mem::replace(&mut self.screen, Screen::Choose) {
            Screen::Choose => self.done = Some(Outcome::Closed),
            Screen::Form(form) => self.show_cards(form.id),
            Screen::Confirm { from: Some(form), .. } => self.show_form(form),
            Screen::Confirm { id, from: None } => self.show_cards(Some(id)),
        }
    }

    fn say(&mut self, note: &str) {
        self.note = Some(note.to_owned());
        self.redraw();
    }

    // ---------- actions ----------

    fn act(&mut self, item: Item) {
        if self.verifying.is_some() || self.done.is_some() {
            return;
        }
        match item {
            Item::Card(n) => self.open(n),
            Item::More(n) => {
                if let Some(id) = self.ids.get(n).copied() {
                    self.edit_profile(id);
                }
            }
            Item::Add => self.new_form(),
            Item::Startup => self.toggle_startup(),
            Item::Close => self.done = Some(Outcome::Closed),
            Item::Name => self.focus_on(Item::Name),
            Item::Swatch(n) => self.pick_color(n),
            Item::Shortcut => {
                if let Screen::Form(form) = &mut self.screen {
                    form.shortcut = !form.shortcut;
                }
                self.redraw();
            }
            Item::Cancel => self.back(),
            Item::Submit => self.submit(),
            Item::Delete => {
                if let Screen::Form(Form { id: Some(id), .. }) = &self.screen {
                    self.ask_delete(*id);
                }
            }
        }
    }

    fn open(&mut self, n: usize) {
        let Some(id) = self.ids.get(n).copied() else { return };
        self.reload();
        if !self.registry.has(id) {
            self.say("That profile is not there any more.");
            return;
        }
        self.finish(id);
    }

    /// The picker's work is done: `id` opens. One that is open already
    /// comes to the front, and this process ends.
    fn finish(&mut self, id: u32) {
        if let Some(open) = profile_launch::find_window(id) {
            profile_launch::bring_forward(open);
            self.done = Some(Outcome::Closed);
            return;
        }
        self.done = Some(Outcome::Open(id));
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LEAVE, LEAVE_AT_LATEST_MS, None);
        }
    }

    fn toggle_startup(&mut self) {
        let on = self.registry.no_picker;
        match profile_launch::set_picker_at_start(on) {
            Ok(()) => {
                self.registry.no_picker = !on;
                self.note = (!on).then(|| NOTE_HIDDEN.to_owned());
            }
            Err(why) => self.note = Some(why),
        }
        self.redraw();
    }

    fn pick_color(&mut self, n: usize) {
        if let Screen::Form(form) = &mut self.screen {
            form.color = n.min(GroupColor::ALL.len() - 1);
            if matches!(self.focus, Item::Swatch(_)) {
                self.focus = Item::Swatch(form.color);
            }
        }
        self.redraw();
    }

    fn submit(&mut self) {
        match &self.screen {
            Screen::Choose => {}
            Screen::Form(form) => {
                let Some(name) = profiles::clean_name(&form.name) else {
                    self.focus_on(Item::Name);
                    return;
                };
                let color = GroupColor::ALL[form.color];
                match form.id {
                    Some(id) => match profile_launch::edit(id, &name, color) {
                        Ok(()) => {
                            self.reload();
                            self.show_cards(Some(id));
                        }
                        Err(why) => self.say(&why),
                    },
                    None => self.add(&name, color, form.shortcut),
                }
            }
            Screen::Confirm { id, .. } => self.delete(*id),
        }
    }

    /// A new profile opens at once, as from Settings.
    fn add(&mut self, name: &str, color: GroupColor, shortcut: bool) {
        match profile_launch::add(name, Some(color), shortcut) {
            Ok((id, None)) => self.finish(id),
            Ok((id, Some(why))) => {
                self.reload();
                self.show_cards(Some(id));
                self.say(&format!("“{name}” is ready, but its desktop shortcut failed: {why}"));
            }
            Err(why) => self.say(&why),
        }
    }

    fn delete(&mut self, id: u32) {
        // Another window may have locked it meanwhile.
        self.registry = profile_launch::load();
        if self.registry.has(id) && self.must_verify(Purpose::Delete(id)) {
            return;
        }
        let name = self.registry.get(id).name;
        match profile_delete::delete(id) {
            Ok(()) => {
                self.registry = profile_launch::load();
                self.read_cards();
                self.scroll = 0.0;
                self.screen = Screen::Choose;
                self.fit_window(Some(self.hwnd));
                self.show_cards(Some(profiles::DEFAULT_ID));
                self.say(&format!("“{name}” was deleted."));
            }
            Err(why) => self.say(&why),
        }
    }

    // ---------- a locked profile ----------

    /// Whether `purpose` has to wait for the person to prove who they are;
    /// the prompt is then on its way.
    fn must_verify(&mut self, purpose: Purpose) -> bool {
        let id = purpose.id();
        if !self.registry.lock_of(id).locks() || self.verified == Some(id) {
            return false;
        }
        self.request += 1;
        self.verifying = Some(purpose);
        self.say(NOTE_WAIT);
        // A script cannot answer Windows: it answers here instead, and only
        // in a test run on data of its own.
        if !script_answers() {
            hello::check(self.hwnd, Step::Availability, self.request);
        }
        true
    }

    fn hello_answer(&mut self, step: Step, request: u64, code: u8) {
        let Some(purpose) = self.verifying.filter(|_| request == self.request && !script_answers()) else { return };
        let name = self.registry.get(purpose.id()).name;
        let what = match purpose {
            Purpose::Edit(_) => "edit",
            Purpose::Delete(_) => "delete",
        };
        let password = |hwnd: HWND| {
            let message = format!("Windows Hello cannot verify you now. Type your Windows password to {what} {name}.");
            hello::password(hwnd, storage::DISPLAY_NAME.to_owned(), message, request);
        };
        match step {
            Step::Availability if profile_lock::hello_available(code) => {
                hello::verify(self.hwnd, &format!("Confirm it is you to {what} {name} in Nea"), request);
            }
            Step::Availability => password(self.hwnd),
            Step::Hello => match profile_lock::after_hello(code) {
                HelloNext::Verified => self.answered(true, None),
                HelloNext::Canceled => self.answered(false, None),
                HelloNext::Fallback => password(self.hwnd),
            },
            Step::Password => match code {
                hello::PASSWORD_VERIFIED => self.answered(true, None),
                hello::PASSWORD_CANCELED => self.answered(false, None),
                hello::PASSWORD_WRONG => self.answered(false, Some("The password did not match.")),
                _ => self.answered(false, Some("The password prompt did not open.")),
            },
            Step::SettingsAvailability => {}
        }
    }

    fn answered(&mut self, ok: bool, note: Option<&str>) {
        let Some(purpose) = self.verifying.take() else { return };
        self.note = note.map(str::to_owned);
        self.redraw();
        if !ok {
            return;
        }
        self.verified = Some(purpose.id());
        match purpose {
            Purpose::Edit(id) => self.edit_profile(id),
            // From the question itself: it was already answered.
            Purpose::Delete(id) if matches!(self.screen, Screen::Confirm { .. }) => self.delete(id),
            Purpose::Delete(id) => self.ask_delete(id),
        }
    }

    // ---------- the keyboard ----------

    fn focus_on(&mut self, item: Item) {
        self.focus = item;
        self.give_keyboard();
        self.reveal_focus();
        self.redraw();
    }

    fn give_keyboard(&self) {
        unsafe {
            let _ = SetFocus(Some(if self.focus == Item::Name { self.edit } else { self.hwnd }));
        }
    }

    /// Scrolls the cards until the one with the focus shows whole.
    fn reveal_focus(&mut self) {
        let scrolls = matches!(self.focus, Item::Card(_) | Item::Add) && matches!(self.screen, Screen::Choose);
        if let Some(card) = self.layout.rect(self.focus).filter(|_| scrolls) {
            let to = view::scroll_to(card, self.layout.grid, view::halo(self.scale), self.scroll);
            self.scroll_by(to - self.scroll);
        }
    }

    fn scroll_by(&mut self, by: f32) {
        let to = (self.scroll + by).clamp(0.0, self.layout.scroll_max);
        if to != self.scroll {
            self.scroll = to;
            self.changed();
        }
    }

    /// A key; false lets it go on to the field.
    fn key(&mut self, key: VIRTUAL_KEY, shift: bool, repeat: bool) -> bool {
        if self.done.is_some() || self.verifying.is_some() {
            return true;
        }
        let typing = self.focus == Item::Name;
        // Held down, a key that acts would go on to act on the next page.
        let acts =
            matches!(key, VK_RETURN | VK_ESCAPE) || (!typing && matches!(key, VK_SPACE | VK_DELETE | VK_F2 | VK_APPS));
        if acts && repeat {
            return true;
        }
        let shown = std::mem::replace(&mut self.focus_shown, true);
        match key {
            VK_TAB => {
                let chosen = match &self.screen {
                    Screen::Form(form) => form.color,
                    _ => 0,
                };
                if let Some(next) = view::next_stop(&self.layout.stops(chosen), Some(self.focus), shift) {
                    self.focus_on(next);
                }
                return true;
            }
            VK_ESCAPE => {
                self.back();
                return true;
            }
            VK_RETURN if typing => {
                self.submit();
                return true;
            }
            _ if typing => return false,
            VK_RETURN | VK_SPACE => {
                self.act(self.focus);
                return true;
            }
            _ => {}
        }
        if let Some(arrow) = arrow(key) {
            self.arrow(arrow);
            return true;
        }
        let here = match (self.focus, &self.screen) {
            (Item::Card(n), Screen::Choose) => self.ids.get(n).copied(),
            _ => None,
        };
        let place = digit(key).filter(|n| matches!(self.screen, Screen::Choose) && *n < self.ids.len());
        match (key, here, place) {
            (VK_F2 | VK_APPS, Some(id), _) => self.edit_profile(id),
            (VK_DELETE, Some(id), _) => self.ask_delete(id),
            (_, _, Some(n)) => {
                self.focus = Item::Card(n);
                self.act(self.focus);
            }
            _ => {
                self.focus_shown = shown;
                return false;
            }
        }
        true
    }

    fn arrow(&mut self, arrow: Arrow) {
        let count = self.ids.len() + 1;
        let at = match (self.focus, &self.screen) {
            (Item::Card(n), Screen::Choose) => Some(n),
            (Item::Add, Screen::Choose) => Some(count - 1),
            _ => None,
        };
        if let Some(at) = at {
            let to = view::step(at, count, arrow);
            self.focus_on(if to + 1 == count { Item::Add } else { Item::Card(to) });
            return;
        }
        let forward = matches!(arrow, Arrow::Right | Arrow::Down);
        match self.focus {
            Item::Swatch(n) => {
                let count = GroupColor::ALL.len();
                self.pick_color(match arrow {
                    Arrow::Home => 0,
                    Arrow::End => count - 1,
                    _ if forward => (n + 1) % count,
                    _ => (n + count - 1) % count,
                });
            }
            Item::Cancel if forward => self.focus_on(Item::Submit),
            Item::Submit if !forward => self.focus_on(Item::Cancel),
            Item::Startup if arrow == Arrow::Up => self.focus_on(Item::Card(self.ids.len() - 1)),
            _ => self.redraw(),
        }
    }

    // ---------- the pointer ----------

    fn hover_on(&mut self, item: Option<Item>) {
        if item == self.hover {
            return;
        }
        let now = Instant::now();
        if let Some(old) = self.hover {
            self.hovers.set(old, 0.0, now, specs::HOVER);
        }
        if let Some(new) = item {
            self.hovers.set(new, 1.0, now, specs::HOVER);
        }
        self.hover = item;
        self.redraw();
    }

    /// What is under the pointer after the page changed under it. Not in a
    /// scripted run: the pointer there is the person's.
    fn rehover(&mut self) {
        if bench::from_env() {
            return;
        }
        let mut at = POINT::default();
        let over = unsafe {
            GetCursorPos(&mut at).is_ok()
                && WindowFromPoint(at) == self.hwnd
                && ScreenToClient(self.hwnd, &mut at).as_bool()
        };
        self.hover_on(if over { self.layout.hit(at.x, at.y) } else { None });
    }

    fn press(&mut self, item: Item) {
        self.focus_shown = false;
        self.pressed = Some(item);
        self.presses.set(item, 1.0, Instant::now(), specs::HOVER);
        // The keyboard follows the pointer, except to what no key reaches.
        match item {
            Item::More(n) => self.focus = Item::Card(n),
            Item::Close => {}
            item => self.focus = item,
        }
        self.give_keyboard();
        self.redraw();
    }

    /// A press acts when it is released where it started.
    fn release(&mut self, over: Option<Item>) {
        let Some(item) = self.pressed.take() else { return };
        self.presses.set(item, 0.0, Instant::now(), specs::HOVER);
        self.redraw();
        if over == Some(item) {
            self.act(item);
        }
    }

    // ---------- script control ----------

    fn state(&self) -> Value {
        let rect = |r: RectF| json!([r.left, r.top, r.right, r.bottom]);
        let page = match &self.screen {
            Screen::Choose => "choose",
            Screen::Form(form) if form.id.is_none() => "new",
            Screen::Form(_) => "edit",
            Screen::Confirm { .. } => "confirm",
        };
        let profiles: Vec<Value> = (self.ids.iter().zip(&self.cards))
            .map(|(id, card)| json!({ "id": id, "name": card.name, "color": card.color.name(), "locked": card.locked }))
            .collect();
        let items: Vec<Value> =
            self.layout.items().iter().map(|(i, r)| json!({ "item": i.name(), "rect": rect(*r) })).collect();
        json!({
            "picker": true,
            "page": page,
            "profiles": profiles,
            "items": items,
            "focus": self.focus.name(),
            "focus_shown": self.focus_shown,
            "note": self.note,
            "startup": !self.registry.no_picker,
            "waiting": self.verifying.is_some(),
            "scroll": [self.scroll, self.layout.scroll_max],
            "size": [self.width, self.height],
            "scale": self.scale,
            "done": self.done.map(|d| format!("{d:?}")),
            "first_paint_ms": self.first_paint_ms,
        })
    }

    fn script(&mut self, op: &str, item: Option<&str>, text: Option<String>, ok: bool) -> Result<Value, String> {
        let named = || -> Result<Item, String> {
            let name = item.ok_or("this needs an item")?;
            let found = self.layout.items().iter().map(|(i, _)| *i).find(|i| i.name() == name);
            found.ok_or_else(|| format!("no item '{name}' on this page"))
        };
        match op {
            "state" => {}
            "click" => {
                let item = named()?;
                self.press(item);
                self.release(Some(item));
            }
            "press" => {
                let item = named()?;
                self.press(item);
            }
            "hover" => {
                let item = named()?;
                self.hover_on(Some(item));
            }
            "key" => {
                let name = text.unwrap_or_default();
                let (shift, name) = name.strip_prefix("shift+").map_or((false, name.as_str()), |rest| (true, rest));
                let key = key_named(name).ok_or_else(|| format!("no key '{name}'"))?;
                self.key(key, shift, false);
            }
            "text" => {
                let Screen::Form(form) = &mut self.screen else { return Err("no field on this page".to_owned()) };
                form.name = text.unwrap_or_default();
                let name = HSTRING::from(form.name.as_str());
                unsafe {
                    let _ = SetWindowTextW(self.edit, &name);
                }
                self.redraw();
            }
            "answer" if script_answers() => self.answered(ok, None),
            "answer" => return Err("answer is only for a test run (NEA_BENCH=1 and NEA_DATA_DIR)".to_owned()),
            other => return Err(format!("no picker operation '{other}'")),
        }
        Ok(self.state())
    }
}

/// The place of `color` among the swatches.
fn place_of(color: GroupColor) -> usize {
    GroupColor::ALL.iter().position(|c| *c == color).unwrap_or(0)
}

/// A test run on data of its own: a script stands for Windows Hello there.
fn script_answers() -> bool {
    profile_lock::script_unlock_allowed(bench::from_env(), std::env::var_os("NEA_DATA_DIR").as_deref())
}

fn arrow(key: VIRTUAL_KEY) -> Option<Arrow> {
    Some(match key {
        VK_LEFT => Arrow::Left,
        VK_RIGHT => Arrow::Right,
        VK_UP => Arrow::Up,
        VK_DOWN => Arrow::Down,
        VK_HOME => Arrow::Home,
        VK_END => Arrow::End,
        _ => return None,
    })
}

/// 1 to 9, on either side of the keyboard, as a place from 0.
fn digit(key: VIRTUAL_KEY) -> Option<usize> {
    let from = |first: VIRTUAL_KEY| key.0.checked_sub(first.0).filter(|n| *n < 9).map(usize::from);
    from(VK_1).or_else(|| from(VK_NUMPAD1))
}

fn key_named(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name {
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "home" => VK_HOME,
        "end" => VK_END,
        "tab" => VK_TAB,
        "enter" => VK_RETURN,
        "space" => VK_SPACE,
        "escape" => VK_ESCAPE,
        "delete" => VK_DELETE,
        "f2" => VK_F2,
        "menu" => VK_APPS,
        _ => {
            let n: u16 = name.parse().ok().filter(|n| (1..=9).contains(n))?;
            VIRTUAL_KEY(VK_1.0 + n - 1)
        }
    })
}

/// The requests of a script. After the choice they are for the browser's
/// window, which takes the script pipe over.
fn drain() {
    while let Some(job) = bench::pop() {
        if with_picker(|p| p.done.is_some()) != Some(false) {
            let ours = with_picker(|p| p.hwnd) == Some(bench::window());
            bench::push_front(job);
            if !ours {
                bench::post();
            }
            return;
        }
        match job.action {
            Action::Picker { op, item, text, ok } => match with_picker(|p| p.script(&op, item.as_deref(), text, ok)) {
                Some(Ok(state)) => job.reply.ok(state),
                Some(Err(why)) => job.reply.error(&why),
                None => job.reply.error("the picker is busy"),
            },
            Action::Quit => {
                with_picker(|p| p.done = Some(Outcome::Closed));
                job.reply.ok(json!({}));
            }
            _ => job.reply.error("the profile picker is open: no browser window yet"),
        }
    }
}

fn point(lparam: LPARAM) -> (i32, i32) {
    ((lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn on_mouse_move(hwnd: HWND, x: i32, y: i32) {
    with_picker(|p| {
        if !p.tracking {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                ..Default::default()
            };
            p.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }
        // While a button is held only the item it went down on lights.
        let held = p.pressed;
        p.hover_on(p.layout.hit(x, y).filter(|item| held.is_none_or(|held| held == *item)));
    });
}

fn on_mouse_down(hwnd: HWND, x: i32, y: i32) {
    let pressed = with_picker(|p| {
        let item = p.layout.hit(x, y).filter(|_| p.verifying.is_none() && p.done.is_none());
        if let Some(item) = item {
            p.press(item);
        }
        item.is_some()
    });
    if pressed == Some(true) {
        unsafe {
            SetCapture(hwnd);
        }
    }
}

fn on_mouse_up(x: i32, y: i32) {
    with_picker(|p| p.release(p.layout.hit(x, y)));
    unsafe {
        let _ = ReleaseCapture();
    }
}

fn on_field(notice: u32, field: HWND) {
    match notice {
        EN_CHANGE => {
            let text = crate::widgets::window_text(field);
            with_picker(|p| {
                if let Screen::Form(form) = &mut p.screen {
                    form.name = text;
                }
                p.redraw();
            });
        }
        EN_SETFOCUS => {
            with_picker(|p| {
                p.focus = Item::Name;
                p.redraw();
            });
        }
        _ => {}
    }
}

fn on_wheel(delta: i16) {
    with_picker(|p| {
        p.wheel += i32::from(delta);
        let notches = p.wheel / WHEEL_DELTA as i32;
        p.wheel -= notches * WHEEL_DELTA as i32;
        p.scroll_by(-(notches as f32) * view::row_step(p.scale));
        p.rehover();
    });
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let (x, y) = point(lparam);
    match msg {
        // The whole window is the client area; Windows keeps the shadow and
        // the round corners of a window with a caption.
        WM_NCCALCSIZE if wparam.0 != 0 => {}
        WM_NCHITTEST => {
            let mut at = POINT { x, y };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut at);
            }
            let caption =
                with_picker(|p| (at.y as f32) < view::CAPTION * p.scale && p.layout.hit(at.x, at.y).is_none());
            return LRESULT(if caption == Some(true) { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_picker(|p| p.paint(hdc, ps.rcPaint));
            let _ = EndPaint(hwnd, &ps);
        },
        WM_CTLCOLOREDIT => {
            let (ink, ground, brush) = FIELD.get();
            unsafe {
                SetTextColor(HDC(wparam.0 as _), COLORREF(ink));
                SetBkColor(HDC(wparam.0 as _), COLORREF(ground));
            }
            return LRESULT(brush);
        }
        WM_COMMAND if lparam.0 != 0 => on_field((wparam.0 >> 16) as u32 & 0xFFFF, HWND(lparam.0 as _)),
        WM_MOUSEMOVE => on_mouse_move(hwnd, x, y),
        WM_MOUSELEAVE => {
            with_picker(|p| {
                p.tracking = false;
                p.hover_on(None);
            });
        }
        WM_LBUTTONDOWN => on_mouse_down(hwnd, x, y),
        WM_LBUTTONUP => on_mouse_up(x, y),
        // Lost to another window: the press does not act. After a release
        // there is no press left.
        WM_CAPTURECHANGED => {
            with_picker(|p| p.release(None));
        }
        WM_RBUTTONUP => {
            with_picker(|p| {
                if let Some(Item::Card(n) | Item::More(n)) = p.layout.hit(x, y) {
                    p.act(Item::More(n));
                }
            });
        }
        WM_MOUSEWHEEL => on_wheel((wparam.0 >> 16) as u16 as i16),
        WM_ACTIVATE if wparam.0 & 0xFFFF != WA_INACTIVE as usize => {
            with_picker(|p| {
                if matches!(p.screen, Screen::Choose) && p.done.is_none() {
                    p.reload();
                }
                p.give_keyboard();
            });
        }
        WM_DPICHANGED => {
            with_picker(|p| {
                p.scale = design::window_scale(hwnd);
                p.apply_scale();
                p.fit_window(Some(hwnd));
            });
            crate::app_icon::apply(hwnd);
        }
        WM_SETTINGCHANGE => {
            anim::refresh_reduced();
            with_picker(|p| p.apply_theme());
            return default();
        }
        hello::WM_APP_LOCK => {
            if let Some(step) = Step::from_wparam(wparam.0) {
                let (request, code) = hello::unpack(lparam.0);
                with_picker(|p| p.hello_answer(step, request, code));
            }
        }
        bench::WM_APP_BENCH => drain(),
        WM_CLOSE => {
            with_picker(|p| p.done = p.done.or(Some(Outcome::Closed)));
        }
        WM_TIMER if wparam.0 == TIMER_LEAVE => close(),
        _ if msg == profile_launch::activate_message() => profile_launch::come_forward(hwnd),
        _ => return default(),
    }
    LRESULT(0)
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/profile_picker.rs"]
#[rustfmt::skip]
mod tests;
