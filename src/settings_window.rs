//! Settings (Ctrl+,): one small native window with plain controls — no web
//! view for the interface. A side list of sections shows one page at a time.
//! It has no title bar: its top is a band with the page's name and the
//! window's buttons, the ones of the main window (`frame`). A page is cards
//! on the shell's ground, one row for each setting: its name at the left and
//! its control at the right.
//!
//! The controls are the system's where they bring behaviour (edits, lists,
//! check boxes) and Nea draws all of them: the switches, the buttons, the
//! selects (`select`, which open the app's own menu) with `widgets`, and the
//! lists here (`paint_list`), with the thumb of `list_scroll`. The window
//! edits a copy of the settings and hands every committed change to the app,
//! which applies it at once and writes settings.json. Everything it holds
//! (window, fonts, brushes) is freed when it closes.

use std::cell::{Cell, RefCell};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DT_LEFT, DT_NOPREFIX,
            DT_SINGLELINE, DeleteDC, DeleteObject, DrawTextW, EndPaint, GetDC, HBRUSH, HDC, HFONT, HGDIOBJ,
            InvalidateRect, MapWindowPoints, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
            RDW_NOCHILDREN, RDW_NOERASE, RDW_UPDATENOW, RDW_VALIDATE, RedrawWindow, ReleaseDC, SRCCOPY, ScreenToClient,
            SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{
                BST_CHECKED, BST_UNCHECKED, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, ODT_BUTTON,
                ODT_LISTBOX, SetWindowTheme, WM_MOUSELEAVE,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                EnableWindow, GetFocus, HOT_KEY_MODIFIERS, IsWindowEnabled, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
                MOD_SHIFT, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
                TrackMouseEvent, UnregisterHotKey,
            },
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    anim::{self, Levels, specs},
    design::{Palette, Rgb, dwm, size},
    extension_commands::{self, Declared},
    frame::{self, WindowButton},
    gfx::{Align, Color, Font, Painter, RectF, Surface},
    list_scroll,
    profile_lock::{self, LOCK_AFTER_CHOICES, LockOptions},
    select,
    settings::{self, FieldPosition, Settings, Theme},
    shortcuts::{self, Command},
    tabbar::Rect,
    updater,
    widgets::{self, ButtonKind},
};

const EM_GETRECT: u32 = 0x00B2;
const ID_THEME: i32 = 101;
const ID_SEARCH: i32 = 102;
const ID_SUSPEND: i32 = 103;
const ID_DISCARD: i32 = 104;
const ID_PRESSURE: i32 = 105;
const ID_AWAKE_LIST: i32 = 106;
const ID_AWAKE_EDIT: i32 = 107;
const ID_AWAKE_ADD: i32 = 108;
const ID_AWAKE_REMOVE: i32 = 109;
const ID_KEYS_LIST: i32 = 110;
const ID_KEY_EDIT: i32 = 111;
const ID_KEY_ASSIGN: i32 = 112;
const ID_KEY_RESET: i32 = 113;
const ID_SPLIT: i32 = 115;
const ID_SPLIT_LABEL: i32 = 116;
const ID_UPDATES: i32 = 117;
const ID_UPDATES_LABEL: i32 = 118;
const ID_BENCH: i32 = 119;
const ID_PASSWORDS_OFFER: i32 = 120;
const ID_PASSWORDS_IMPORT: i32 = 121;
const ID_PASSWORDS_LIST: i32 = 122;
const ID_EXT_LIST: i32 = 123;
const ID_EXT_TOGGLE: i32 = 124;
const ID_EXT_PIN: i32 = 125;
const ID_EXT_RELOAD: i32 = 126;
const ID_EXT_REMOVE: i32 = 127;
const ID_EXT_LOAD: i32 = 128;
const ID_BENCH_LABEL: i32 = 129;
const ID_TRACKERS: i32 = 130;
const ID_TRACKERS_LABEL: i32 = 131;
const ID_TAB_LAYOUT: i32 = 132;
const ID_COLLAPSED: i32 = 133;
const ID_PREVIEW: i32 = 135;
const ID_PREVIEW_LABEL: i32 = 136;
const ID_LOAD_ALL: i32 = 170;
const ID_LOAD_ALL_LABEL: i32 = 171;
const ID_COLLAPSED_LABEL: i32 = 134;
const ID_FIELD_POSITION: i32 = 137;
const ID_EXT_NOTE: i32 = 138;
// The errors of one extension: a second view of the Extensions page.
const ID_EXT_ERRORS: i32 = 200;
const ID_EXT_ERR_TITLE: i32 = 201;
const ID_EXT_ERR_LIST: i32 = 202;
const ID_EXT_ERR_DETAIL: i32 = 203;
const ID_EXT_ERR_BACK: i32 = 204;
const ID_EXT_ERR_CLEAR: i32 = 205;
const ID_EXT_ERR_COPY: i32 = 206;
/// The controls of the list of extensions, and those of the errors of
/// one: the page shows one group or the other.
const EXT_LIST_VIEW: [i32; 8] =
    [ID_EXT_NOTE, ID_EXT_LIST, ID_EXT_TOGGLE, ID_EXT_PIN, ID_EXT_RELOAD, ID_EXT_REMOVE, ID_EXT_LOAD, ID_EXT_ERRORS];
const EXT_ERRORS_VIEW: [i32; 6] =
    [ID_EXT_ERR_TITLE, ID_EXT_ERR_LIST, ID_EXT_ERR_DETAIL, ID_EXT_ERR_BACK, ID_EXT_ERR_CLEAR, ID_EXT_ERR_COPY];
const EXT_PAGE: usize = 4;
const ID_STATUS: i32 = 139;
const ID_VERSION: i32 = 140;
const ID_BOOKMARKS_BAR: i32 = 141;
const ID_BOOKMARKS_BAR_LABEL: i32 = 142;
const ID_ADDRESS_BAR: i32 = 192;
const ID_ADDRESS_BAR_LABEL: i32 = 193;
const ID_NOTIFY_NOTE: i32 = 143;
const ID_NOTIFY_FORGET: i32 = 144;
const ID_PROFILES_LIST: i32 = 145;
const ID_PROFILE_NAME: i32 = 146;
const ID_PROFILE_NEW: i32 = 147;
const ID_PROFILE_RENAME: i32 = 148;
const ID_PROFILE_OPEN: i32 = 149;
const ID_PROFILE_SHORTCUT: i32 = 150;
const ID_PROFILE_SHORTCUT_LABEL: i32 = 151;
const ID_PROFILE_LOCK: i32 = 152;
const ID_PROFILE_LOCK_LABEL: i32 = 153;
const ID_PROFILE_LOCK_AFTER_LABEL: i32 = 154;
const ID_PROFILE_LOCK_AFTER: i32 = 155;
const ID_PROFILE_LOCK_NOTE: i32 = 156;
const ID_DEFAULT_BROWSER: i32 = 157;
const ID_USAGE_LOG: i32 = 158;
const ID_USAGE_LOG_LABEL: i32 = 159;
const ID_CHECK_NOW: i32 = 190;
const ID_KEY_SEARCH: i32 = 191;
/// The side list's entries: `ID_NAV + page`.
const ID_NAV: i32 = 160;

const BN_CLICKED_CODE: u32 = 0;
// Static control styles (their constants live behind another `windows` feature).
const SS_NOTIFY: u32 = 0x0100;
const SS_ENDELLIPSIS: u32 = 0x4000;
const CLIENT_WIDTH: i32 = 760;
const CLIENT_HEIGHT: i32 = 512;
/// The width of the side list of sections.
const RAIL: i32 = 184;
/// Where a page's content starts, and its width.
const PAGE_X: i32 = 208;
const PAGE_W: i32 = 528;
/// Where the controls of a card's rows end.
const RIGHT: i32 = PAGE_X + PAGE_W - PAD;
/// The line of what Nea did last, at the foot of every page.
const STATUS_Y: i32 = CLIENT_HEIGHT - 32;
/// A row of a list, and the air around the rows in their card.
const LIST_ROW: i32 = 28;
const LIST_PAD: i32 = 4;
/// The pages, in the order of the side list.
const PAGES: [&str; 7] = ["General", "Memory", "Shortcuts", "Privacy", "Extensions", "Profiles", "About"];
/// Where the tabs go: the first thing in Settings, since the shortcut alone
/// went unnoticed (and another program may hold it).
/// On the side, icons only, and the name.
const TAB_LAYOUTS: [(bool, bool, &str); 3] =
    [(false, false, "On top"), (true, false, "On the side"), (true, true, "Side, icons only")];
/// Where the field floats over the page.
const FIELD_POSITIONS: [(FieldPosition, &str); 3] =
    [(FieldPosition::Top, "Top"), (FieldPosition::Middle, "Middle"), (FieldPosition::Bottom, "Bottom")];
const THEMES: [(Theme, &str); 3] = [(Theme::System, "System"), (Theme::Light, "Light"), (Theme::Dark, "Dark")];
const OFFER_CHOICES: [(bool, &str); 2] = [(true, "When I sign in"), (false, "Never")];

/// What the Extensiones section asks of the app (with the selected row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionCommand {
    Toggle,
    Pin,
    Reload,
    Remove,
    LoadUnpacked,
    /// Empties the list of errors of the extension.
    ClearErrors,
    /// Puts the list of errors of the extension on the clipboard.
    CopyErrors,
}

/// One extension, as the Extensions page shows it: its state, and its
/// errors, one line for each (the newest first) and its whole text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionErrors {
    pub name: String,
    /// What the buttons of the page turn: on or off, on the toolbar or not.
    pub enabled: bool,
    pub pinned: bool,
    pub lines: Vec<String>,
    pub details: Vec<String>,
}

/// Whether a control of the Extensions page shows: `errors_open` picks the
/// list of extensions or the errors of one. Any other control: yes.
pub fn extension_control_shown(id: i32, errors_open: bool) -> bool {
    if EXT_LIST_VIEW.contains(&id) {
        !errors_open
    } else if EXT_ERRORS_VIEW.contains(&id) {
        errors_open
    } else {
        true
    }
}

/// The text of the button that opens the errors of the extension picked.
pub fn errors_button_text(count: usize) -> String {
    if count == 0 { "Errors".to_string() } else { format!("Errors ({count})") }
}

/// What the Profiles group asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileCommand {
    /// A new profile with this name (already cleaned), and a desktop
    /// shortcut to it when asked.
    New {
        name: String,
        shortcut: bool,
    },
    Rename {
        id: u32,
        name: String,
    },
    Open(u32),
    /// New lock options for a profile (`profile_lock`).
    Lock {
        id: u32,
        options: LockOptions,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Label,
    Edit,
    /// An owner-drawn button made a `select`.
    Select,
    List,
    Button,
}

/// What a control stands on: its corners and its text show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    /// The side list.
    Rail,
    /// The window's own ground.
    Shell,
    Card,
}

/// The ground around an edit or a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Well {
    /// An edit in a card's row: a soft grey.
    Soft,
    /// An edit on the window's ground: white, with an edge.
    Field,
    /// A list, or a box of text: a card.
    Sheet,
}

/// How a label reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Body,
    /// A group's name inside a page.
    Heading,
    /// A page's name, at its top.
    Title,
    /// What only informs: the body's size, a quieter ink.
    Note,
}

struct State {
    hwnd: HWND,
    settings: Settings,
    commands: Vec<Command>,
    filtered_commands: Vec<Command>,
    /// The commands of the extensions, after the commands of Nea in the
    /// shortcuts list, and which of them the search keeps (places in
    /// `declared`).
    declared: Vec<Declared>,
    filtered_declared: Vec<usize>,
    children: Vec<(HWND, Kind)>,
    theme: HWND,
    search: HWND,
    suspend: HWND,
    discard: HWND,
    pressure: HWND,
    split: HWND,
    preview: HWND,
    load_all: HWND,
    bookmarks_bar: HWND,
    address_bar: HWND,
    awake_list: HWND,
    awake_edit: HWND,
    key_search: HWND,
    keys_list: HWND,
    key_edit: HWND,
    updates: HWND,
    version: HWND,
    bench: HWND,
    usage_log: HWND,
    trackers: HWND,
    check_now: HWND,
    passwords_offer: HWND,
    tab_layout: HWND,
    collapsed: HWND,
    field_position: HWND,
    /// Shortcuts another program registered system-wide: they never reach us.
    taken: Vec<shortcuts::Chord>,
    /// "Import…" was pressed: its menu opens after the state is released.
    status_after_import: bool,
    status: HWND,
    ext_list: HWND,
    ext_note: HWND,
    notify_note: HWND,
    profiles_list: HWND,
    profile_name: HWND,
    profile_shortcut: HWND,
    profile_lock: HWND,
    profile_lock_label: HWND,
    profile_lock_after_label: HWND,
    profile_lock_after: HWND,
    profile_lock_note: HWND,
    /// The side list's entries, one for each page.
    nav: Vec<HWND>,
    /// The page of each control in `children` (none: on every page).
    pages: Vec<Option<usize>>,
    fonts: Fonts,
    scale: f32,
}

/// The window's fonts, made for one scale.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Fonts {
    body: HFONT,
    heading: HFONT,
    title: HFONT,
}

impl Fonts {
    fn new(scale: f32) -> Self {
        Self {
            body: make_font(size::TEXT, 400, scale),
            heading: make_font(size::TEXT, 500, scale),
            title: make_font(16.0, 500, scale),
        }
    }

    fn of(&self, look: Look) -> HFONT {
        match look {
            Look::Body | Look::Note => self.body,
            Look::Heading => self.heading,
            Look::Title => self.title,
        }
    }

    /// The font of `self` that stands where `old` had `font`.
    fn instead_of(&self, old: &Fonts, font: HFONT) -> HFONT {
        if font == old.title {
            self.title
        } else if font == old.heading {
            self.heading
        } else {
            self.body
        }
    }

    fn delete(&self) {
        unsafe {
            for font in [self.body, self.heading, self.title] {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

/// Brushes and colours the window proc paints with. Kept apart from `State`
/// so painting never needs the state borrowed.
#[derive(Clone, Copy, Default)]
struct Colors {
    shell: (isize, u32),
    card: (isize, u32),
    soft: (isize, u32),
    ink: u32,
    muted: u32,
}

/// Who handles an extension command chosen in Settings.
type ExtensionHandler = fn(ExtensionCommand, Option<usize>);
/// Who applies the tab layout (vertical, collapsed).
type LayoutHandler = fn(bool, bool, bool);
/// Who handles what the Profiles group asks for.
type ProfileHandler = fn(ProfileCommand);
/// One row of the Profiles list: id, name and lock options.
type ProfileRow = (u32, String, LockOptions);

thread_local! {
    /// The whole window in a picture, for its next paint (`draw_at_once`).
    static PICTURE: Cell<Option<HDC>> = const { Cell::new(None) };
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static HANDLER: Cell<Option<fn(Settings)>> = const { Cell::new(None) };
    static CLOSED: Cell<Option<fn()>> = const { Cell::new(None) };
    static EXTENSION_HANDLER: Cell<Option<ExtensionHandler>> = const { Cell::new(None) };
    /// The errors of each extension, in the order of the list, as the app
    /// gave them; and the extension whose errors are open, if any.
    static EXTENSION_ERRORS: RefCell<Vec<ExtensionErrors>> = const { RefCell::new(Vec::new()) };
    static ERRORS_OPEN: Cell<Option<usize>> = const { Cell::new(None) };
    /// The commands of the extensions, as the app gave them (also before
    /// the window opens).
    static EXTENSION_COMMANDS: RefCell<Vec<Declared>> = const { RefCell::new(Vec::new()) };
    static PROFILE_HANDLER: Cell<Option<ProfileHandler>> = const { Cell::new(None) };
    /// The profiles' rows (id, name, lock options) and this window's
    /// profile, as the app gave them (also before the window opens).
    static PROFILES: RefCell<(Vec<ProfileRow>, u32)> = const { RefCell::new((Vec::new(), 0)) };
    /// Windows Hello is set up; None until the app knows.
    static LOCK_HELLO: Cell<Option<bool>> = const { Cell::new(None) };
    /// Who applies the tab layout (vertical, collapsed): the app, which keeps
    /// it in the session rather than in the settings.
    static LAYOUT_HANDLER: Cell<Option<LayoutHandler>> = const { Cell::new(None) };
    /// The layout in force, for the controls (also before the window opens).
    /// Tabs on the side, hidden, icons only.
    static TAB_LAYOUT: Cell<(bool, bool, bool)> = const { Cell::new((false, false, false)) };
    static COLORS: Cell<Colors> = Cell::new(Colors::default());
    /// The palette and scale, and the wells: read while painting, which can
    /// happen while the state is borrowed.
    static LOOK: Cell<Option<(Palette, f32)>> = const { Cell::new(None) };
    static WELLS: RefCell<Vec<Ground>> = const { RefCell::new(Vec::new()) };
    /// The cards of the pages, in DIPs.
    static CARDS: RefCell<Vec<Card>> = const { RefCell::new(Vec::new()) };
    /// The controls that stand on a card, by their handle.
    static ON_CARD: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// The row of a list under the pointer: (list, row), and how far each
    /// row's ground came in.
    static HOVERED: Cell<Option<(isize, usize)>> = const { Cell::new(None) };
    static ROW_LEVELS: RefCell<Levels<(isize, usize)>> = RefCell::new(Levels::default());
    static CAPTION: RefCell<Caption> = RefCell::new(Caption::default());
    /// The labels that only inform (`Look::Note`), drawn in a quieter ink.
    static NOTES: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// The page shown.
    static PAGE: Cell<usize> = const { Cell::new(0) };
    /// The window's ground, its buttons, and the lists' rows.
    static SURFACES: RefCell<(Surface, Surface, Surface)> = RefCell::new(Default::default());
}

/// A well of the window: where it is, on which page, and the control in it.
#[derive(Clone, Copy, Debug)]
struct Ground {
    rect: RECT,
    page: Option<usize>,
    id: i32,
    well: Well,
}

/// The window's own buttons: minimize and close.
#[derive(Default)]
struct Caption {
    over: Option<WindowButton>,
    pressed: Option<WindowButton>,
    inactive: bool,
    hover: Levels<WindowButton>,
}

const CAPTION_BUTTONS: [WindowButton; 2] = [WindowButton::Minimize, WindowButton::Close];

/// Where the window's buttons are, in a window `width` wide, in pixels.
fn caption_buttons(width: i32, scale: f32) -> [(WindowButton, Rect); 2] {
    let (w, h) = (frame::px(frame::BUTTON_W, scale), frame::px(CAPTION_H, scale));
    // As far from the edge as from the top.
    let right = width - frame::px((CAPTION_H - 28) / 2, scale);
    let left = right - 2 * w;
    [(CAPTION_BUTTONS[0], Rect::new(left, 0, left + w, h)), (CAPTION_BUTTONS[1], Rect::new(left + w, 0, right, h))]
}

enum Outcome {
    Nothing,
    Changed,
    Close,
    /// Modal steps, run once the state is no longer borrowed.
    ImportPasswords,
    /// Handed to the app once the state is no longer borrowed (it calls back
    /// into `set_extensions`).
    Extension(ExtensionCommand, Option<usize>),
    /// A tab layout (vertical, collapsed, compact) for the app, applied at once.
    Layout(bool, bool, bool),
    /// Handed to the app once the state is no longer borrowed (it calls back
    /// into `set_profiles`).
    Profile(ProfileCommand),
}

fn wide(text: &str) -> HSTRING {
    HSTRING::from(text)
}

fn make_font(px: f32, weight: i32, scale: f32) -> HFONT {
    crate::app::make_font_weighted(px, weight, scale)
}

fn text_of(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd) as usize;
        let mut buffer = vec![0u16; len + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

fn set_text(hwnd: HWND, text: &str) {
    unsafe {
        let _ = SetWindowTextW(hwnd, &wide(text));
    }
}

fn list_selection(list: HWND) -> Option<usize> {
    let index = unsafe { SendMessageW(list, LB_GETCURSEL, None, None).0 };
    (index >= 0).then_some(index as usize)
}

fn list_fill(list: HWND, rows: &[String], select: Option<usize>) {
    unsafe {
        let top = SendMessageW(list, LB_GETTOPINDEX, None, None).0;
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for row in rows {
            let text = wide(row);
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as isize)));
        }
        SendMessageW(list, LB_SETTOPINDEX, Some(WPARAM(top.max(0) as usize)), None);
        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(select.unwrap_or(usize::MAX))), None);
    }
}

thread_local! {
    /// The window was made ahead of time and waits hidden: the settings
    /// (as JSON) and the palette (as text) it was filled with.
    static PREPARED: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    /// The palette the window is coloured with (`palette_key`).
    static PAINTED_WITH: RefCell<String> = const { RefCell::new(String::new()) };
}

fn settings_key(settings: &Settings) -> String {
    serde_json::to_string(settings).unwrap_or_default()
}

/// What tells two palettes apart.
pub(crate) fn palette_key(palette: &Palette) -> String {
    format!("{palette:?}")
}

/// Makes the window ahead of time, hidden, so that opening it later only
/// shows it: its sixty controls take more than 150 ms to make, which a
/// click must not wait for. The app calls this while the person is away,
/// again and again: each call is one step of a few milliseconds (refer to
/// `STEP_BUDGET_MS`), so a key or a click that comes meanwhile waits for one
/// step at most. True when nothing is left to do.
pub fn prepare(owner: HWND, current: &Settings, palette: &Palette, on_change: fn(Settings)) -> bool {
    let open = STATE.with(|s| s.try_borrow().map_or(true, |g| g.is_some()));
    if prepared() || (open && !building()) {
        return true;
    }
    HANDLER.with(|h| h.set(Some(on_change)));
    let _doing = crate::diag::doing(&"settings:prepare", 0);
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let stale = BUILD.with(|b| b.borrow().as_ref().is_some_and(|b| (dpi as f32 / 96.0 - b.scale).abs() >= 0.01));
    if stale {
        // The screen's scale changed on the way: begin again at the new one.
        drop_build();
    }
    if !building() {
        let Ok(build) = begin(owner) else { return true };
        BUILD.with(|b| *b.borrow_mut() = Some(build));
        return false;
    }
    let Some(mut build) = BUILD.with(|b| b.borrow_mut().take()) else { return true };
    if !build.step(current, palette, true) {
        BUILD.with(|b| *b.borrow_mut() = Some(build));
        return false;
    }
    finish_prepared(current, palette);
    true
}

/// Whether a window made ahead is still being made.
pub fn building() -> bool {
    BUILD.with(|b| b.borrow().is_some())
}

/// Whether a window made ahead waits hidden.
pub fn prepared() -> bool {
    PREPARED.with(|p| p.borrow().is_some())
}

/// Lets go of a window made ahead that can no longer be used as it is
/// (the screen's scale changed).
fn discard_prepared() {
    if building() {
        drop_build();
        return;
    }
    PREPARED.with(|p| p.borrow_mut().take());
    let Some(state) = STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return };
    unsafe {
        let _ = DestroyWindow(state.hwnd);
    }
    state.fonts.delete();
}

/// The control the keyboard starts on: the side list's entry of the page
/// shown.
fn first_focus(st: &State) -> HWND {
    st.nav.get(PAGE.with(Cell::get)).copied().unwrap_or(st.hwnd)
}

/// Shows page `page` and hides the controls of the others.
fn show_page(page: usize) {
    let page = page.min(PAGES.len() - 1);
    let before = PAGE.with(|p| p.replace(page));
    if before != page {
        // What it says is of the page it was done on.
        with_state(|st| status(st, ""));
    }
    let Some((hwnd, children, pages)) = STATE.with(|s| {
        s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, st.children.clone(), st.pages.clone())))
    }) else {
        return;
    };
    unsafe {
        // Each show or hide repainted the window and its controls at once:
        // 94 of them took 35-70 ms and drew every button twice (measured).
        // Frozen, the page is drawn once, at the end.
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), None);
        let errors_open = ERRORS_OPEN.with(Cell::get).is_some();
        for ((child, _), on) in children.iter().zip(&pages) {
            let shown = on.is_none_or(|p| p == page)
                && (*on != Some(EXT_PAGE) || extension_control_shown(GetDlgCtrlID(*child), errors_open));
            let _ = ShowWindow(*child, if shown { SW_SHOWNA } else { SW_HIDE });
        }
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), None);
    }
    draw_at_once(hwnd);
}

/// Draws the window and every control in it in one frame. Each control draws
/// itself in a paint of its own, 20 to 40 of them, and the compositor took
/// frames of the page half drawn, also with `WS_EX_COMPOSITED` (recorded).
/// So all of it goes to a picture, and the picture to the window.
fn draw_at_once(hwnd: HWND) {
    unsafe {
        let mut client = RECT::default();
        if !IsWindowVisible(hwnd).as_bool() || GetClientRect(hwnd, &mut client).is_err() {
            return;
        }
        let (width, height) = (client.right, client.bottom);
        let screen = GetDC(None);
        let page = CreateCompatibleDC(Some(screen));
        let one = CreateCompatibleDC(Some(screen));
        let pictures = [page, one].map(|dc| {
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            (dc, bitmap, SelectObject(dc, bitmap.into()))
        });
        ReleaseDC(None, screen);
        let print = |target: HWND, dc: HDC, flags: i32| {
            SendMessageW(target, WM_PRINT, Some(WPARAM(dc.0 as usize)), Some(LPARAM(flags as isize)));
        };
        print(hwnd, page, PRF_CLIENT | PRF_ERASEBKGND);
        // One at a time at the origin of its own DC, and not with
        // `PRF_CHILDREN`: that moves the origin of the DC for each control,
        // and Direct2D does not follow it. From the bottom one up.
        let mut next = GetWindow(hwnd, GW_CHILD).and_then(|first| GetWindow(first, GW_HWNDLAST));
        while let Ok(child) = next {
            next = GetWindow(child, GW_HWNDPREV);
            let mut rect = RECT::default();
            if !IsWindowVisible(child).as_bool() || GetWindowRect(child, &mut rect).is_err() {
                continue;
            }
            let mut at = [POINT { x: rect.left, y: rect.top }];
            MapWindowPoints(None, Some(hwnd), &mut at);
            print(child, one, PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let _ = BitBlt(page, at[0].x, at[0].y, w, h, Some(one), 0, 0, SRCCOPY);
        }
        // In a paint of the window, with no clip around its controls: a DC
        // from `GetDCEx` had, at times, the clip of the page before.
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_CLIPCHILDREN.0 as isize));
        PICTURE.with(|p| p.set(Some(page)));
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_NOERASE | RDW_NOCHILDREN | RDW_UPDATENOW);
        let drawn = PICTURE.with(|p| p.take()).is_none();
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        for (dc, bitmap, before) in pictures {
            SelectObject(dc, before);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
        }
        // On screen already: the paints that wait would only do it again.
        let then = if drawn { RDW_VALIDATE | RDW_NOERASE } else { RDW_INVALIDATE | RDW_ERASE };
        let _ = RedrawWindow(Some(hwnd), None, None, then | RDW_ALLCHILDREN);
    }
}

/// Where the window goes: centred on its owner, a third of the way down.
fn place(owner: HWND, hwnd: HWND) {
    unsafe {
        let (mut owner_rect, mut own) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(owner, &mut owner_rect);
        let _ = GetWindowRect(hwnd, &mut own);
        let (width, height) = (own.right - own.left, own.bottom - own.top);
        let x = owner_rect.left + ((owner_rect.right - owner_rect.left) - width) / 2;
        let y = owner_rect.top + ((owner_rect.bottom - owner_rect.top) - height) / 3;
        let _ = SetWindowPos(hwnd, None, x.max(0), y.max(0), 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Opens the window, or brings it forward if it is already open.
pub fn open(owner: HWND, current: &Settings, palette: &Palette, on_change: fn(Settings)) {
    finish_build(current, palette);
    let prepared = PREPARED.with(|p| p.borrow_mut().take());
    let existing =
        STATE.with(|s| s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, first_focus(st), st.scale))));
    if let Some((hwnd, first, scale)) = existing {
        let Some((settings_was, palette_was)) = prepared else {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                if crate::omnibar::owns_foreground() {
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            return;
        };
        let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
        if (dpi as f32 / 96.0 - scale).abs() < 0.01 {
            HANDLER.with(|h| h.set(Some(on_change)));
            if palette_was != palette_key(palette) {
                set_palette(palette);
            }
            if settings_was != settings_key(current) {
                with_state(|st| {
                    st.settings = current.clone();
                    fill_all(st);
                });
            }
            place(owner, hwnd);
            show(hwnd, first);
            return;
        }
        PREPARED.with(|p| *p.borrow_mut() = Some((settings_was, palette_was)));
        discard_prepared();
    }
    HANDLER.with(|h| h.set(Some(on_change)));
    {
        let _doing = crate::diag::doing(&"settings:create", 0);
        let Ok(mut build) = begin(owner) else { return };
        build.step(current, palette, false);
    }
    PAINTED_WITH.with(|p| *p.borrow_mut() = palette_key(palette));
    let Some((hwnd, first)) = STATE.with(|s| s.borrow().as_ref().map(|st| (st.hwnd, first_focus(st)))) else { return };
    show(hwnd, first);
}

fn show(hwnd: HWND, first: HWND) {
    // A dialog appearing: 100 ms of fade.
    crate::fade::fade_in_window(hwnd, crate::anim::specs::DIALOG);
    unsafe {
        // Opened by a script while another program has the keyboard: shown
        // without taking it (see `omnibar::owns_foreground`).
        if crate::omnibar::owns_foreground() {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetFocus(Some(first));
        } else {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    draw_at_once(hwnd);
}

/// The app changed a setting itself ("Keep site awake" from a tab):
/// the window shows it, so its next change doesn't undo it.
pub fn sync(current: &Settings) {
    with_state(|st| {
        st.settings = current.clone();
        fill_all(st);
    });
}

/// Who applies a tab layout picked here.
pub fn set_layout_handler(handler: fn(bool, bool, bool)) {
    LAYOUT_HANDLER.with(|h| h.set(Some(handler)));
}

/// The app's tab layout changed (or is told for the first time): the
/// controls follow it.
pub fn set_tab_layout(vertical: bool, collapsed: bool, compact: bool) {
    TAB_LAYOUT.with(|l| l.set((vertical, collapsed, compact)));
    with_state(|st| fill_tab_layout(st));
}

fn fill_tab_layout(st: &State) {
    let (vertical, collapsed, compact) = TAB_LAYOUT.with(|l| l.get());
    let index = TAB_LAYOUTS.iter().position(|(v, c, _)| *v == vertical && (*c == compact || !vertical)).unwrap_or(0);
    let check = if collapsed { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(st.tab_layout, CB_SETCURSEL, Some(WPARAM(index)), None);
        SendMessageW(st.collapsed, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
    }
}

/// Hands a layout picked here to the app (after the state is released: the
/// app calls back into `set_tab_layout`).
fn emit_layout(vertical: bool, collapsed: bool, compact: bool) {
    TAB_LAYOUT.with(|l| l.set((vertical, collapsed, compact)));
    if let Some(handler) = LAYOUT_HANDLER.with(|h| h.get()) {
        handler(vertical, collapsed, compact);
    }
}

/// The chords among `chords` that another program holds system-wide: asked
/// by trying to register each one for an instant. Only chords with Ctrl or
/// Alt are asked (a bare F-key may be reserved by the system).
fn taken_chords(hwnd: HWND, chords: &[shortcuts::Chord]) -> Vec<shortcuts::Chord> {
    const PROBE_ID: i32 = 0x4C56;
    let mut taken = Vec::new();
    for chord in chords.iter().filter(|c| c.ctrl || c.alt) {
        let mut mods = MOD_NOREPEAT;
        for (on, m) in [(chord.ctrl, MOD_CONTROL), (chord.shift, MOD_SHIFT), (chord.alt, MOD_ALT)] {
            if on {
                mods |= m;
            }
        }
        let mods: HOT_KEY_MODIFIERS = mods;
        unsafe {
            if RegisterHotKey(Some(hwnd), PROBE_ID, mods, chord.vk).is_ok() {
                let _ = UnregisterHotKey(Some(hwnd), PROBE_ID);
            } else if !taken.contains(chord) {
                taken.push(*chord);
            }
        }
    }
    taken
}

/// Who handles the Extensiones section's buttons (the app, which owns the list).
pub fn set_extension_handler(handler: fn(ExtensionCommand, Option<usize>)) {
    EXTENSION_HANDLER.with(|h| h.set(Some(handler)));
}

/// Shows the installed extensions, a line about what they cost, and the
/// errors of each one (in the order of the rows).
pub fn set_extensions(rows: &[String], note: &str, errors: Vec<ExtensionErrors>) {
    // The open list of errors is of an extension by its place: when the
    // places change (one removed), it closes.
    let same = EXTENSION_ERRORS.with(|e| {
        let old = e.borrow();
        old.len() == errors.len() && old.iter().zip(&errors).all(|(a, b)| a.name == b.name)
    });
    EXTENSION_ERRORS.with(|e| *e.borrow_mut() = errors);
    let close = !same && ERRORS_OPEN.with(|o| o.take()).is_some();
    with_state(|st| {
        let selected = list_selection(st.ext_list).filter(|i| *i < rows.len());
        list_fill(st.ext_list, rows, selected.or(if rows.is_empty() { None } else { Some(0) }));
        set_text(st.ext_note, note);
        fill_extension_errors(st);
    });
    if close && PAGE.with(Cell::get) == EXT_PAGE {
        show_page(EXT_PAGE);
    }
}

/// The commands of the enabled extensions (their `commands`), which the
/// shortcuts list shows after the commands of Nea.
pub fn set_extension_commands(declared: Vec<Declared>) {
    EXTENSION_COMMANDS.with(|d| *d.borrow_mut() = declared.clone());
    with_state(|st| {
        st.declared = declared;
        fill_keys(st);
        show_command(st);
    });
}

/// The button "Errors (n)" of the extension picked, and the open list of
/// errors.
fn fill_extension_errors(st: &State) {
    let picked = list_selection(st.ext_list);
    let open = ERRORS_OPEN.with(Cell::get);
    EXTENSION_ERRORS.with(|errors| {
        let errors = errors.borrow();
        let count = picked.and_then(|i| errors.get(i)).map_or(0, |e| e.lines.len());
        let button = unsafe { GetDlgItem(Some(st.hwnd), ID_EXT_ERRORS).unwrap_or_default() };
        set_text(button, &errors_button_text(count));
        let one = picked.and_then(|i| errors.get(i));
        let item = |id| unsafe { GetDlgItem(Some(st.hwnd), id).unwrap_or_default() };
        // Each button says what it does to the one picked.
        set_text(item(ID_EXT_TOGGLE), if one.is_some_and(|e| e.enabled) { "Disable" } else { "Enable" });
        set_text(item(ID_EXT_PIN), if one.is_some_and(|e| e.pinned) { "Unpin" } else { "Pin" });
        unsafe {
            let _ = EnableWindow(button, count > 0);
            for id in [ID_EXT_TOGGLE, ID_EXT_PIN, ID_EXT_RELOAD, ID_EXT_REMOVE] {
                let _ = EnableWindow(item(id), one.is_some());
            }
        }
        let Some(of) = open.and_then(|i| errors.get(i)) else { return };
        let list = item(ID_EXT_ERR_LIST);
        let selected = list_selection(list).filter(|i| *i < of.lines.len());
        list_fill(list, &of.lines, selected.or(if of.lines.is_empty() { None } else { Some(0) }));
        let title = match of.lines.len() {
            0 => format!("{}: no errors since Nea started or since the list was cleared.", of.name),
            n => format!("{}: {n} error(s), the newest first. They are kept until Nea closes.", of.name),
        };
        set_text(item(ID_EXT_ERR_TITLE), &title);
        let detail = list_selection(list).and_then(|i| of.details.get(i)).map_or("", String::as_str);
        set_text(item(ID_EXT_ERR_DETAIL), detail);
        unsafe {
            let _ = EnableWindow(item(ID_EXT_ERR_CLEAR), !of.lines.is_empty());
            let _ = EnableWindow(item(ID_EXT_ERR_COPY), !of.lines.is_empty());
        }
    });
}

/// Opens the errors of the extension picked in the list, or goes back to
/// the list (`None`).
fn open_extension_errors(st: &State, index: Option<usize>) {
    ERRORS_OPEN.with(|o| o.set(index));
    fill_extension_errors(st);
    unsafe {
        let _ = PostMessageW(Some(st.hwnd), WM_COMMAND, WPARAM((ID_NAV + EXT_PAGE as i32) as usize), LPARAM(0));
    }
}

/// Keyboard handling of a dialog (Tab between controls, Enter, Esc) for the
/// window's messages. True when the message was for it and is handled.
pub fn pre_translate(msg: &MSG) -> bool {
    let hwnd = STATE.with(|s| s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| st.hwnd)));
    let Some(hwnd) = hwnd else { return false };
    unsafe {
        if msg.hwnd != hwnd && !IsChild(hwnd, msg.hwnd).as_bool() {
            return false;
        }
        IsDialogMessageW(hwnd, msg).as_bool()
    }
}

/// The height of a row of the lists, which `widgets::draw_row` draws.
fn set_row_heights(st: &State, scale: f32) {
    let row = (LIST_ROW as f32 * scale).round() as isize;
    let errors = unsafe { GetDlgItem(Some(st.hwnd), ID_EXT_ERR_LIST).unwrap_or_default() };
    for list in [st.keys_list, st.awake_list, st.ext_list, st.profiles_list, errors] {
        unsafe {
            SendMessageW(list, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(row)));
        }
    }
}

/// A size or a coordinate at the scale `from`, at the scale `to`.
fn rescaled(v: i32, from: f32, to: f32) -> i32 {
    (v as f32 * to / from).round() as i32
}

/// The window has a new DPI: Windows moved it to a screen with another
/// scale, or the scale of its screen changed. Each control keeps its place
/// and size in DIPs and gets fonts at the new scale. The window is not made
/// again: a drag across two screens continues, and the focus and the text
/// typed stay.
fn rescale(dpi: u32, suggested: Option<RECT>) {
    let to = crate::design::dpi_scale(dpi.max(96));
    let Some((hwnd, children, from, old_fonts)) = STATE.with(|s| {
        s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, st.children.clone(), st.scale, st.fonts)))
    }) else {
        return;
    };
    let fonts = Fonts::new(to);
    let scale_rect = |r: RECT| RECT {
        left: rescaled(r.left, from, to),
        top: rescaled(r.top, from, to),
        right: rescaled(r.right, from, to),
        bottom: rescaled(r.bottom, from, to),
    };
    unsafe {
        for (child, _) in &children {
            let mut rect = RECT::default();
            let _ = GetWindowRect(*child, &mut rect);
            let mut corners = [POINT { x: rect.left, y: rect.top }, POINT { x: rect.right, y: rect.bottom }];
            MapWindowPoints(None, Some(hwnd), &mut corners);
            let at =
                scale_rect(RECT { left: corners[0].x, top: corners[0].y, right: corners[1].x, bottom: corners[1].y });
            let had = HFONT(SendMessageW(*child, WM_GETFONT, None, None).0 as _);
            let new = fonts.instead_of(&old_fonts, had);
            SendMessageW(*child, WM_SETFONT, Some(WPARAM(new.0 as usize)), Some(LPARAM(0)));
            let _ = SetWindowPos(
                *child,
                None,
                at.left,
                at.top,
                at.right - at.left,
                at.bottom - at.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        if let Some(r) = suggested {
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    WELLS.with(|w| w.borrow_mut().iter_mut().for_each(|well| well.rect = scale_rect(well.rect)));
    with_state(|st| {
        st.fonts = fonts;
        st.scale = to;
        set_row_heights(st, to);
    });
    LOOK.with(|l| l.set(l.get().map(|(palette, _)| (palette, to))));
    old_fonts.delete();
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
    }
}

/// Re-colours the window (also the first time): the same pairs as the rest.
pub fn set_palette(palette: &Palette) {
    let Some((hwnd, children)) =
        STATE.with(|s| s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, st.children.clone()))))
    else {
        return;
    };
    PAINTED_WITH.with(|p| *p.borrow_mut() = palette_key(palette));
    set_colors(palette);
    theme_children(&children, palette.dark);
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
    }
    draw_at_once(hwnd);
}

/// The brushes and the colours of the window and its caption.
fn set_colors(palette: &Palette) {
    let Some((hwnd, scale)) =
        STATE.with(|s| s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, st.scale))))
    else {
        return;
    };
    let old = COLORS.with(|c| c.get());
    unsafe {
        for (brush, _) in [old.shell, old.card, old.soft] {
            if brush != 0 {
                let _ = DeleteObject(HBRUSH(brush as _).into());
            }
        }
        let ground = |color: Rgb| (CreateSolidBrush(color.colorref()).0 as isize, color.colorref().0);
        COLORS.with(|c| {
            c.set(Colors {
                shell: ground(palette.chrome),
                card: ground(palette.field),
                soft: ground(palette.selection),
                ink: palette.ink.colorref().0,
                muted: palette.ink_muted.colorref().0,
            })
        });
        LOOK.with(|l| l.set(Some((*palette, scale))));
        dwm::set(hwnd, dwm::DARK_MODE, palette.dark as u32);
        dwm::set(hwnd, dwm::CORNERS, dwm::ROUND);
        dwm::set(hwnd, dwm::BORDER_COLOR, palette.line_strong.colorref().0);
    }
}

/// The system theme of each control, light or dark.
fn theme_children(children: &[(HWND, Kind)], dark: bool) {
    unsafe {
        for &(child, kind) in children {
            let _ = match (dark, kind) {
                (_, Kind::Label) => Ok(()),
                (true, Kind::Edit) => SetWindowTheme(child, w!("DarkMode_CFD"), PCWSTR::null()),
                (true, _) => SetWindowTheme(child, w!("DarkMode_Explorer"), PCWSTR::null()),
                (false, Kind::Edit) => SetWindowTheme(child, PCWSTR::null(), PCWSTR::null()),
                (false, _) => SetWindowTheme(child, w!("Explorer"), PCWSTR::null()),
            };
        }
    }
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// One control of the window, made by a later step.
struct Spec {
    class: PCWSTR,
    text: String,
    style: u32,
    /// The soft ground around an edit or a list, which the window draws.
    well: Option<Well>,
    rect: (i32, i32, i32, i32),
    id: i32,
    kind: Kind,
    look: Look,
    on: On,
    /// The page it is on; none: on every page (the side list, the status
    /// line).
    page: Option<usize>,
}

/// A group of rows on one white card, with a hairline between two rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Card {
    page: usize,
    y: i32,
    rows: i32,
}

impl Card {
    /// The top of its row `index`.
    fn row(&self, index: i32) -> i32 {
        self.y + ROW * index
    }

    fn bottom(&self) -> i32 {
        self.row(self.rows)
    }
}

/// The controls and the cards of the window, each on the page being laid
/// out.
struct Sheet {
    list: Vec<Spec>,
    cards: Vec<Card>,
    page: Option<usize>,
    on: On,
}

/// The band at the window's top: the page's name and the window's buttons,
/// on one centre line. It moves the window.
const CAPTION_H: i32 = 44;
/// Where the content of a page starts.
const TOP: i32 = 52;
/// A row of a card, and the air at its two ends.
const ROW: i32 = 38;
const PAD: i32 = 14;
/// Between two cards.
const GAP: i32 = 14;
/// The height of a control in a card's row, and of a field on the page.
const CONTROL_H: i32 = 26;
const FIELD_H: i32 = 30;
/// A select's width: one for the whole window, so their left edges line up.
const SELECT_W: i32 = 176;
/// The place of a switch: larger than what is drawn, for the focus ring.
const SWITCH: (i32, i32) = (38, 26);
/// One line of text, centred in the height of its control.
const SS_CENTERIMAGE: u32 = 0x0200;

impl Sheet {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        class: PCWSTR,
        text: &str,
        style: u32,
        well: Option<Well>,
        rect: (i32, i32, i32, i32),
        id: i32,
        kind: Kind,
        look: Look,
    ) {
        let (page, on) = (self.page, self.on);
        self.list.push(Spec { class, text: text.to_string(), style, well, rect, id, kind, look, on, page });
    }

    fn page(&mut self, index: usize) {
        self.page = Some(index);
        self.on = On::Shell;
        self.text(PAGES[index], (PAGE_X, 8, PAGE_W - 80, 28), -1, SS_CENTERIMAGE, Look::Title);
    }

    /// A card of `rows` rows at `y`: what is added next stands on it, until
    /// `shell`.
    fn card(&mut self, y: i32, rows: i32) -> Card {
        let card = Card { page: self.page.unwrap_or(0), y, rows };
        self.cards.push(card);
        self.on = On::Card;
        card
    }

    /// What is added next stands on the window's own ground.
    fn shell(&mut self) {
        self.on = On::Shell;
    }

    fn text(&mut self, text: &str, rect: (i32, i32, i32, i32), id: i32, style: u32, look: Look) {
        self.add(w!("STATIC"), text, style, None, rect, id, Kind::Label, look);
    }

    /// The name of the row at `y`, up to `right` (its control).
    fn label(&mut self, text: &str, y: i32, id: i32, right: i32, style: u32, look: Look) {
        // A pixel short of the row on each side: the hairlines are there.
        let rect = (PAGE_X + PAD, y + 1, right - 8 - PAGE_X - PAD, ROW - 2);
        self.text(text, rect, id, SS_CENTERIMAGE | style, look);
    }

    fn heading(&mut self, text: &str, y: i32) {
        self.text(text, (PAGE_X, y, PAGE_W, 20), -1, SS_CENTERIMAGE, Look::Heading);
    }

    /// A line on the window's ground that only informs.
    fn note(&mut self, text: &str, y: i32, lines: i32, id: i32) {
        let style = if lines == 1 { SS_ENDELLIPSIS | SS_CENTERIMAGE } else { 0 };
        self.text(text, (PAGE_X, y, PAGE_W, 18 * lines), id, style, Look::Note);
    }

    /// A row that is on or off: its name, which toggles it too, and a
    /// switch at the right end. The switch is a check box (Space, Tab and
    /// what a screen reader says come with it), drawn by `widgets`.
    fn switch_row(&mut self, id: i32, label_id: i32, text: &str, y: i32) {
        let (w, h) = SWITCH;
        let style = WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32;
        // The switch ends where the other controls do; its ring goes past it.
        let x = RIGHT + widgets::SWITCH_MARGIN as i32 - w;
        self.add(w!("BUTTON"), text, style, None, (x, y + (ROW - h) / 2, w, h), id, Kind::Button, Look::Body);
        self.label(text, y, label_id, x, SS_NOTIFY, Look::Body);
    }

    /// A row with a select at its right end.
    fn select_row(&mut self, text: &str, id: i32, label_id: i32, y: i32) {
        let x = RIGHT - SELECT_W;
        let style = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
        self.label(text, y, label_id, x, 0, Look::Body);
        let rect = (x, y + (ROW - CONTROL_H) / 2, SELECT_W, CONTROL_H);
        self.add(w!("BUTTON"), "", style, None, rect, id, Kind::Select, Look::Body);
    }

    /// A row with a short number field at its right end.
    fn number_row(&mut self, text: &str, id: i32, y: i32) {
        let x = RIGHT - 72;
        self.label(text, y, -1, x, 0, Look::Body);
        self.edit_with(id, (x, y + (ROW - CONTROL_H) / 2, 72, CONTROL_H), ES_NUMBER | ES_RIGHT);
    }

    fn edit(&mut self, id: i32, rect: (i32, i32, i32, i32)) {
        self.edit_with(id, rect, 0);
    }

    fn edit_with(&mut self, id: i32, rect: (i32, i32, i32, i32), more: i32) {
        let style = WS_TABSTOP.0 | (ES_AUTOHSCROLL | more) as u32;
        let well = if self.on == On::Card { Well::Soft } else { Well::Field };
        self.add(w!("EDIT"), "", style, Some(well), rect, id, Kind::Edit, Look::Body);
    }

    /// A box of text that wraps and scrolls, and the person can select and
    /// copy but not change.
    fn read_only(&mut self, id: i32, rect: (i32, i32, i32, i32)) {
        let style = WS_TABSTOP.0 | WS_VSCROLL.0 | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
        self.add(w!("EDIT"), "", style, Some(Well::Sheet), rect, id, Kind::Edit, Look::Body);
    }

    /// A list on a card of its own: `paint_list` draws its rows and
    /// `list_scroll` scrolls it.
    fn rows(&mut self, id: i32, y: i32, count: i32) {
        let style = WS_TABSTOP.0 | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32;
        let rect = (PAGE_X, y, PAGE_W, list_height(count));
        self.add(w!("LISTBOX"), "", style, Some(Well::Sheet), rect, id, Kind::List, Look::Body);
    }

    /// Buttons `h` high side by side from `x`, 6 px apart.
    fn buttons(&mut self, x: i32, y: i32, h: i32, all: &[(&str, i32, i32)]) {
        let style = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
        let mut x = x;
        for (text, id, w) in all {
            self.add(w!("BUTTON"), text, style, None, (x, y, *w, h), *id, Kind::Button, Look::Body);
            x += w + 6;
        }
    }

    /// The same, ending at `right`.
    fn buttons_to(&mut self, right: i32, y: i32, h: i32, all: &[(&str, i32, i32)]) {
        let width: i32 = all.iter().map(|(_, _, w)| w + 6).sum::<i32>() - 6;
        self.buttons(right - width, y, h, all);
    }
}

/// The height of a card around a list of `count` rows.
const fn list_height(count: i32) -> i32 {
    LIST_ROW * count + 2 * LIST_PAD
}

/// Everything of the window, in DIPs, in the order it is made (the order of
/// the Tab key): the side list, each page, then what every page shares.
fn sheet() -> Sheet {
    let mut s = Sheet { list: Vec::new(), cards: Vec::new(), page: None, on: On::Rail };
    let (x, w, end) = (PAGE_X, PAGE_W, PAGE_X + PAGE_W);
    let mid = (ROW - CONTROL_H) / 2;

    for (i, name) in PAGES.iter().enumerate() {
        let rect = (12, TOP - 2 + 32 * i as i32, RAIL - 24, 30);
        let style = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
        s.add(w!("BUTTON"), name, style, None, rect, ID_NAV + i as i32, Kind::Button, Look::Body);
    }

    // General: how it looks and where things go; what shows; the web.
    s.page(0);
    let card = s.card(TOP, 3);
    s.select_row("Theme", ID_THEME, -1, card.row(0));
    s.select_row("Tabs", ID_TAB_LAYOUT, -1, card.row(1));
    s.select_row("Field position", ID_FIELD_POSITION, -1, card.row(2));
    let card = s.card(card.bottom() + GAP, 5);
    s.switch_row(ID_ADDRESS_BAR, ID_ADDRESS_BAR_LABEL, "Toolbar with the address at the top", card.row(0));
    s.switch_row(ID_BOOKMARKS_BAR, ID_BOOKMARKS_BAR_LABEL, "Show bookmarks bar", card.row(1));
    s.switch_row(ID_COLLAPSED, ID_COLLAPSED_LABEL, "Hide tabs", card.row(2));
    s.switch_row(ID_PREVIEW, ID_PREVIEW_LABEL, "Page preview on hover", card.row(3));
    s.switch_row(ID_SPLIT, ID_SPLIT_LABEL, "Split view", card.row(4));
    let card = s.card(card.bottom() + GAP, 2);
    s.label("Search engine, with {q}", card.row(0), -1, x + 200, 0, Look::Body);
    s.edit(ID_SEARCH, (x + 200, card.row(0) + mid, RIGHT - x - 200, CONTROL_H));
    s.label("Open links from other apps in Nea", card.row(1), -1, RIGHT - 160, 0, Look::Body);
    s.buttons_to(RIGHT, card.row(1) + mid, CONTROL_H, &[("Make Nea the default…", ID_DEFAULT_BROWSER, 160)]);

    // Memory: when tabs sleep, and the sites that never do.
    s.page(1);
    let card = s.card(TOP, 4);
    s.number_row("Put tabs to sleep after (seconds)", ID_SUSPEND, card.row(0));
    s.number_row("Discard them after (minutes, 0 = never)", ID_DISCARD, card.row(1));
    s.number_row("Sleep all tabs at memory use (%)", ID_PRESSURE, card.row(2));
    s.switch_row(ID_LOAD_ALL, ID_LOAD_ALL_LABEL, "Load every tab at start, then sleep them", card.row(3));
    s.shell();
    let y = card.bottom() + GAP + 4;
    s.heading("Sites that never sleep", y);
    s.rows(ID_AWAKE_LIST, y + 26, 4);
    let y = y + 26 + list_height(4) + 10;
    s.edit(ID_AWAKE_EDIT, (x, y, w - 2 * (80 + 6), FIELD_H));
    s.buttons_to(end, y, FIELD_H, &[("Add", ID_AWAKE_ADD, 80), ("Remove", ID_AWAKE_REMOVE, 80)]);
    s.note("They use more memory than the others.", y + FIELD_H + 8, 1, -1);

    // Shortcuts.
    s.page(2);
    s.edit(ID_KEY_SEARCH, (x, TOP, w, FIELD_H));
    let y = TOP + FIELD_H + 10;
    s.rows(ID_KEYS_LIST, y, 10);
    let y = y + list_height(10) + 10;
    s.edit(ID_KEY_EDIT, (x, y, w - 2 * (80 + 6), FIELD_H));
    s.buttons_to(end, y, FIELD_H, &[("Assign", ID_KEY_ASSIGN, 80), ("Reset", ID_KEY_RESET, 80)]);
    s.note("Example: Ctrl+Shift+O or F6, F7. Empty: none.", y + FIELD_H + 8, 1, -1);

    // Privacy: trackers, notifications, passwords.
    s.page(3);
    let card = s.card(TOP, 2);
    s.switch_row(ID_TRACKERS, ID_TRACKERS_LABEL, "Block third-party cookies and trackers", card.row(0));
    // The sites that asked to notify: Nea asks each one once.
    s.label("", card.row(1), ID_NOTIFY_NOTE, RIGHT - 72, SS_ENDELLIPSIS, Look::Body);
    s.buttons_to(RIGHT, card.row(1) + mid, CONTROL_H, &[("Forget", ID_NOTIFY_FORGET, 72)]);
    s.shell();
    let y = card.bottom() + GAP + 4;
    s.heading("Passwords", y);
    let card = s.card(y + 26, 2);
    s.select_row("Offer to save", ID_PASSWORDS_OFFER, -1, card.row(0));
    s.label("Saved passwords", card.row(1), -1, RIGHT - 190, 0, Look::Body);
    let all = [("Show saved…", ID_PASSWORDS_LIST, 100), ("Import…", ID_PASSWORDS_IMPORT, 80)];
    s.buttons_to(RIGHT, card.row(1) + mid, CONTROL_H, &all);

    // Extensions.
    s.page(EXT_PAGE);
    s.note("", TOP, 2, ID_EXT_NOTE);
    let y = TOP + 36 + 10;
    s.rows(ID_EXT_LIST, y, 11);
    let y = y + list_height(11) + 10;
    let all = [
        ("Enable", ID_EXT_TOGGLE, 72),
        ("Pin", ID_EXT_PIN, 60),
        ("Reload", ID_EXT_RELOAD, 68),
        ("Errors", ID_EXT_ERRORS, 84),
        ("Remove…", ID_EXT_REMOVE, 80),
    ];
    s.buttons(x, y, FIELD_H, &all);
    s.buttons_to(end, y, FIELD_H, &[("Load unpacked…", ID_EXT_LOAD, 116)]);
    // The errors of the extension picked, in place of the list: the lines,
    // and the whole text of the picked one in a box of its own.
    s.note("", TOP, 2, ID_EXT_ERR_TITLE);
    let y = TOP + 36 + 10;
    s.rows(ID_EXT_ERR_LIST, y, 6);
    let y = y + list_height(6) + 10;
    s.read_only(ID_EXT_ERR_DETAIL, (x, y, w, 130));
    let y = y + 130 + 10;
    s.buttons(x, y, FIELD_H, &[("Back", ID_EXT_ERR_BACK, 72)]);
    s.buttons_to(end, y, FIELD_H, &[("Clear", ID_EXT_ERR_CLEAR, 72), ("Copy", ID_EXT_ERR_COPY, 72)]);

    // Profiles: the list, what acts on it, and the lock of the one picked.
    // A name typed in the field makes a new profile or renames the one
    // picked.
    s.page(5);
    s.note(
        "A profile keeps its own tabs, spaces, bookmarks, history, passwords and site sign-ins, in its own window.",
        TOP,
        2,
        -1,
    );
    let y = TOP + 36 + 10;
    s.rows(ID_PROFILES_LIST, y, 4);
    let y = y + list_height(4) + 10;
    let all = [("New profile", ID_PROFILE_NEW, 92), ("Rename", ID_PROFILE_RENAME, 72), ("Open", ID_PROFILE_OPEN, 64)];
    s.edit(ID_PROFILE_NAME, (x, y, w - 92 - 72 - 64 - 3 * 6, FIELD_H));
    s.buttons_to(end, y, FIELD_H, &all);
    let card = s.card(y + FIELD_H + GAP, 1);
    s.switch_row(
        ID_PROFILE_SHORTCUT,
        ID_PROFILE_SHORTCUT_LABEL,
        "Add a desktop shortcut for a new profile",
        card.row(0),
    );
    // The lock of the profile picked in the list (`profile_lock`).
    let card = s.card(card.bottom() + GAP, 2);
    s.switch_row(ID_PROFILE_LOCK, ID_PROFILE_LOCK_LABEL, "Ask for Windows Hello to open it", card.row(0));
    s.select_row("Lock after", ID_PROFILE_LOCK_AFTER, ID_PROFILE_LOCK_AFTER_LABEL, card.row(1));
    s.shell();
    s.note("", card.bottom() + 8, 1, ID_PROFILE_LOCK_NOTE);

    // About: the version, updates, and what tests use.
    s.page(6);
    let card = s.card(TOP, 2);
    s.label("", card.row(0), ID_VERSION, RIGHT - 92, SS_ENDELLIPSIS, Look::Body);
    let text = check_button_text(updater::ready_version().is_some());
    s.buttons_to(RIGHT, card.row(0) + mid, CONTROL_H, &[(text, ID_CHECK_NOW, 92)]);
    s.switch_row(ID_UPDATES, ID_UPDATES_LABEL, "Check for a new version every 4 hours", card.row(1));
    s.shell();
    let y = card.bottom() + GAP + 4;
    s.heading("Testing", y);
    let card = s.card(y + 26, 2);
    s.switch_row(ID_BENCH, ID_BENCH_LABEL, "Script control (local pipe)", card.row(0));
    s.switch_row(ID_USAGE_LOG, ID_USAGE_LOG_LABEL, "Keep a usage log on this computer", card.row(1));
    s.shell();
    s.note(
        "The log has memory, processor time, tabs and errors, once a minute, in usage.log in the data folder. \
         Nea does not send it.",
        card.bottom() + 8,
        2,
        -1,
    );

    // On every page: what Nea did last. Empty until it does something: a
    // change here applies at once, so there is nothing to confirm.
    s.page = None;
    s.shell();
    s.note("", STATUS_Y, 1, ID_STATUS);

    s
}

/// How long one step of the window made ahead may hold the UI thread.
const STEP_BUDGET_MS: f64 = 6.0;
/// What one more piece of work costs at most (measured: an edit or a list
/// 1-6 ms, a label or a button about 1 ms).
fn unit_cost_ms(kind: Kind) -> f64 {
    match kind {
        Kind::Edit | Kind::List => 3.0,
        Kind::Label | Kind::Button | Kind::Select => 1.0,
    }
}

/// Whether one more piece of work, which costs about `next_ms`, still fits
/// in the step after `spent_ms`. The first piece of a step (`first`) always
/// runs, so each step makes progress, also with a piece over the budget.
fn fits_in_step(first: bool, spent_ms: f64, next_ms: f64) -> bool {
    first || spent_ms + next_ms <= STEP_BUDGET_MS
}

/// The pieces of work after the controls, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    /// The values of the select with this index among the selects.
    SelectTexts(usize),
    /// The row height of the lists, the wells and the hovers.
    Details,
    /// The chords other programs hold, and the state.
    State,
    /// The colours of the window and its caption.
    Colors,
    /// The themes of the controls from this index, `THEME_CHUNK` at a time.
    Themes(usize),
    /// The values of the fields.
    Fields,
    /// The rows of the shortcuts list from this index, `KEYS_CHUNK` at a time.
    Keys(usize),
}

const THEME_CHUNK: usize = 16;
const KEYS_CHUNK: usize = 16;
const SELECT_COUNT: usize = 5;

/// The piece that follows `step`, for `children` controls and `keys` rows
/// of the shortcuts list; none after the last one.
fn next_finish(step: Finish, children: usize, keys: usize) -> Option<Finish> {
    Some(match step {
        Finish::SelectTexts(i) if i + 1 < SELECT_COUNT => Finish::SelectTexts(i + 1),
        Finish::SelectTexts(_) => Finish::Details,
        Finish::Details => Finish::State,
        Finish::State => Finish::Colors,
        Finish::Colors => Finish::Themes(0),
        Finish::Themes(i) if i + THEME_CHUNK < children => Finish::Themes(i + THEME_CHUNK),
        Finish::Themes(_) => Finish::Fields,
        Finish::Fields => Finish::Keys(0),
        Finish::Keys(i) if i + KEYS_CHUNK < keys => Finish::Keys(i + KEYS_CHUNK),
        Finish::Keys(_) => return None,
    })
}

/// The window made ahead in steps: each step is a few milliseconds of the
/// UI thread, so the person's input is never held for the whole window.
struct Build {
    hwnd: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    scale: f32,
    fonts: Fonts,
    specs: Vec<Spec>,
    children: Vec<(HWND, Kind)>,
    wells: Vec<Ground>,
    /// The next piece of the controls (two for each: made, then its font);
    /// past the last one, `finish` runs.
    next: usize,
    finish: Option<Finish>,
}

thread_local! {
    static BUILD: RefCell<Option<Build>> = const { RefCell::new(None) };
}

/// Loads the system theme of the control classes once, on a thread of its
/// own: the first combo box of the process spent about 6 ms more than the
/// next ones in its theme. The handles stay open, so the data stays loaded.
fn warm_themes() {
    static WARMED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    WARMED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("themes".into()).stack_size(64 * 1024).spawn(|| unsafe {
            for class in [w!("Combobox"), w!("Edit"), w!("Listbox"), w!("Button"), w!("Scrollbar")] {
                let _ = windows::Win32::UI::Controls::OpenThemeData(None, class);
            }
        });
    });
}

/// Makes the window itself (hidden) and its fonts: the first step.
fn begin(owner: HWND) -> windows::core::Result<Build> {
    warm_themes();
    NOTES.with(|n| n.borrow_mut().clear());
    ON_CARD.with(|n| n.borrow_mut().clear());
    let sheet = sheet();
    CARDS.with(|c| *c.borrow_mut() = sheet.cards);
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("NeaSettings"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(instance), PCWSTR(crate::app_icon::ICON_ID as usize as _)).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
        let dpi = GetDpiForWindow(owner).max(96);
        let scale = dpi as f32 / 96.0;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let ex_style = WS_EX_CONTROLPARENT;
        // No frame: the client area is the whole window (`WM_NCCALCSIZE`).
        let (width, height) = (px(CLIENT_WIDTH), px(CLIENT_HEIGHT));
        let mut owner_rect = RECT::default();
        let _ = GetWindowRect(owner, &mut owner_rect);
        let x = owner_rect.left + ((owner_rect.right - owner_rect.left) - width) / 2;
        let y = owner_rect.top + ((owner_rect.bottom - owner_rect.top) - height) / 3;
        let hwnd = CreateWindowExW(
            ex_style,
            w!("NeaSettings"),
            w!("Settings — Nea"),
            style,
            x.max(0),
            y.max(0),
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        crate::app_icon::apply(hwnd);
        // The frame goes with the next WM_NCCALCSIZE.
        let keep = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, keep);
        Ok(Build {
            hwnd,
            instance,
            scale,
            fonts: Fonts::new(scale),
            specs: sheet.list,
            children: Vec::new(),
            wells: Vec::new(),
            next: 0,
            finish: None,
        })
    }
}

impl Build {
    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    /// Makes control `index`.
    fn make(&mut self, index: usize) {
        let spec = &self.specs[index];
        let (mut x, mut y, mut w, mut h) = spec.rect;
        if let Some(well) = spec.well {
            // The window draws the ground; the control sits a little inside
            // it, with no edge of its own.
            let rect = RECT { left: self.px(x), top: self.px(y), right: self.px(x + w), bottom: self.px(y + h) };
            self.wells.push(Ground { rect, page: spec.page, id: spec.id, well });
            // An edit's one line sits in the middle of its well.
            let (dx, dy) = match spec.kind {
                Kind::Edit if well == Well::Sheet => (10, 8),
                Kind::Edit => (9, (h - 18) / 2),
                _ => (LIST_PAD, LIST_PAD),
            };
            (x, y, w, h) = (x + dx, y + dy, w - 2 * dx, h - 2 * dy);
        }
        let spec = &self.specs[index];
        let shown = spec.page.is_none_or(|p| p == PAGE.with(Cell::get));
        let visible = if shown { WS_VISIBLE } else { WINDOW_STYLE::default() };
        unsafe {
            let child = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                spec.class,
                &wide(&spec.text),
                WS_CHILD | visible | WINDOW_STYLE(spec.style),
                self.px(x),
                self.px(y),
                self.px(w),
                self.px(h),
                Some(self.hwnd),
                Some(HMENU(spec.id as isize as _)),
                Some(self.instance),
                None,
            )
            .unwrap_or_default();
            if spec.kind == Kind::Select {
                select::attach(child);
            }
            if spec.kind == Kind::Edit {
                crate::edit_keys::attach(child);
                if cue_of(spec.id).is_some() {
                    let _ = SetWindowSubclass(child, Some(edit_proc), 0x4C58, 0);
                }
            }
            if spec.kind == Kind::List {
                let _ = SetWindowSubclass(child, Some(list_proc), 0x4C57, 0);
            }
            if spec.on == On::Card {
                ON_CARD.with(|c| c.borrow_mut().push(child.0 as isize));
            }
            if spec.look == Look::Note {
                NOTES.with(|n| n.borrow_mut().push(child.0 as isize));
            }
            self.children.push((child, spec.kind));
        }
    }

    /// Gives control `index` its font.
    fn give_font(&self, index: usize) {
        let font = self.fonts.of(self.specs[index].look);
        unsafe {
            SendMessageW(self.children[index].0, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
        }
    }

    fn item(&self, id: i32) -> HWND {
        unsafe { GetDlgItem(Some(self.hwnd), id).unwrap_or_default() }
    }

    /// One piece of work after the controls.
    fn run_finish(&mut self, step: Finish, current: &Settings, palette: &Palette) {
        unsafe {
            match step {
                Finish::SelectTexts(i) => {
                    let (id, names): (i32, Vec<&str>) = match i {
                        0 => (ID_THEME, THEMES.iter().map(|(_, n)| *n).collect()),
                        1 => (ID_TAB_LAYOUT, TAB_LAYOUTS.iter().map(|(_, _, n)| *n).collect()),
                        2 => (ID_FIELD_POSITION, FIELD_POSITIONS.iter().map(|(_, n)| *n).collect()),
                        3 => (ID_PASSWORDS_OFFER, OFFER_CHOICES.iter().map(|(_, n)| *n).collect()),
                        _ => (ID_PROFILE_LOCK_AFTER, LOCK_AFTER_CHOICES.iter().map(|(_, n)| *n).collect()),
                    };
                    let select = self.item(id);
                    for name in names {
                        let text = wide(name);
                        SendMessageW(select, CB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as isize)));
                    }
                }
                Finish::Details => {
                    let row = self.px(LIST_ROW) as isize;
                    for id in [ID_KEYS_LIST, ID_AWAKE_LIST, ID_EXT_LIST, ID_PROFILES_LIST, ID_EXT_ERR_LIST] {
                        SendMessageW(self.item(id), LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(row)));
                    }
                    WELLS.with(|w| *w.borrow_mut() = std::mem::take(&mut self.wells));
                    for (child, kind) in &self.children {
                        if matches!(kind, Kind::Button)
                            && (GetWindowLongW(*child, GWL_STYLE) as u32 & BS_TYPEMASK as u32) == BS_OWNERDRAW as u32
                        {
                            widgets::track_hover(*child);
                        }
                    }
                }
                Finish::State => {
                    let commands = shortcuts::all_commands();
                    let filtered_commands = commands.clone();
                    let every_chord: Vec<shortcuts::Chord> =
                        commands.iter().flat_map(|c| shortcuts::chords_of(&current.shortcuts, *c)).collect();
                    let taken = taken_chords(self.hwnd, &every_chord);
                    let declared = EXTENSION_COMMANDS.with(|d| d.borrow().clone());
                    let filtered_declared = (0..declared.len()).collect();
                    let state = State {
                        hwnd: self.hwnd,
                        settings: current.clone(),
                        commands,
                        filtered_commands,
                        declared,
                        filtered_declared,
                        tab_layout: self.item(ID_TAB_LAYOUT),
                        collapsed: self.item(ID_COLLAPSED),
                        field_position: self.item(ID_FIELD_POSITION),
                        taken,
                        children: self.children.clone(),
                        theme: self.item(ID_THEME),
                        search: self.item(ID_SEARCH),
                        suspend: self.item(ID_SUSPEND),
                        discard: self.item(ID_DISCARD),
                        pressure: self.item(ID_PRESSURE),
                        split: self.item(ID_SPLIT),
                        preview: self.item(ID_PREVIEW),
                        load_all: self.item(ID_LOAD_ALL),
                        bookmarks_bar: self.item(ID_BOOKMARKS_BAR),
                        address_bar: self.item(ID_ADDRESS_BAR),
                        awake_list: self.item(ID_AWAKE_LIST),
                        awake_edit: self.item(ID_AWAKE_EDIT),
                        key_search: self.item(ID_KEY_SEARCH),
                        keys_list: self.item(ID_KEYS_LIST),
                        key_edit: self.item(ID_KEY_EDIT),
                        updates: self.item(ID_UPDATES),
                        version: self.item(ID_VERSION),
                        bench: self.item(ID_BENCH),
                        usage_log: self.item(ID_USAGE_LOG),
                        trackers: self.item(ID_TRACKERS),
                        check_now: self.item(ID_CHECK_NOW),
                        passwords_offer: self.item(ID_PASSWORDS_OFFER),
                        status_after_import: false,
                        status: self.item(ID_STATUS),
                        ext_list: self.item(ID_EXT_LIST),
                        ext_note: self.item(ID_EXT_NOTE),
                        notify_note: self.item(ID_NOTIFY_NOTE),
                        profiles_list: self.item(ID_PROFILES_LIST),
                        profile_name: self.item(ID_PROFILE_NAME),
                        profile_shortcut: self.item(ID_PROFILE_SHORTCUT),
                        profile_lock: self.item(ID_PROFILE_LOCK),
                        profile_lock_label: self.item(ID_PROFILE_LOCK_LABEL),
                        profile_lock_after_label: self.item(ID_PROFILE_LOCK_AFTER_LABEL),
                        profile_lock_after: self.item(ID_PROFILE_LOCK_AFTER),
                        profile_lock_note: self.item(ID_PROFILE_LOCK_NOTE),
                        nav: (0..PAGES.len()).map(|i| self.item(ID_NAV + i as i32)).collect(),
                        pages: self.specs.iter().map(|spec| spec.page).collect(),
                        fonts: self.fonts,
                        scale: self.scale,
                    };
                    STATE.with(|s| *s.borrow_mut() = Some(state));
                }
                Finish::Colors => set_colors(palette),
                Finish::Themes(from) => {
                    let to = (from + THEME_CHUNK).min(self.children.len());
                    theme_children(&self.children[from..to], palette.dark);
                }
                Finish::Fields => {
                    with_state(|st| {
                        st.settings = current.clone();
                        fill_fields(st);
                    });
                }
                Finish::Keys(from) => {
                    with_state(|st| fill_keys_rows(st, from, KEYS_CHUNK));
                }
            }
        }
    }

    /// One step: what fits in `STEP_BUDGET_MS`. True when the window is
    /// whole.
    fn step(&mut self, current: &Settings, palette: &Palette, budget: bool) -> bool {
        let started = std::time::Instant::now();
        let spent = || started.elapsed().as_secs_f64() * 1000.0;
        let mut first = true;
        loop {
            // Two pieces for each control: make it, then give it its font.
            if self.next < 2 * self.specs.len() {
                let (index, font) = (self.next / 2, self.next % 2 == 1);
                let cost = unit_cost_ms(self.specs[index].kind);
                if budget && !fits_in_step(first, spent(), cost) {
                    return false;
                }
                first = false;
                if font {
                    self.give_font(index)
                } else {
                    self.make(index)
                }
                self.next += 1;
                if self.next == 2 * self.specs.len() {
                    self.finish = Some(Finish::SelectTexts(0));
                }
                continue;
            }
            let Some(step) = self.finish else { return true };
            if budget && !fits_in_step(first, spent(), 3.0) {
                return false;
            }
            first = false;
            self.run_finish(step, current, palette);
            let keys = shortcuts::all_commands().len() + EXTENSION_COMMANDS.with(|d| d.borrow().len());
            self.finish = next_finish(step, self.children.len(), keys);
            if self.finish.is_none() {
                return true;
            }
        }
    }
}

/// Makes the rest of a window that is made ahead, at once: the person
/// opens Settings before the steps came to the end.
fn finish_build(current: &Settings, palette: &Palette) {
    let Some(mut build) = BUILD.with(|b| b.borrow_mut().take()) else { return };
    let _doing = crate::diag::doing(&"settings:finish", 0);
    build.step(current, palette, false);
    finish_prepared(current, palette);
}

fn finish_prepared(current: &Settings, palette: &Palette) {
    PAINTED_WITH.with(|p| *p.borrow_mut() = palette_key(palette));
    unsafe {
        if let Some(hwnd) = STATE.with(|s| s.borrow().as_ref().map(|st| st.hwnd)) {
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
        }
    }
    PREPARED.with(|p| *p.borrow_mut() = Some((settings_key(current), palette_key(palette))));
}

/// Drops a window that is still being made (and its fonts).
fn drop_build() {
    let Some(build) = BUILD.with(|b| b.borrow_mut().take()) else { return };
    let assembled = STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.hwnd == build.hwnd));
    if assembled {
        // The state owns the window and the fonts now.
        PREPARED.with(|p| *p.borrow_mut() = Some((String::new(), String::new())));
        discard_prepared();
        return;
    }
    unsafe {
        let _ = DestroyWindow(build.hwnd);
    }
    build.fonts.delete();
}

fn fill_all(st: &mut State) {
    fill_fields(st);
    fill_keys(st);
}

/// Everything `fill_all` fills but the shortcuts list.
fn fill_fields(st: &mut State) {
    let theme_index = THEMES.iter().position(|(t, _)| *t == st.settings.theme).unwrap_or(0);
    unsafe {
        SendMessageW(st.theme, CB_SETCURSEL, Some(WPARAM(theme_index)), None);
    }
    set_text(st.search, &st.settings.search_url);
    set_text(st.suspend, &st.settings.suspend_after_secs.to_string());
    set_text(st.discard, &st.settings.discard_after_mins.to_string());
    set_text(st.pressure, &st.settings.memory_pressure_percent.to_string());
    let check = if st.settings.split_view { BST_CHECKED.0 } else { 0 };
    let preview = if st.settings.hover_preview { BST_CHECKED.0 } else { 0 };
    let bar = if st.settings.show_bookmarks_bar { BST_CHECKED.0 } else { 0 };
    unsafe {
        SendMessageW(st.split, BM_SETCHECK, Some(WPARAM(check as usize)), None);
        SendMessageW(st.preview, BM_SETCHECK, Some(WPARAM(preview as usize)), None);
        SendMessageW(st.bookmarks_bar, BM_SETCHECK, Some(WPARAM(bar as usize)), None);
        let address = if st.settings.show_address_bar { BST_CHECKED.0 } else { 0 };
        SendMessageW(st.address_bar, BM_SETCHECK, Some(WPARAM(address as usize)), None);
        let load_all = if st.settings.load_all_at_start { BST_CHECKED.0 } else { 0 };
        SendMessageW(st.load_all, BM_SETCHECK, Some(WPARAM(load_all as usize)), None);
    }
    let position_index = FIELD_POSITIONS.iter().position(|(p, _)| *p == st.settings.field_position).unwrap_or(0);
    unsafe {
        SendMessageW(st.field_position, CB_SETCURSEL, Some(WPARAM(position_index)), None);
    }
    let offer_index = OFFER_CHOICES.iter().position(|(on, _)| *on == st.settings.passwords_offer).unwrap_or(0);
    unsafe {
        SendMessageW(st.passwords_offer, CB_SETCURSEL, Some(WPARAM(offer_index)), None);
    }
    fill_awake(st, None);
    fill_tab_layout(st);
    let check = if st.settings.check_updates { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(st.updates, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
    }
    set_text(st.version, &version_line());
    set_text(st.notify_note, &settings::notifications_summary(&st.settings.notifications));
    fill_bench(st);
    fill_profiles(st);
    unsafe {
        // A new profile gets its shortcut unless the person says otherwise.
        SendMessageW(st.profile_shortcut, BM_SETCHECK, Some(WPARAM(BST_CHECKED.0 as usize)), None);
    }
}

/// The rows of the Profiles list: each name, this window's marked. The
/// picked row stays where it was, or is this profile's.
fn fill_profiles(st: &State) {
    let (rows, current) = PROFILES.with(|p| p.borrow().clone());
    let picked = list_selection(st.profiles_list).or_else(|| rows.iter().position(|(id, _, _)| *id == current));
    let texts: Vec<String> = rows.iter().map(|(id, name, _)| profile_row(name, *id == current)).collect();
    list_fill(st.profiles_list, &texts, picked.filter(|i| *i < texts.len()));
    fill_profile_lock(st);
}

/// The lock controls show the options of the profile picked in the list.
/// With Windows Hello missing, a profile that does not lock cannot start
/// to (`profile_lock::controls_enabled`).
fn fill_profile_lock(st: &State) {
    let options = picked_lock(st).unwrap_or_default();
    let hello = LOCK_HELLO.with(|h| h.get());
    let enabled = picked_profile(st).is_some() && profile_lock::controls_enabled(hello, options);
    let check = if options.lock { BST_CHECKED } else { BST_UNCHECKED };
    let index = LOCK_AFTER_CHOICES.iter().position(|(after, _)| *after == options.lock_after).unwrap_or(0);
    unsafe {
        SendMessageW(st.profile_lock, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
        SendMessageW(st.profile_lock_after, CB_SETCURSEL, Some(WPARAM(index)), None);
        for control in [st.profile_lock, st.profile_lock_label, st.profile_lock_after_label, st.profile_lock_after] {
            let _ = EnableWindow(control, enabled);
        }
    }
    set_text(st.profile_lock_note, profile_lock::settings_note(hello, options));
}

/// The lock options of the profile picked in the list, as the app gave them.
fn picked_lock(st: &State) -> Option<LockOptions> {
    let index = list_selection(st.profiles_list)?;
    PROFILES.with(|p| p.borrow().0.get(index).map(|(_, _, options)| *options))
}

/// The app knows whether Windows Hello is set up.
pub fn set_lock_hello(hello: Option<bool>) {
    LOCK_HELLO.with(|h| h.set(hello));
    with_state(|st| fill_profile_lock(st));
}

/// The two controls changed: the new options go to the app, which may ask
/// for Windows Hello before it saves them.
fn lock_changed(st: &mut State) -> Outcome {
    let Some(id) = picked_profile(st) else { return Outcome::Nothing };
    let lock = unsafe { SendMessageW(st.profile_lock, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0 };
    let index = unsafe { SendMessageW(st.profile_lock_after, CB_GETCURSEL, None, None).0 };
    let lock_after = LOCK_AFTER_CHOICES.get(index.max(0) as usize).map_or_else(Default::default, |(after, _)| *after);
    let options = LockOptions { lock, lock_after };
    if picked_lock(st) == Some(options) {
        return Outcome::Nothing;
    }
    Outcome::Profile(ProfileCommand::Lock { id, options })
}

/// A locked window shows no Settings: it goes as if closed. Posted, not
/// done here: the app that asks is busy, and the close hands it what was
/// typed.
pub fn dismiss() {
    let shown = STATE.with(|s| {
        s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, unsafe { IsWindowVisible(st.hwnd).as_bool() })))
    });
    if let Some((hwnd, true)) = shown {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// One row of the Profiles list.
fn profile_row(name: &str, this: bool) -> String {
    // After the tab: the quieter text at the row's right end.
    if this { format!("{name}\tThis profile") } else { name.to_string() }
}

/// The app gives the profiles (id, name, lock options) and this window's.
pub fn set_profiles(rows: &[ProfileRow], current: u32) {
    PROFILES.with(|p| *p.borrow_mut() = (rows.to_vec(), current));
    with_state(|st| fill_profiles(st));
}

pub fn set_profile_handler(handler: ProfileHandler) {
    PROFILE_HANDLER.with(|h| h.set(Some(handler)));
}

/// A line from the app in the status line (what a profile command did).
pub fn show_status(text: &str) {
    with_state(|st| status(st, text));
}

/// The id of the row picked in the Profiles list.
fn picked_profile(st: &State) -> Option<u32> {
    let index = list_selection(st.profiles_list)?;
    PROFILES.with(|p| p.borrow().0.get(index).map(|(id, _, _)| *id))
}

fn new_profile(st: &mut State) -> Outcome {
    let Some(name) = crate::profiles::clean_name(&text_of(st.profile_name)) else {
        status(st, "Type a name for the new profile.");
        unsafe {
            let _ = SetFocus(Some(st.profile_name));
        }
        return Outcome::Nothing;
    };
    let shortcut = unsafe { SendMessageW(st.profile_shortcut, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0 };
    set_text(st.profile_name, "");
    status(st, &format!("Opening {name} in a new window…"));
    Outcome::Profile(ProfileCommand::New { name, shortcut })
}

fn rename_profile(st: &mut State) -> Outcome {
    let Some(id) = picked_profile(st) else {
        status(st, "Pick a profile in the list first.");
        return Outcome::Nothing;
    };
    let Some(name) = crate::profiles::clean_name(&text_of(st.profile_name)) else {
        status(st, "Type the new name, then press Rename.");
        return Outcome::Nothing;
    };
    set_text(st.profile_name, "");
    status(st, &format!("The profile is called {name} now."));
    Outcome::Profile(ProfileCommand::Rename { id, name })
}

fn open_profile(st: &mut State) -> Outcome {
    let Some(id) = picked_profile(st) else {
        status(st, "Pick a profile in the list first.");
        return Outcome::Nothing;
    };
    if id == PROFILES.with(|p| p.borrow().1) {
        status(st, "This window already shows that profile.");
        return Outcome::Nothing;
    }
    Outcome::Profile(ProfileCommand::Open(id))
}

/// "Version 0.1.0", and the one waiting for the next launch if there is one.
fn version_line() -> String {
    let mut line = format!("Version {}", updater::CURRENT_VERSION);
    if cfg!(debug_assertions) {
        line.push_str(" (development)");
    }
    if let Some(next) = updater::pending_version() {
        line.push_str(&format!(" · {next} is ready"));
    }
    line
}

/// The updater posts this to Settings when a check asked for here ends.
const WM_APP_CHECKED: u32 = WM_APP + 0x61;

/// Posted to the window that owns Settings: restart into the new version
/// (the button said Update).
pub const WM_APP_RESTART_UPDATE: u32 = WM_APP + 0x62;

/// The button's text: Update once a new version is ready.
pub fn check_button_text(ready: bool) -> &'static str {
    if ready { "Update" } else { "Check now" }
}

fn check_now(st: &State) -> Outcome {
    if updater::ready_version().is_some() {
        unsafe {
            if let Ok(owner) = GetWindow(st.hwnd, GW_OWNER) {
                let _ = PostMessageW(Some(owner), WM_APP_RESTART_UPDATE, WPARAM(0), LPARAM(0));
            }
        }
        return Outcome::Nothing;
    }
    status(st, "Checking for a new version…");
    updater::check_now(st.hwnd.0 as isize, WM_APP_CHECKED);
    Outcome::Nothing
}

/// What a check found, said for a person (`updater::last_result` is the
/// line update.json keeps).
pub fn check_result_line(result: &str, ready: Option<&str>) -> String {
    if let Some(version) = ready {
        return format!("Nea {version} is ready. Click Update to restart into it.");
    }
    match result {
        "no new version" => "Nea is up to date.".to_string(),
        "no update address" => "Nea has no address to check for updates.".to_string(),
        r if r.starts_with("development build") => "A development build does not update.".to_string(),
        "" => "Nea could not check.".to_string(),
        r => format!("Nea could not check: {r}"),
    }
}

fn checked(st: &State) {
    set_text(st.version, &version_line());
    let ready = updater::ready_version();
    let line = check_result_line(&updater::last_result(), ready.as_deref());
    status(st, &line);
    set_text(st.check_now, check_button_text(ready.is_some()));
}

fn toggle_updates(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.updates, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
            let next = if checked { BST_UNCHECKED } else { BST_CHECKED };
            SendMessageW(st.updates, BM_SETCHECK, Some(WPARAM(next.0 as usize)), None);
        }
        st.settings.check_updates = SendMessageW(st.updates, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
    }
    status(
        st,
        if st.settings.check_updates {
            "Nea checks for a new version every 4 hours."
        } else {
            "Nea does not check for new versions."
        },
    );
    Outcome::Changed
}

/// Same shape as the other checkboxes: a click on the label flips it first.
fn toggle_bench(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.bench, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
            let next = if checked { BST_UNCHECKED } else { BST_CHECKED };
            SendMessageW(st.bench, BM_SETCHECK, Some(WPARAM(next.0 as usize)), None);
        }
        st.settings.bench_enabled = SendMessageW(st.bench, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
    }
    let on = st.settings.bench_enabled;
    status(st, if on { "Script control is on. Use it only for testing." } else { "Script control is off." });
    Outcome::Changed
}

fn toggle_usage_log(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.usage_log, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
            let next = if checked { BST_UNCHECKED } else { BST_CHECKED };
            SendMessageW(st.usage_log, BM_SETCHECK, Some(WPARAM(next.0 as usize)), None);
        }
        st.settings.usage_log = SendMessageW(st.usage_log, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
    }
    let on = st.settings.usage_log;
    status(st, if on { "Nea keeps a usage log in its data folder." } else { "Nea keeps no usage log." });
    Outcome::Changed
}

fn fill_bench(st: &State) {
    let check = if st.settings.bench_enabled { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(st.bench, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
    }
    let check = if st.settings.usage_log { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(st.usage_log, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
    }
    let check = if st.settings.block_trackers { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(st.trackers, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
    }
}

fn toggle_trackers(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.trackers, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
            let next = if checked { BST_UNCHECKED } else { BST_CHECKED };
            SendMessageW(st.trackers, BM_SETCHECK, Some(WPARAM(next.0 as usize)), None);
        }
        st.settings.block_trackers = SendMessageW(st.trackers, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
    }
    let on = st.settings.block_trackers;
    status(
        st,
        if on { "Trackers and cookie banners are blocked." } else { "Trackers and cookie banners are allowed." },
    );
    Outcome::Changed
}

fn fill_awake(st: &State, select: Option<usize>) {
    let hosts: Vec<String> = st.settings.keep_awake.iter().cloned().collect();
    let select = select.filter(|_| !hosts.is_empty()).map(|i| i.min(hosts.len() - 1));
    list_fill(st.awake_list, &hosts, select);
}

/// Filters shortcut commands by a search query: every whitespace-separated word
/// must appear case-insensitively in the label, assigned shortcut(s), or
/// internal command name.
pub(crate) fn filter_commands(
    commands: &[Command],
    overrides: &std::collections::HashMap<String, String>,
    query: &str,
) -> Vec<Command> {
    let terms: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if terms.is_empty() {
        return commands.to_vec();
    }
    let table = shortcuts::table(overrides);
    commands
        .iter()
        .copied()
        .filter(|&c| {
            let chords: Vec<shortcuts::Chord> = table.iter().filter(|(_, cmd)| *cmd == c).map(|(ch, _)| *ch).collect();
            let shown = if chords.is_empty() { "none".to_string() } else { shortcuts::format_chords(&chords) };
            let haystack = format!("{} {} {}", c.label(), shown, c.name()).to_lowercase();
            terms.iter().all(|t| haystack.contains(t.as_str()))
        })
        .collect()
}

/// What a row of the shortcuts list stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyRow {
    /// A command of Nea.
    Nea(Command),
    /// A command of an extension, by its place in `State::declared`.
    Extension(usize),
}

/// The rows that the search keeps, the commands of Nea first.
fn key_row_list(st: &State) -> Vec<KeyRow> {
    let nea = st.filtered_commands.iter().map(|c| KeyRow::Nea(*c));
    nea.chain(st.filtered_declared.iter().map(|i| KeyRow::Extension(*i))).collect()
}

/// The chord in force of each command of the extensions, in the order of
/// `State::declared`.
fn extension_chords(st: &State) -> Vec<extension_commands::InForce> {
    extension_commands::resolve(&st.declared, &st.settings.extension_shortcuts, &st.settings.shortcuts)
}

/// The text that a chord is shown as: "none" when it has none.
fn chord_text(chord: Option<shortcuts::Chord>) -> String {
    chord.map_or_else(|| "none".to_string(), shortcuts::format_chord)
}

/// The commands of extensions that a search keeps: every word must be in the
/// label, the shortcut in force or the name of the command. `shown` is the
/// text of the shortcut of each command.
pub(crate) fn filter_extension_commands(declared: &[Declared], shown: &[String], query: &str) -> Vec<usize> {
    let terms: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    (0..declared.len())
        .filter(|&i| {
            let haystack = format!("{} {} {}", declared[i].label(), shown[i], declared[i].name).to_lowercase();
            terms.iter().all(|t| haystack.contains(t.as_str()))
        })
        .collect()
}

fn fill_keys(st: &mut State) {
    let prev = selected_row(st);
    let query = text_of(st.key_search);
    st.filtered_commands = filter_commands(&st.commands, &st.settings.shortcuts, &query);
    let shown: Vec<String> = extension_chords(st).iter().map(|f| chord_text(f.chord)).collect();
    st.filtered_declared = filter_extension_commands(&st.declared, &shown, &query);
    let rows = key_row_list(st);
    let select = prev
        .and_then(|row| rows.iter().position(|r| *r == row))
        .or_else(|| (!query.trim().is_empty() && !rows.is_empty()).then_some(0));
    list_fill(st.keys_list, &key_rows(st), select);
}

/// Rows `from..from + count` of the shortcuts list, for a window made in
/// steps: the first part empties the list.
fn fill_keys_rows(st: &State, from: usize, count: usize) {
    let rows = key_rows(st);
    let to = (from + count).min(rows.len());
    unsafe {
        if from == 0 {
            SendMessageW(st.keys_list, LB_RESETCONTENT, None, None);
        }
        for row in &rows[from.min(to)..to] {
            let text = wide(row);
            SendMessageW(st.keys_list, LB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as isize)));
        }
    }
}

fn key_rows(st: &State) -> Vec<String> {
    let table = shortcuts::table(&st.settings.shortcuts);
    let forced = extension_chords(st);
    key_row_list(st)
        .into_iter()
        .map(|row| match row {
            KeyRow::Nea(c) => {
                let chords: Vec<shortcuts::Chord> =
                    table.iter().filter(|(_, cmd)| *cmd == c).map(|(ch, _)| *ch).collect();
                let shown = if chords.is_empty() { "none".to_string() } else { shortcuts::format_chords(&chords) };
                // A third field marks a chord another program holds.
                let taken = if chords.iter().any(|ch| st.taken.contains(ch)) { "\ttaken" } else { "" };
                format!("{}\t{shown}{taken}", c.label())
            }
            KeyRow::Extension(i) => format!("{}\t{}", st.declared[i].label(), chord_text(forced[i].chord)),
        })
        .collect()
}

fn status(st: &State, text: &str) {
    set_text(st.status, text);
}

/// Reads one text field back into the settings. A value that doesn't fit is
/// put back as it was, with a line saying why.
fn commit_field(st: &mut State, id: i32) -> Outcome {
    let before = st.settings.clone();
    let s = &mut st.settings;
    let error = match id {
        ID_SEARCH => {
            let text = text_of(st.search);
            if settings::valid_search_url(&text) {
                s.search_url = text.trim().to_string();
                None
            } else {
                Some("The search engine must start with https:// and have {q} where the search text goes.")
            }
        }
        // 0: a tab sleeps as soon as it is left. Returning to it stays at
        // once: it keeps what it drew, or its picture (`look.rs`) covers.
        ID_SUSPEND => match settings::parse_number(&text_of(st.suspend), 0..=86_400) {
            Some(n) => {
                s.suspend_after_secs = n;
                None
            }
            None => Some("Sleep: from 0 to 86400 seconds."),
        },
        ID_DISCARD => match settings::parse_number(&text_of(st.discard), 0..=10_080) {
            Some(n) => {
                s.discard_after_mins = n;
                None
            }
            None => Some("Discard: from 0 (never) to 10080 minutes."),
        },
        ID_PRESSURE => match settings::parse_number(&text_of(st.pressure), 10..=100) {
            Some(n) => {
                s.memory_pressure_percent = n as u32;
                None
            }
            None => Some("Memory: a percentage from 10 to 100."),
        },
        _ => return Outcome::Nothing,
    };
    if let Some(error) = error {
        status(st, error);
        let s = &st.settings;
        match id {
            ID_SEARCH => set_text(st.search, &s.search_url),
            ID_SUSPEND => set_text(st.suspend, &s.suspend_after_secs.to_string()),
            ID_DISCARD => set_text(st.discard, &s.discard_after_mins.to_string()),
            _ => set_text(st.pressure, &s.memory_pressure_percent.to_string()),
        }
        return Outcome::Nothing;
    }
    if st.settings.search_url == before.search_url
        && st.settings.suspend_after_secs == before.suspend_after_secs
        && st.settings.discard_after_mins == before.discard_after_mins
        && st.settings.memory_pressure_percent == before.memory_pressure_percent
    {
        return Outcome::Nothing;
    }
    status(st, "Saved.");
    Outcome::Changed
}

fn commit_all_fields(st: &mut State) -> Outcome {
    let mut changed = false;
    for id in [ID_SEARCH, ID_SUSPEND, ID_DISCARD, ID_PRESSURE] {
        changed |= matches!(commit_field(st, id), Outcome::Changed);
    }
    if changed { Outcome::Changed } else { Outcome::Nothing }
}

fn add_awake(st: &mut State) -> Outcome {
    let Some(host) = settings::normalize_host(&text_of(st.awake_edit)) else {
        status(st, "Type a site, for example meet.google.com.");
        return Outcome::Nothing;
    };
    set_text(st.awake_edit, "");
    if !st.settings.keep_awake.insert(host.clone()) {
        return Outcome::Nothing;
    }
    let index = st.settings.keep_awake.iter().position(|h| *h == host);
    fill_awake(st, index);
    status(st, &format!("{host} does not sleep now."));
    Outcome::Changed
}

fn forget_notifications(st: &mut State) -> Outcome {
    if st.settings.notifications.is_empty() {
        status(st, "No site has asked to notify.");
        return Outcome::Nothing;
    }
    st.settings.notifications.clear();
    set_text(st.notify_note, &settings::notifications_summary(&st.settings.notifications));
    status(st, "Each site asks again before it shows notifications.");
    Outcome::Changed
}

fn remove_awake(st: &mut State) -> Outcome {
    let Some(index) = list_selection(st.awake_list) else { return Outcome::Nothing };
    let Some(host) = st.settings.keep_awake.iter().nth(index).cloned() else { return Outcome::Nothing };
    st.settings.keep_awake.remove(&host);
    fill_awake(st, Some(index));
    status(st, &format!("{host} sleeps like the other sites again."));
    Outcome::Changed
}

/// Reads the checkbox into the settings; a click on its label flips it first.
fn toggle_split(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.split, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
            let next = if checked { 0 } else { BST_CHECKED.0 };
            SendMessageW(st.split, BM_SETCHECK, Some(WPARAM(next as usize)), None);
        }
        st.settings.split_view = SendMessageW(st.split, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
    }
    status(
        st,
        if st.settings.split_view {
            "Split view: press Ctrl+Alt+N or drag a tab."
        } else {
            "Split view is off. Nea keeps the saved pairs."
        },
    );
    Outcome::Changed
}

/// The hover card's picture, like `toggle_split`.
fn toggle_preview(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.preview, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
            let next = if checked { 0 } else { BST_CHECKED.0 };
            SendMessageW(st.preview, BM_SETCHECK, Some(WPARAM(next as usize)), None);
        }
        st.settings.hover_preview = SendMessageW(st.preview, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
    }
    status(
        st,
        if st.settings.hover_preview {
            "The tab card shows a preview of the page."
        } else {
            "The tab card shows only the title and the status."
        },
    );
    Outcome::Changed
}

/// Every tab loads at start, like `toggle_split`.
fn toggle_load_all(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.load_all, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
            let next = if checked { 0 } else { BST_CHECKED.0 };
            SendMessageW(st.load_all, BM_SETCHECK, Some(WPARAM(next as usize)), None);
        }
        st.settings.load_all_at_start = SendMessageW(st.load_all, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
    }
    status(
        st,
        if st.settings.load_all_at_start {
            "At start every tab loads, one at a time, and then sleeps: opening one does not load it again."
        } else {
            "At start only the tabs used last and the sites that notify load."
        },
    );
    Outcome::Changed
}

/// The address bar of tabs on top, like `toggle_split`.
fn toggle_address_bar(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.address_bar, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
            let next = if checked { 0 } else { BST_CHECKED.0 };
            SendMessageW(st.address_bar, BM_SETCHECK, Some(WPARAM(next as usize)), None);
        }
        st.settings.show_address_bar = SendMessageW(st.address_bar, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
    }
    status(
        st,
        if st.settings.show_address_bar {
            "Tabs on top have an address bar under them. Ctrl+L and Ctrl+T type in it."
        } else {
            "Tabs on top take one row. Ctrl+L opens the field over the page."
        },
    );
    Outcome::Changed
}

/// The bookmarks bar, like `toggle_split`.
fn toggle_bookmarks_bar(st: &mut State, flip: bool) -> Outcome {
    unsafe {
        if flip {
            let checked = SendMessageW(st.bookmarks_bar, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
            let next = if checked { 0 } else { BST_CHECKED.0 };
            SendMessageW(st.bookmarks_bar, BM_SETCHECK, Some(WPARAM(next as usize)), None);
        }
        st.settings.show_bookmarks_bar =
            SendMessageW(st.bookmarks_bar, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
    }
    status(
        st,
        if st.settings.show_bookmarks_bar {
            "The bookmarks bar shows when you have bookmarks."
        } else {
            "The bookmarks bar is hidden. Ctrl+Shift+O shows your bookmarks."
        },
    );
    Outcome::Changed
}

fn selected_row(st: &State) -> Option<KeyRow> {
    list_selection(st.keys_list).and_then(|i| key_row_list(st).get(i).copied())
}

fn show_command(st: &State) {
    match selected_row(st) {
        Some(KeyRow::Nea(command)) => {
            let chords = shortcuts::chords_of(&st.settings.shortcuts, command);
            set_text(st.key_edit, &shortcuts::format_chords(&chords));
            let taken: Vec<_> =
                chords.iter().filter(|c| st.taken.contains(c)).map(|c| shortcuts::format_chord(*c)).collect();
            if !taken.is_empty() {
                status(st, &format!("Another program uses {}. Assign a different shortcut.", taken.join(", ")));
            }
        }
        Some(KeyRow::Extension(i)) => {
            let force = &extension_chords(st)[i];
            set_text(st.key_edit, &force.chord.map(shortcuts::format_chord).unwrap_or_default());
            if let Some((chord, holder)) = &force.lost {
                status(
                    st,
                    &format!(
                        "{} is used by {}: this one has no shortcut.",
                        shortcuts::format_chord(*chord),
                        holder.describe()
                    ),
                );
            }
        }
        None => set_text(st.key_edit, ""),
    }
}

fn describe_displaced(displaced: &[String]) -> String {
    if displaced.is_empty() {
        return String::new();
    }
    format!(" Removed from: {}.", displaced.join(", "))
}

/// The commands of extensions that have a chord in force now and have none
/// after `act`: a key that Nea takes for itself leaves them with none.
fn lost_by(st: &mut State, act: impl FnOnce(&mut State)) -> Vec<String> {
    let before: Vec<bool> = extension_chords(st).iter().map(|f| f.chord.is_some()).collect();
    act(st);
    let after = extension_chords(st);
    (0..st.declared.len()).filter(|&i| before[i] && after[i].chord.is_none()).map(|i| st.declared[i].label()).collect()
}

fn assign_key(st: &mut State) -> Outcome {
    let Some(row) = selected_row(st) else {
        status(st, "Select an action in the list.");
        return Outcome::Nothing;
    };
    let text = text_of(st.key_edit);
    let Some(chords) = shortcuts::parse_chords(&text) else {
        status(st, &format!("Nea does not know '{}'. Example: Ctrl+Shift+O, F6, Alt+Left.", text.trim()));
        return Outcome::Nothing;
    };
    if let Some(bad) = chords.iter().find(|c| !shortcuts::is_usable(**c)) {
        status(st, &format!("{} alone types text in the field. Add Ctrl or Alt.", shortcuts::format_chord(*bad)));
        return Outcome::Nothing;
    }
    let command = match row {
        KeyRow::Nea(command) => command,
        KeyRow::Extension(i) => return assign_extension_key(st, i, &chords),
    };
    let mut displaced = Vec::new();
    let mut lost = lost_by(st, |st| displaced = shortcuts::assign(&mut st.settings.shortcuts, command, &chords));
    let mut names: Vec<String> = displaced.iter().map(|c| c.label()).collect();
    names.append(&mut lost);
    fill_keys(st);
    show_command(st);
    let shown = if chords.is_empty() { "none".to_string() } else { shortcuts::format_chords(&chords) };
    status(st, &format!("{}: {shown}.{}", command.label(), describe_displaced(&names)));
    Outcome::Changed
}

/// Gives the command `index` of an extension its chord (none: no key). A
/// key that a command of Nea has stays Nea's; one that another command of
/// an extension has is taken from it.
fn assign_extension_key(st: &mut State, index: usize, chords: &[shortcuts::Chord]) -> Outcome {
    let label = st.declared[index].label();
    if chords.len() > 1 {
        status(st, "A command of an extension has one shortcut.");
        return Outcome::Nothing;
    }
    let key = st.declared[index].key();
    let Some(&chord) = chords.first() else {
        // The choice is "none": an empty entry, so the suggestion does not come back.
        st.settings.extension_shortcuts.insert(key, String::new());
        fill_keys(st);
        show_command(st);
        status(st, &format!("{label}: none."));
        return Outcome::Changed;
    };
    let held_by_nea = shortcuts::table(&st.settings.shortcuts).into_iter().find(|(c, _)| *c == chord);
    if let Some((_, command)) = held_by_nea {
        let text = shortcuts::format_chord(chord);
        status(st, &format!("{text} is used by {} in Nea. Pick another.", command.label()));
        return Outcome::Nothing;
    }
    let forced = extension_chords(st);
    let holders: Vec<usize> =
        (0..st.declared.len()).filter(|&i| i != index && forced[i].chord == Some(chord)).collect();
    let mut displaced = Vec::new();
    for other in holders {
        st.settings.extension_shortcuts.insert(st.declared[other].key(), String::new());
        displaced.push(st.declared[other].label());
    }
    let suggested = st.declared[index].suggested.as_deref().and_then(shortcuts::parse_suggested);
    if suggested == Some(chord) {
        st.settings.extension_shortcuts.remove(&key);
    } else {
        st.settings.extension_shortcuts.insert(key, shortcuts::format_chord(chord));
    }
    fill_keys(st);
    show_command(st);
    status(st, &format!("{label}: {}.{}", shortcuts::format_chord(chord), describe_displaced(&displaced)));
    Outcome::Changed
}

fn reset_key(st: &mut State) -> Outcome {
    let Some(row) = selected_row(st) else {
        status(st, "Select an action in the list.");
        return Outcome::Nothing;
    };
    let command = match row {
        KeyRow::Nea(command) => command,
        KeyRow::Extension(i) => {
            let key = st.declared[i].key();
            st.settings.extension_shortcuts.remove(&key);
            fill_keys(st);
            show_command(st);
            let label = st.declared[i].label();
            if extension_chords(st)[i].lost.is_none() {
                status(st, &format!("{label}: the shortcut of its manifest."));
            }
            return Outcome::Changed;
        }
    };
    let mut displaced = Vec::new();
    let mut lost = lost_by(st, |st| displaced = shortcuts::reset(&mut st.settings.shortcuts, command));
    let mut names: Vec<String> = displaced.iter().map(|c| c.label()).collect();
    names.append(&mut lost);
    fill_keys(st);
    show_command(st);
    status(st, &format!("{}: default shortcut.{}", command.label(), describe_displaced(&names)));
    Outcome::Changed
}

fn on_command(st: &mut State, id: i32, code: u32) -> Outcome {
    match (id, code) {
        (ID_THEME, CBN_SELCHANGE) => {
            let index = unsafe { SendMessageW(st.theme, CB_GETCURSEL, None, None).0 };
            match THEMES.get(index.max(0) as usize) {
                Some((theme, _)) if *theme != st.settings.theme => {
                    st.settings.theme = *theme;
                    Outcome::Changed
                }
                _ => Outcome::Nothing,
            }
        }
        (ID_PASSWORDS_OFFER, CBN_SELCHANGE) => {
            let index = unsafe { SendMessageW(st.passwords_offer, CB_GETCURSEL, None, None).0 };
            match OFFER_CHOICES.get(index.max(0) as usize) {
                Some((on, _)) if *on != st.settings.passwords_offer => {
                    st.settings.passwords_offer = *on;
                    status(
                        st,
                        if *on {
                            "Nea offers to save the password when you sign in."
                        } else {
                            "Nea does not offer to save new passwords."
                        },
                    );
                    Outcome::Changed
                }
                _ => Outcome::Nothing,
            }
        }
        (ID_FIELD_POSITION, CBN_SELCHANGE) => {
            let index = unsafe { SendMessageW(st.field_position, CB_GETCURSEL, None, None).0 };
            match FIELD_POSITIONS.get(index.max(0) as usize) {
                Some((position, _)) if *position != st.settings.field_position => {
                    st.settings.field_position = *position;
                    status(st, field_position_note(*position));
                    Outcome::Changed
                }
                _ => Outcome::Nothing,
            }
        }
        (ID_PASSWORDS_IMPORT, BN_CLICKED_CODE) => Outcome::ImportPasswords,
        (ID_DEFAULT_BROWSER, BN_CLICKED_CODE) => {
            status(st, crate::default_browser::open_windows_settings());
            Outcome::Nothing
        }
        (ID_PASSWORDS_LIST, BN_CLICKED_CODE) => {
            crate::web::push(crate::web::Event::Command(Command::Passwords));
            Outcome::Nothing
        }
        (ID_SEARCH | ID_SUSPEND | ID_DISCARD | ID_PRESSURE, EN_KILLFOCUS) => commit_field(st, id),
        (ID_TAB_LAYOUT, CBN_SELCHANGE) => {
            let index = unsafe { SendMessageW(st.tab_layout, CB_GETCURSEL, None, None).0 };
            let (_, collapsed, _) = TAB_LAYOUT.with(|l| l.get());
            match TAB_LAYOUTS.get(index.max(0) as usize) {
                Some((vertical, compact, _)) => Outcome::Layout(*vertical, collapsed, *compact),
                None => Outcome::Nothing,
            }
        }
        (ID_COLLAPSED | ID_COLLAPSED_LABEL, _) if code == BN_CLICKED_CODE || code == STN_CLICKED => {
            let (vertical, collapsed, compact) = TAB_LAYOUT.with(|l| l.get());
            if id == ID_COLLAPSED_LABEL {
                let check = if collapsed { BST_UNCHECKED } else { BST_CHECKED };
                unsafe {
                    SendMessageW(st.collapsed, BM_SETCHECK, Some(WPARAM(check.0 as usize)), None);
                }
            }
            let now = unsafe { SendMessageW(st.collapsed, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0 };
            status(
                st,
                if now {
                    "Tabs are hidden. Press Ctrl+K to go to a tab, or show them here."
                } else {
                    "Tabs are visible."
                },
            );
            Outcome::Layout(vertical, now, compact)
        }
        (ID_SPLIT, BN_CLICKED_CODE) => toggle_split(st, false),
        (ID_SPLIT_LABEL, STN_CLICKED) => toggle_split(st, true),
        (ID_PREVIEW, BN_CLICKED_CODE) => toggle_preview(st, false),
        (ID_PREVIEW_LABEL, STN_CLICKED) => toggle_preview(st, true),
        (ID_LOAD_ALL, BN_CLICKED_CODE) => toggle_load_all(st, false),
        (ID_LOAD_ALL_LABEL, STN_CLICKED) => toggle_load_all(st, true),
        (ID_BOOKMARKS_BAR, BN_CLICKED_CODE) => toggle_bookmarks_bar(st, false),
        (ID_ADDRESS_BAR, BN_CLICKED_CODE) => toggle_address_bar(st, false),
        (ID_ADDRESS_BAR_LABEL, STN_CLICKED) => toggle_address_bar(st, true),
        (ID_BOOKMARKS_BAR_LABEL, STN_CLICKED) => toggle_bookmarks_bar(st, true),
        (ID_AWAKE_ADD, BN_CLICKED_CODE) => add_awake(st),
        (ID_AWAKE_REMOVE, BN_CLICKED_CODE) => remove_awake(st),
        (ID_NOTIFY_FORGET, BN_CLICKED_CODE) => forget_notifications(st),
        (ID_PROFILE_NEW, BN_CLICKED_CODE) => new_profile(st),
        (ID_PROFILE_RENAME, BN_CLICKED_CODE) => rename_profile(st),
        (ID_PROFILE_OPEN, BN_CLICKED_CODE) | (ID_PROFILES_LIST, LBN_DBLCLK) => open_profile(st),
        (ID_PROFILES_LIST, LBN_SELCHANGE) => {
            fill_profile_lock(st);
            Outcome::Nothing
        }
        (ID_PROFILE_LOCK, BN_CLICKED_CODE) | (ID_PROFILE_LOCK_AFTER, CBN_SELCHANGE) => lock_changed(st),
        (ID_PROFILE_LOCK_LABEL, STN_CLICKED) => {
            unsafe {
                if !IsWindowEnabled(st.profile_lock).as_bool() {
                    return Outcome::Nothing;
                }
                let checked = SendMessageW(st.profile_lock, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
                let next = if checked { BST_UNCHECKED } else { BST_CHECKED };
                SendMessageW(st.profile_lock, BM_SETCHECK, Some(WPARAM(next.0 as usize)), None);
            }
            lock_changed(st)
        }
        (ID_PROFILE_SHORTCUT_LABEL, STN_CLICKED) => {
            unsafe {
                let checked = SendMessageW(st.profile_shortcut, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0;
                let next = if checked { BST_UNCHECKED } else { BST_CHECKED };
                SendMessageW(st.profile_shortcut, BM_SETCHECK, Some(WPARAM(next.0 as usize)), None);
            }
            Outcome::Nothing
        }
        (ID_KEY_SEARCH, EN_CHANGE) => {
            fill_keys(st);
            show_command(st);
            Outcome::Nothing
        }
        (ID_KEYS_LIST, LBN_SELCHANGE) => {
            show_command(st);
            Outcome::Nothing
        }
        (ID_KEY_ASSIGN, BN_CLICKED_CODE) => assign_key(st),
        (ID_KEY_RESET, BN_CLICKED_CODE) => reset_key(st),
        (ID_BENCH, BN_CLICKED_CODE) => toggle_bench(st, false),
        (ID_BENCH_LABEL, STN_CLICKED) => toggle_bench(st, true),
        (ID_USAGE_LOG, BN_CLICKED_CODE) => toggle_usage_log(st, false),
        (ID_USAGE_LOG_LABEL, STN_CLICKED) => toggle_usage_log(st, true),
        (ID_TRACKERS, BN_CLICKED_CODE) => toggle_trackers(st, false),
        (ID_TRACKERS_LABEL, STN_CLICKED) => toggle_trackers(st, true),
        (ID_UPDATES, BN_CLICKED_CODE) => toggle_updates(st, false),
        (ID_UPDATES_LABEL, STN_CLICKED) => toggle_updates(st, true),
        (ID_CHECK_NOW, BN_CLICKED_CODE) => check_now(st),
        (ID_EXT_TOGGLE | ID_EXT_PIN | ID_EXT_RELOAD | ID_EXT_REMOVE | ID_EXT_LOAD, BN_CLICKED_CODE) => {
            let command = match id {
                ID_EXT_TOGGLE => ExtensionCommand::Toggle,
                ID_EXT_PIN => ExtensionCommand::Pin,
                ID_EXT_RELOAD => ExtensionCommand::Reload,
                ID_EXT_REMOVE => ExtensionCommand::Remove,
                _ => ExtensionCommand::LoadUnpacked,
            };
            Outcome::Extension(command, list_selection(st.ext_list))
        }
        (ID_EXT_LIST, LBN_SELCHANGE) => {
            fill_extension_errors(st);
            Outcome::Nothing
        }
        (ID_EXT_ERRORS, BN_CLICKED_CODE) | (ID_EXT_LIST, LBN_DBLCLK) => {
            let picked = list_selection(st.ext_list);
            let any = EXTENSION_ERRORS.with(|e| picked.and_then(|i| e.borrow().get(i).map(|e| !e.lines.is_empty())));
            if any == Some(true) {
                open_extension_errors(st, picked);
            }
            Outcome::Nothing
        }
        (ID_EXT_ERR_BACK, BN_CLICKED_CODE) => {
            open_extension_errors(st, None);
            Outcome::Nothing
        }
        (ID_EXT_ERR_LIST, LBN_SELCHANGE) => {
            fill_extension_errors(st);
            Outcome::Nothing
        }
        (ID_EXT_ERR_CLEAR | ID_EXT_ERR_COPY, BN_CLICKED_CODE) => {
            let command =
                if id == ID_EXT_ERR_CLEAR { ExtensionCommand::ClearErrors } else { ExtensionCommand::CopyErrors };
            Outcome::Extension(command, ERRORS_OPEN.with(Cell::get))
        }
        // Enter, sent by the dialog keyboard handling: it does what the
        // focused field is for.
        (1, _) => {
            let focus = unsafe { GetFocus() };
            if focus == st.key_search {
                let target = if selected_row(st).is_some() { st.key_edit } else { st.keys_list };
                unsafe {
                    let _ = SetFocus(Some(target));
                }
                Outcome::Nothing
            } else if focus == st.key_edit {
                assign_key(st)
            } else if focus == st.awake_edit {
                add_awake(st)
            } else if focus == st.profile_name {
                new_profile(st)
            } else {
                commit_all_fields(st)
            }
        }
        // Esc.
        (2, _) => Outcome::Close,
        _ => Outcome::Nothing,
    }
}

/// What the status line says after picking a position, with the one
/// exception the choice has.
fn field_position_note(position: FieldPosition) -> &'static str {
    match position {
        FieldPosition::Top => "The field opens at the top.",
        FieldPosition::Middle => "The field opens in the middle. Find in page stays at the top.",
        FieldPosition::Bottom => "The field opens at the bottom, and its list opens upward.",
    }
}

fn emit(settings: Settings) {
    if let Some(handler) = HANDLER.with(|h| h.get()) {
        handler(settings);
    }
}

/// Saves what is still typed, then hides the window until the next open.
fn close() {
    let pending = with_state(|st| match commit_all_fields(st) {
        Outcome::Changed => Some(st.settings.clone()),
        _ => None,
    })
    .flatten();
    if let Some(settings) = pending {
        emit(settings);
    }
    let key_search = with_state(|st| st.key_search);
    if let Some(search) = key_search
        && !text_of(search).is_empty()
    {
        set_text(search, "");
    }
    // The window opens on the list of extensions the next time.
    ERRORS_OPEN.with(|o| o.set(None));
    let Some((hwnd, settings)) =
        STATE.with(|s| s.try_borrow().ok().and_then(|g| g.as_ref().map(|st| (st.hwnd, st.settings.clone()))))
    else {
        return;
    };
    // It leaves as a dialog does (100 ms) and then waits hidden, as the
    // window made ahead does: the next open only shows it again. Making
    // and destroying it on each open also left about six GDI objects behind.
    crate::fade::fade_out(hwnd, crate::anim::specs::DIALOG, 0, None);
    let painted_with = PAINTED_WITH.with(|p| p.borrow().clone());
    PREPARED.with(|p| *p.borrow_mut() = Some((settings_key(&settings), painted_with)));
    if let Some(closed) = CLOSED.with(|c| c.get()) {
        closed();
    }
}

/// Who hears that the window closed (the app makes the next one ahead).
pub fn set_closed_handler(handler: fn()) {
    CLOSED.with(|c| c.set(Some(handler)));
}

/// What an empty edit says it takes.
fn cue_of(id: i32) -> Option<&'static str> {
    Some(match id {
        ID_KEY_SEARCH => "Search shortcuts…",
        ID_KEY_EDIT => "New shortcut",
        ID_AWAKE_EDIT => "example.com",
        ID_PROFILE_NAME => "Profile name",
        _ => return None,
    })
}

/// An edit with a cue. Windows' own cue (`EM_SETCUEBANNER`) is in the
/// system's grey, which does not read on the dark ground.
unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let empty = || unsafe { GetWindowTextLengthW(hwnd) == 0 };
    let edits = matches!(msg, WM_CHAR | WM_KEYDOWN | WM_SETTEXT | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO);
    let was = edits && empty();
    let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    if edits && was != empty() {
        // The edit draws only its new text: the cue goes, or comes, whole.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }
    if matches!(msg, WM_PAINT | WM_PRINTCLIENT) && empty() {
        let print = msg == WM_PRINTCLIENT;
        unsafe {
            let dc = if print { HDC(wparam.0 as _) } else { GetDC(Some(hwnd)) };
            paint_cue(hwnd, dc);
            if !print {
                ReleaseDC(Some(hwnd), dc);
            }
        }
    }
    result
}

fn paint_cue(edit: HWND, dc: HDC) {
    let (Some(cue), Some((palette, _))) = (cue_of(unsafe { GetDlgCtrlID(edit) }), LOOK.with(|l| l.get())) else {
        return;
    };
    let mut text: Vec<u16> = cue.encode_utf16().collect();
    let mut rect = RECT::default();
    unsafe {
        SendMessageW(edit, EM_GETRECT, None, Some(LPARAM(&mut rect as *mut RECT as isize)));
        let font = HGDIOBJ(SendMessageW(edit, WM_GETFONT, None, None).0 as _);
        let before = SelectObject(dc, font);
        SetTextColor(dc, palette.ink_muted.colorref());
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(dc, &mut text, &mut rect, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, before);
    }
}

/// The text of row `index` of a list.
fn row_text(list: HWND, index: usize) -> String {
    unsafe {
        let len = SendMessageW(list, LB_GETTEXTLEN, Some(WPARAM(index)), None).0;
        if len < 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; len as usize + 1];
        SendMessageW(list, LB_GETTEXT, Some(WPARAM(index)), Some(LPARAM(buffer.as_mut_ptr() as isize)));
        String::from_utf16_lossy(&buffer[..len as usize])
    }
}

/// The rows of a list in `dirty`, in one pass of one target, then the thumb
/// over them: nothing of it is on screen half drawn.
fn paint_list(list: HWND, hdc: HDC, dirty: RECT) {
    let Some((palette, scale)) = LOOK.with(|l| l.get()) else { return };
    let ask = |msg| unsafe { SendMessageW(list, msg, Some(WPARAM(0)), None).0 };
    let (view, height, picked) = (list_scroll::view(list), ask(LB_GETITEMHEIGHT).max(1) as i32, ask(LB_GETCURSEL));
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(list, &mut client);
    }
    let key = list.0 as isize;
    let now = std::time::Instant::now();
    let hovered = HOVERED.with(Cell::get);
    let mut moving = Vec::new();
    SURFACES.with(|s| {
        s.borrow_mut().2.paint(hdc, dirty, |g| {
            g.fill(client.into(), palette.field);
            for (i, row) in (view.top..view.count).enumerate() {
                let top = client.top + i as i32 * height;
                if top >= client.bottom {
                    break;
                }
                let rect = RECT { left: client.left, top, right: client.right, bottom: top + height };
                if rect.bottom <= dirty.top || rect.top >= dirty.bottom {
                    continue;
                }
                let over = ROW_LEVELS.with(|l| {
                    let l = &mut *l.borrow_mut();
                    let on = hovered == Some((key, row));
                    l.set((key, row), if on { 1.0 } else { 0.0 }, now, specs::HOVER);
                    let level = l.get((key, row), now);
                    if l.moving(now) && (on || level > 0.0) {
                        moving.push(rect);
                    }
                    level
                });
                let text = row_text(list, row);
                let mut fields = text.splitn(3, '\t');
                let (label, meta) = (fields.next().unwrap_or_default(), fields.next().unwrap_or_default());
                // The chord never reaches us: said in the row, in the private
                // violet (the one non-grey ink the interface has).
                let alert = fields.next().map(|_| "Used by another program");
                widgets::draw_row(g, rect.into(), (label, meta), alert, picked == row as isize, over, &palette, scale);
            }
            if list_scroll::paint(g, list, &palette, scale) {
                moving.push(list_scroll::band(list, scale));
            }
        });
    });
    for rect in moving {
        anim::repaint(list, Some(rect));
    }
}

fn set_hovered_row(list: HWND, row: Option<usize>) {
    let next = row.map(|row| (list.0 as isize, row));
    let before = HOVERED.with(|h| h.replace(next));
    if before == next {
        return;
    }
    for (of, index) in [before, next].into_iter().flatten() {
        let list = HWND(of as _);
        let mut rect = RECT::default();
        unsafe {
            SendMessageW(list, LB_GETITEMRECT, Some(WPARAM(index)), Some(LPARAM(&mut rect as *mut RECT as isize)));
            let _ = InvalidateRect(Some(list), Some(&rect), false);
        }
    }
}

/// Asks for `WM_MOUSELEAVE` when the pointer leaves `hwnd`.
fn track_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut tme);
    }
}

/// A list of the window: Nea draws and scrolls it, Windows does the rest.
unsafe extern "system" fn list_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let scale = LOOK.with(|l| l.get()).map_or(1.0, |(_, scale)| scale);
    if let Some(result) = list_scroll::message(hwnd, msg, wparam, lparam, scale) {
        return result;
    }
    match msg {
        WM_MOUSEMOVE => {
            let found = unsafe { SendMessageW(hwnd, LB_ITEMFROMPOINT, None, Some(lparam)).0 as u32 };
            track_leave(hwnd);
            // The high word says the point is past every row.
            set_hovered_row(hwnd, ((found >> 16) == 0).then_some((found & 0xFFFF) as usize));
        }
        WM_MOUSELEAVE => {
            set_hovered_row(hwnd, None);
            list_scroll::left(hwnd);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_list(hwnd, hdc, ps.rcPaint);
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        WM_PRINTCLIENT => {
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut client);
            }
            paint_list(hwnd, HDC(wparam.0 as _), client);
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// The colour of the side list: a step from the page's ground.
fn rail_ground(palette: &Palette) -> Rgb {
    palette.tab_tile
}

/// Draws an owner-drawn button of the window: an entry of the side list, a
/// select, or a button.
fn draw_button(item: &DRAWITEMSTRUCT, palette: &Palette, scale: f32) {
    let id = item.CtlID as i32;
    let on_card = ON_CARD.with(|c| c.borrow().contains(&(item.hwndItem.0 as isize)));
    let ground = if on_card { palette.field } else { palette.chrome };
    SURFACES.with(|s| {
        let surfaces = &mut *s.borrow_mut();
        if (ID_NAV..ID_NAV + PAGES.len() as i32).contains(&id) {
            let picked = PAGE.with(Cell::get) as i32 == id - ID_NAV;
            let (state, text) = (widgets::item_state(item), widgets::window_text(item.hwndItem));
            surfaces.1.paint(item.hDC, item.rcItem, |g| {
                g.fill(item.rcItem.into(), rail_ground(palette));
                widgets::draw_nav(g, item.rcItem.into(), &text, picked, state, palette, scale);
            });
        } else if select::is_select(item.hwndItem) {
            let (state, text) = (widgets::item_state(item), widgets::window_text(item.hwndItem));
            surfaces.1.paint(item.hDC, item.rcItem, |g| {
                g.fill(item.rcItem.into(), ground);
                widgets::draw_select(g, item.rcItem.into(), &text, state, palette, scale);
            });
        } else {
            let ground = Color::from(ground);
            widgets::draw_button_item(&mut surfaces.1, item, ButtonKind::Secondary, ground, palette, scale);
        }
    });
}

/// What the window draws under its controls: the side list, the cards, the
/// wells and its own buttons.
fn paint_ground(g: &Painter, hwnd: HWND, client: RECT, palette: &Palette, scale: f32) {
    let px = |v: i32| (v as f32 * scale).round();
    let page = PAGE.with(Cell::get);
    let radius = size::RADIUS_PANEL * scale;
    g.fill(client.into(), palette.chrome);
    let rail = RectF::new(0.0, 0.0, px(RAIL), client.bottom as f32);
    g.fill(rail, rail_ground(palette));
    g.fill(RectF::new(rail.right - 1.0, 0.0, rail.right, rail.bottom), palette.line);
    let name = RectF::new(px(24), 0.0, px(RAIL - 12), px(CAPTION_H));
    g.text("Settings", name, Font::new(size::TEXT * scale, size::MEDIUM, Align::Leading), palette.ink_muted);

    let sheet = |rect: RectF| g.ring_card(rect, radius, palette.field, palette.dark, 1.0, scale);
    CARDS.with(|cards| {
        for card in cards.borrow().iter().filter(|c| c.page == page) {
            let (left, right) = (px(PAGE_X), px(PAGE_X + PAGE_W));
            sheet(RectF::new(left, px(card.y), right, px(card.bottom())));
            for row in 1..card.rows {
                let y = px(card.row(row));
                g.fill(RectF::new(px(PAGE_X + PAD), y, right, y + 1.0), palette.line);
            }
        }
    });
    let errors_open = ERRORS_OPEN.with(Cell::get).is_some();
    let focus = unsafe { GetFocus() };
    for well in WELLS.with(|w| w.borrow().clone()) {
        // The two views of the Extensions page have wells in one place:
        // only those of the view on screen.
        if well.page.is_some_and(|p| p != page) || !extension_control_shown(well.id, errors_open) {
            continue;
        }
        let focused = !focus.is_invalid() && unsafe { GetDlgCtrlID(focus) } == well.id;
        match well.well {
            Well::Sheet => sheet(well.rect.into()),
            Well::Soft => widgets::draw_well(g, well.rect.into(), palette.selection, None, focused, palette, scale),
            Well::Field => {
                let edge = Some(palette.line_strong);
                widgets::draw_well(g, well.rect.into(), palette.field, edge, focused, palette, scale)
            }
        }
    }

    CAPTION.with(|c| {
        let caption = &mut *c.borrow_mut();
        let now = std::time::Instant::now();
        for button in CAPTION_BUTTONS {
            let on = caption.over == Some(button);
            caption.hover.set(button, if on { 1.0 } else { 0.0 }, now, specs::HOVER);
        }
        let buttons = caption_buttons(client.right, scale);
        let hover = |b| caption.hover.get(b, now);
        frame::paint_buttons(g, &buttons, palette, scale, false, !caption.inactive, caption.pressed, hover);
        if caption.hover.moving(now) {
            anim::repaint(hwnd, Some(caption_area(client.right, scale)));
        }
    });
}

/// The part of the window its buttons are drawn in.
fn caption_area(width: i32, scale: f32) -> RECT {
    let [(_, first), (_, last)] = caption_buttons(width, scale);
    RECT { left: first.left, top: first.top, right: last.right, bottom: last.bottom }
}

fn invalidate_caption(hwnd: HWND) {
    let Some((_, scale)) = LOOK.with(|l| l.get()) else { return };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
        let _ = InvalidateRect(Some(hwnd), Some(&caption_area(client.right, scale)), false);
    }
}

/// An edit got or lost the keyboard: its ground shows it.
fn invalidate_well(hwnd: HWND, id: i32) {
    let scale = LOOK.with(|l| l.get()).map_or(1.0, |(_, scale)| scale);
    // The ring goes past the edge of the ground.
    let out = (4.0 * scale).ceil() as i32;
    let Some(r) = WELLS.with(|w| w.borrow().iter().find(|w| w.id == id).map(|w| w.rect)) else { return };
    let area = RECT { left: r.left - out, top: r.top - out, right: r.right + out, bottom: r.bottom + out };
    unsafe {
        let _ = InvalidateRect(Some(hwnd), Some(&area), false);
    }
}

fn button_at(hwnd: HWND, x: i32, y: i32) -> Option<WindowButton> {
    let (_, scale) = LOOK.with(|l| l.get())?;
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    caption_buttons(client.right, scale).into_iter().find(|(_, r)| r.contains(x, y)).map(|(button, _)| button)
}

fn point_of(lparam: LPARAM) -> (i32, i32) {
    ((lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32)
}

/// The band at the top moves the window, except on its buttons.
fn caption_hit(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    let (x, y) = point_of(lparam);
    let mut point = POINT { x, y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut point);
    }
    let scale = LOOK.with(|l| l.get()).map_or(1.0, |(_, scale)| scale);
    let band = point.y >= 0 && point.y < frame::px(CAPTION_H, scale);
    let moves = band && button_at(hwnd, point.x, point.y).is_none();
    LRESULT(if moves { HTCAPTION } else { HTCLIENT } as isize)
}

/// The pointer on the window's own buttons.
fn caption_mouse(hwnd: HWND, msg: u32, lparam: LPARAM) {
    let (x, y) = point_of(lparam);
    let at = if msg == WM_MOUSELEAVE { None } else { button_at(hwnd, x, y) };
    let mut act = None;
    let changed = CAPTION.with(|c| {
        let caption = &mut *c.borrow_mut();
        let before = (caption.over, caption.pressed);
        caption.over = at;
        match msg {
            WM_LBUTTONDOWN => caption.pressed = at,
            WM_LBUTTONUP => act = caption.pressed.take().filter(|b| at == Some(*b)),
            WM_CAPTURECHANGED => caption.pressed = None,
            _ => {}
        }
        before != (caption.over, caption.pressed)
    });
    if changed {
        invalidate_caption(hwnd);
    }
    unsafe {
        match msg {
            WM_MOUSEMOVE if at.is_some() => track_leave(hwnd),
            WM_LBUTTONDOWN if at.is_some() => {
                SetCapture(hwnd);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
            }
            _ => {}
        }
        match act {
            Some(WindowButton::Minimize) => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            Some(_) => {
                // Closed under the pointer, the window opens again at rest.
                CAPTION.with(|c| c.borrow_mut().over = None);
                close();
            }
            None => {}
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    match msg {
        // A lone Alt or F10: there is no menu bar, so no menu mode.
        WM_SYSCOMMAND if frame::is_lone_menu_key(wparam.0, lparam.0) => LRESULT(0),
        // No frame: the page's name and the window's buttons take its place.
        // Windows keeps the shadow and the round corners.
        WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
        WM_NCHITTEST => caption_hit(hwnd, lparam),
        WM_ACTIVATE => {
            CAPTION.with(|c| c.borrow_mut().inactive = wparam.0 & 0xFFFF == WA_INACTIVE as usize);
            invalidate_caption(hwnd);
            default()
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED => {
            caption_mouse(hwnd, msg, lparam);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16 as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if code == EN_SETFOCUS || code == EN_KILLFOCUS {
                invalidate_well(hwnd, id);
            }
            if code == BN_CLICKED_CODE && (ID_NAV..ID_NAV + PAGES.len() as i32).contains(&id) {
                show_page((id - ID_NAV) as usize);
                return LRESULT(0);
            }
            let from = HWND(lparam.0 as _);
            if code == BN_CLICKED_CODE && crate::msg_param::from_child(hwnd, from) && select::is_select(from) {
                // Opened with no state borrowed: a pick comes back here
                // as CBN_SELCHANGE.
                select::pick(from);
                return LRESULT(0);
            }
            let mut extension = None;
            let mut layout = None;
            let mut profile = None;
            let outcome = with_state(|st| match on_command(st, id, code) {
                Outcome::Profile(command) => {
                    profile = Some(command);
                    Some(None)
                }
                Outcome::Layout(vertical, collapsed, compact) => {
                    layout = Some((vertical, collapsed, compact));
                    Some(None)
                }
                Outcome::Changed => Some(Some(st.settings.clone())),
                Outcome::Close => None,
                Outcome::Nothing => Some(None),
                Outcome::ImportPasswords => {
                    st.status_after_import = true;
                    Some(None)
                }
                Outcome::Extension(command, row) => {
                    extension = Some((command, row));
                    Some(None)
                }
            });
            match outcome {
                Some(Some(Some(settings))) => emit(settings),
                Some(None) => close(),
                _ => {}
            }
            if with_state(|st| std::mem::take(&mut st.status_after_import)) == Some(true) {
                // The menu belongs to this window; the import itself runs
                // in the main window, which shows how far it is.
                if let Some(source) = crate::vault_import::choose(hwnd, None)
                    && let Ok(main) = unsafe { GetWindow(hwnd, GW_OWNER) }
                {
                    crate::app::start_import(main, source);
                }
            }
            if let Some((vertical, collapsed, compact)) = layout {
                emit_layout(vertical, collapsed, compact);
            }
            if let (Some((command, row)), Some(handler)) = (extension, EXTENSION_HANDLER.with(|h| h.get())) {
                handler(command, row);
            }
            if let (Some(command), Some(handler)) = (profile, PROFILE_HANDLER.with(|h| h.get())) {
                handler(command);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        WM_APP_CHECKED => {
            with_state(|st| checked(st));
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let suggested = unsafe { crate::msg_param::read::<RECT>(lparam) }.copied();
            rescale((wparam.0 & 0xFFFF) as u32, suggested);
            LRESULT(0)
        }
        WM_NOTIFY => {
            // The switches are native check boxes, drawn by Nea.
            // Windows does not marshal WM_NOTIFY: from another program,
            // lParam points into that program, or nowhere.
            let Some(header) = (unsafe { crate::msg_param::read::<NMHDR>(lparam) })
                .filter(|header| crate::msg_param::from_child(hwnd, header.hwndFrom))
            else {
                return LRESULT(0);
            };
            let is_check = header.code == NM_CUSTOMDRAW
                && unsafe {
                    (GetWindowLongW(header.hwndFrom, GWL_STYLE) as u32 & BS_TYPEMASK as u32) == BS_AUTOCHECKBOX as u32
                };
            let custom = || unsafe { crate::msg_param::read::<NMCUSTOMDRAW>(lparam) };
            match (LOOK.with(|l| l.get()), is_check.then(custom).flatten()) {
                (Some((palette, scale)), Some(nm)) => {
                    widgets::draw_switch(nm, Color::from(palette.field), &palette, scale)
                }
                _ => default(),
            }
        }
        WM_DRAWITEM => {
            // Only from our own controls: another program can send any lParam.
            let Some(item) = (unsafe { crate::msg_param::read::<DRAWITEMSTRUCT>(lparam) })
                .filter(|item| crate::msg_param::from_child(hwnd, item.hwndItem))
            else {
                return LRESULT(0);
            };
            let Some((palette, scale)) = LOOK.with(|l| l.get()) else { return LRESULT(1) };
            match item.CtlType {
                ODT_BUTTON => draw_button(item, &palette, scale),
                // Out of a paint (a row clicked): `paint_list` draws it.
                ODT_LISTBOX => unsafe {
                    let _ = InvalidateRect(Some(item.hwndItem), Some(&item.rcItem), false);
                },
                _ => {}
            }
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let colors = COLORS.with(|c| c.get());
            if colors.shell.0 == 0 {
                return default();
            }
            let hdc = HDC(wparam.0 as _);
            let control = HWND(lparam.0 as _);
            let on_card = ON_CARD.with(|c| c.borrow().contains(&(control.0 as isize)));
            // A read-only edit asks for its colour as a label does.
            let sheet = msg == WM_CTLCOLORLISTBOX || unsafe { GetDlgCtrlID(control) } == ID_EXT_ERR_DETAIL;
            let (brush, ground) = match (msg == WM_CTLCOLOREDIT, on_card) {
                _ if sheet => colors.card,
                (true, true) => colors.soft,
                (true, false) | (false, true) => colors.card,
                (false, false) => colors.shell,
            };
            // A note, or a label whose control is off, in the quieter ink.
            let quiet = msg == WM_CTLCOLORSTATIC
                && !sheet
                && (NOTES.with(|n| n.borrow().contains(&(control.0 as isize)))
                    || unsafe { !IsWindowEnabled(control).as_bool() });
            unsafe {
                SetTextColor(hdc, COLORREF(if quiet { colors.muted } else { colors.ink }));
                SetBkColor(hdc, COLORREF(ground));
            }
            LRESULT(brush)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PRINTCLIENT => {
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rect);
            }
            if let Some((palette, scale)) = LOOK.with(|l| l.get()) {
                let hdc = HDC(wparam.0 as _);
                SURFACES.with(|s| s.borrow_mut().0.paint(hdc, rect, |g| paint_ground(g, hwnd, rect, &palette, scale)));
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &mut rect);
                if let Some(page) = PICTURE.with(|p| p.take()) {
                    let _ = BitBlt(hdc, 0, 0, rect.right, rect.bottom, Some(page), 0, 0, SRCCOPY);
                } else if let Some((palette, scale)) = LOOK.with(|l| l.get()) {
                    // Only what is asked for: a hover on a button of the
                    // caption does not draw the page again.
                    SURFACES.with(|s| {
                        s.borrow_mut().0.paint(hdc, ps.rcPaint, |g| paint_ground(g, hwnd, rect, &palette, scale))
                    });
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => default(),
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/settings_window.rs"]
#[rustfmt::skip]
mod tests;
