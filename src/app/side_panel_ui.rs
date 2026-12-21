//! The side panel of an extension as the person meets it (`side_panel`): a
//! card on the right of the window with a header (the extension's icon and
//! name, a menu to pick another panel, a close button) and the page of the
//! panel under it, a grip to drag its width, and the calls that open, close
//! and set it (`chrome.sidePanel`, through the shim).
//!
//! The panel is one per window. It follows the tab on screen: the options
//! of that tab say whether the panel stays and which page it shows, and the
//! page of the panel is told which tab is beside it. The view exists only
//! while the panel is on screen: a window too narrow for it, a locked window
//! and a page in full screen destroy it, and it is made again when they end.

use std::collections::HashMap;

use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{ClientToScreen, InvalidateRect},
    UI::{
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        WindowsAndMessaging::{IDC_SIZEWE, LoadCursorW, SetCursor},
    },
};

use super::App;
use crate::{
    design::{Palette, size},
    extensions::Extension,
    gfx::{Align, Font, Painter, RectF},
    menu::{Anchor, HAlign, Menu, VAlign},
    side_panel::{self, Event, ExtensionOptions, Frame, Op, Why},
    tabbar::{self, Rect},
    web,
};

/// In the picker menu: the nth extension of the list.
const MENU_PICK: usize = 100;
/// The close button, in CSS pixels, and the air at the right of it.
const CLOSE_SIDE: f32 = 24.0;
const HEADER_AIR: f32 = 10.0;
/// The picker's chevron.
const CHEVRON: f32 = 3.5;

/// What a press or a hover can be on, in the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Title,
    Close,
}

/// The panel that the person or an extension asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    /// The engine id of the extension.
    extension: String,
    /// The page it shows now (relative to the extension), and the page it
    /// shows for a tab with no options of its own.
    path: String,
    base: String,
    /// The person asked for it: the page takes the keyboard when it is in.
    focus: bool,
}

#[derive(Default)]
pub(super) struct SidePanel {
    wanted: Option<Wanted>,
    /// What each extension set, by its engine id (memory only: as in Chrome,
    /// an option for one tab goes with the tab).
    options: HashMap<String, ExtensionOptions>,
    /// Where the parts are now; set while the panel is on screen.
    frame: Option<Frame>,
    /// The tab of Nea that the page of the panel was last told is beside it.
    told: Option<u64>,
    /// The tab that the page's first script said was beside it.
    first: Option<u64>,
    hover: Option<Part>,
    pressed: Option<Part>,
    resizing: bool,
}

impl SidePanel {
    /// The engine id of the extension whose panel is wanted (it may be
    /// hidden by a narrow window).
    pub(super) fn wanted_extension(&self) -> Option<&str> {
        self.wanted.as_ref().map(|w| w.extension.as_str())
    }

    fn rect_of(&self, part: Part, scale: f32) -> Option<Rect> {
        let frame = self.frame?;
        let side = (CLOSE_SIDE * scale).round() as i32;
        let air = (HEADER_AIR * scale).round() as i32;
        let mid = (frame.header.top + frame.header.bottom) / 2;
        let close =
            Rect::new(frame.header.right - air - side, mid - side / 2, frame.header.right - air, mid + side / 2);
        Some(match part {
            Part::Close => close,
            Part::Title => Rect::new(frame.header.left, frame.header.top, close.left, frame.header.bottom),
        })
    }

    fn part_at(&self, x: i32, y: i32, scale: f32) -> Option<Part> {
        [Part::Close, Part::Title].into_iter().find(|p| self.rect_of(*p, scale).is_some_and(|r| r.contains(x, y)))
    }
}

impl App {
    // ---------- layout ----------

    /// Makes room for the panel on the right of the page area. Called by
    /// the layout with the page area as the strip left it.
    pub(super) fn reserve_side_panel(&mut self, content: Rect) -> Rect {
        let hidden = self.side_panel.wanted.is_none() || self.locked() || self.fullscreen.on();
        let width = if self.settings.side_panel_width > 0.0 {
            self.settings.side_panel_width
        } else {
            side_panel::DEFAULT_WIDTH
        };
        self.side_panel.frame = if hidden { None } else { side_panel::frame(content, width, f64::from(self.scale)) };
        self.side_panel.frame.map_or(content, |frame| frame.page)
    }

    /// How the panel stands, for script control.
    pub(super) fn side_panel_state(&self) -> serde_json::Value {
        let rect = |r: Rect| [r.left, r.top, r.right, r.bottom];
        serde_json::json!({
            "wanted": self.side_panel.wanted_extension(),
            "path": self.side_panel.wanted.as_ref().map(|w| w.path.clone()),
            "frame": self.side_panel.frame.map(|f| serde_json::json!({
                "page": rect(f.page), "grip": rect(f.grip), "card": rect(f.card),
                "header": rect(f.header), "body": rect(f.body),
            })),
            "width": self.settings.side_panel_width,
            "view": side_panel::state(),
            "content": rect(self.layout.content),
            "on_click": self.settings.side_panel_on_click.iter().collect::<Vec<_>>(),
        })
    }

    /// Where the panel is on screen, when it is.
    pub(super) fn side_panel_frame(&self) -> Option<Frame> {
        self.side_panel.frame
    }

    /// The window is locked or the layout has no room: no panel on screen.
    pub(super) fn side_panel_hidden(&mut self) {
        self.side_panel.frame = None;
    }

    /// Where the page of the panel goes: the view is made when the panel
    /// comes on screen, moved when the window changes, and destroyed when
    /// it leaves. Called after the pages are placed.
    pub(super) fn place_side_panel(&mut self) {
        let (Some(frame), Some(wanted)) = (self.side_panel.frame, self.side_panel.wanted.clone()) else {
            if side_panel::close() {
                self.side_panel.told = None;
            }
            return;
        };
        let Some(url) = self.side_panel_url(&wanted.extension, &wanted.path) else { return };
        if side_panel::is_open() && side_panel::extension().as_deref() != Some(wanted.extension.as_str()) {
            side_panel::close();
        }
        if side_panel::is_open() {
            side_panel::navigate(&wanted.extension, &url);
            side_panel::place(frame.body.win());
            return;
        }
        let Some(env) = self.env.clone() else { return };
        let (tab, title, page_url) = self.beside_panel();
        let script = side_panel::page_script(tab.and_then(|t| self.engine_tab_of(t)), &page_url, &title);
        let request = side_panel::Request {
            owner: self.hwnd,
            env: &env,
            extension: &wanted.extension,
            url: &url,
            script,
            bounds: frame.body.win(),
        };
        match side_panel::open(request) {
            Ok(_) => {
                self.side_panel.first = tab;
                self.side_panel.told = tab;
            }
            Err(error) => crate::diag::trace(|| format!("side panel: cannot open: {error}")),
        }
    }

    /// The tab on screen and what the panel says of it: Nea tab, title and
    /// address. A private tab says nothing: no extension runs there.
    fn beside_panel(&self) -> (Option<u64>, String, String) {
        match self.tabs.active_tab().filter(|t| !t.private) {
            Some(tab) => (Some(tab.id), tab.title.clone(), tab.url.clone()),
            None => (self.tabs.active, String::new(), String::new()),
        }
    }

    fn side_panel_url(&self, engine_id: &str, path: &str) -> Option<String> {
        let index = self.extensions.registry.find_engine(engine_id)?;
        self.extensions.registry.extensions.get(index)?.page_url(path)
    }

    // ---------- opening and closing ----------

    /// The extensions that have a side panel to show for the tab on screen:
    /// the page comes from its manifest or from what it set (for all tabs,
    /// or for this one), and it is not disabled there. Enabled ones only.
    pub(super) fn side_panel_extensions(&self) -> Vec<usize> {
        if self.extensions.engine_on != Some(true) {
            return Vec::new();
        }
        let tab = self.tabs.active.and_then(|id| self.engine_tab_of(id));
        self.extensions
            .registry
            .extensions
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let Some(id) = e.engine_id.as_ref().filter(|_| e.enabled) else { return false };
                side_panel::resolve(e.side_panel.as_deref(), self.side_panel.options.get(id), tab).usable()
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The person asks for the panel of extension `index` (a menu, its
    /// button): it opens, or closes when it is the one that is open.
    pub(super) fn toggle_side_panel(&mut self, index: usize) -> bool {
        let Some(id) = self.extensions.registry.extensions.get(index).and_then(|e| e.engine_id.clone()) else {
            return false;
        };
        if self.side_panel.wanted.as_ref().is_some_and(|w| w.extension == id) {
            self.close_side_panel("its button again");
            return true;
        }
        self.open_side_panel(&id, None, None, true)
    }

    /// Opens the panel of the extension with this engine id for the tab on
    /// screen (`tab`: the engine tab the extension means; `path`: the page
    /// the shim found). False when the extension has no panel for it, or
    /// no panel can show now.
    pub(super) fn open_side_panel(
        &mut self,
        engine_id: &str,
        tab: Option<i64>,
        path: Option<String>,
        focus: bool,
    ) -> bool {
        let Some(index) = self.extensions.registry.find_engine(engine_id) else { return false };
        let extension = &self.extensions.registry.extensions[index];
        if !extension.enabled || self.extensions.engine_on != Some(true) || self.locked() {
            return false;
        }
        let Some(active) = self.tabs.active_tab().filter(|t| !t.private).map(|t| t.id) else { return false };
        // A tab that is not the one on screen has no panel to show now.
        let here = self.engine_tab_of(active);
        if tab.is_some() && here.is_some() && tab != here {
            return false;
        }
        let fallback = path.or_else(|| extension.side_panel.clone());
        let options = self.side_panel.options.get(engine_id);
        let resolved = side_panel::resolve(fallback.as_deref(), options, here);
        let base = side_panel::resolve(fallback.as_deref(), options, None);
        let (Some(path), Some(base)) = (resolved.path.clone().filter(|_| resolved.enabled), base.path) else {
            return false;
        };
        crate::diag::trace(|| format!("side panel: {engine_id} opens {path}"));
        self.close_popup_bubble("the side panel opened");
        let same = self.side_panel.wanted.as_ref().is_some_and(|w| w.extension == engine_id);
        self.side_panel.wanted = Some(Wanted { extension: engine_id.to_string(), path, base, focus });
        if !same {
            self.side_panel.told = None;
        }
        self.relayout();
        true
    }

    /// Closes the panel and destroys its view. `why` goes to the trace.
    pub(super) fn close_side_panel(&mut self, why: &str) {
        let Some(wanted) = self.side_panel.wanted.take() else { return };
        crate::diag::trace(|| format!("side panel: {} closed ({why})", wanted.extension));
        self.side_panel.frame = None;
        self.side_panel.told = None;
        self.side_panel.hover = None;
        self.side_panel.pressed = None;
        self.side_panel.resizing = false;
        side_panel::close();
        self.relayout();
        self.restore_focus();
    }

    /// The tab on screen changed (or its options): the panel follows. The
    /// options of the new tab say whether it stays and which page it shows,
    /// and the page is told which tab is beside it.
    pub(super) fn side_panel_follows(&mut self) {
        let Some(wanted) = self.side_panel.wanted.clone() else { return };
        let active = self.tabs.active;
        if self.side_panel.told == active && side_panel::is_open() {
            return;
        }
        let private = self.tabs.active_tab().is_none_or(|t| t.private);
        let tab = active.and_then(|id| self.engine_tab_of(id));
        let resolved = side_panel::resolve(Some(&wanted.base), self.side_panel.options.get(&wanted.extension), tab);
        if private || !resolved.usable() {
            self.close_side_panel("not enabled for this tab");
            return;
        }
        self.side_panel.told = active;
        if let Some(path) = resolved.path.filter(|p| *p != wanted.path)
            && let Some(url) = self.side_panel_url(&wanted.extension, &path)
        {
            crate::diag::trace(|| format!("side panel: {} shows {path} for tab {tab:?}", wanted.extension));
            if let Some(w) = self.side_panel.wanted.as_mut() {
                w.path = path;
            }
            side_panel::navigate(&wanted.extension, &url);
        }
        self.tell_side_panel_tab();
    }

    /// Tells the page of the panel which tab is beside it, once it is in.
    fn tell_side_panel_tab(&self) {
        if !side_panel::is_loaded() || self.side_panel.first == self.side_panel.told {
            return;
        }
        let (tab, title, url) = self.beside_panel();
        side_panel::run(&side_panel::follow_script(tab.and_then(|t| self.engine_tab_of(t)), &url, &title));
    }

    /// A tab is gone: its options go with it.
    pub(super) fn side_panel_forget_tab(&mut self, engine_tab: i64) {
        for options in self.side_panel.options.values_mut() {
            options.forget_tab(engine_tab);
        }
    }

    /// The extension was removed or turned off.
    pub(super) fn side_panel_extension_gone(&mut self, engine_id: &str) {
        if self.side_panel.wanted.as_ref().is_some_and(|w| w.extension == engine_id) {
            self.close_side_panel("its extension is gone");
        }
        self.side_panel.options.remove(engine_id);
    }

    /// A call of the shim about the side panel.
    pub(super) fn on_side_panel_op(&mut self, extension: String, op: Op) {
        crate::diag::trace(|| format!("side panel: {extension} asks {op:?}"));
        match op {
            Op::Open { tab, path } => {
                self.open_side_panel(&extension, tab, path, false);
            }
            Op::Close { tab } => {
                let here = self.tabs.active.and_then(|id| self.engine_tab_of(id));
                if self.side_panel.wanted.as_ref().is_some_and(|w| w.extension == extension)
                    && (tab.is_none() || here.is_none() || tab == here)
                {
                    self.close_side_panel("the extension closed it");
                }
            }
            Op::Options { tab, change } => {
                self.side_panel.options.entry(extension.clone()).or_default().set(tab, change);
                if self.side_panel.wanted.as_ref().is_some_and(|w| w.extension == extension) {
                    // The page and the switch are decided again.
                    self.side_panel.told = None;
                    self.side_panel_follows();
                    self.relayout();
                }
            }
            Op::Behavior { on_click } => {
                let changed = if on_click {
                    self.settings.side_panel_on_click.insert(extension)
                } else {
                    self.settings.side_panel_on_click.remove(&extension)
                };
                if changed {
                    self.save_settings();
                }
            }
        }
    }

    /// Whether the button of this extension opens its panel (`setPanelBehavior`).
    pub(super) fn opens_panel_on_click(&self, extension: &Extension) -> bool {
        extension.engine_id.as_ref().is_some_and(|id| self.settings.side_panel_on_click.contains(id))
    }

    // ---------- events of the view ----------

    pub(super) fn on_side_panel_event(&mut self, event: Event) {
        match event {
            Event::Ready(serial, result) => {
                side_panel::view_ready(serial, result);
            }
            Event::Loaded(serial) => {
                if side_panel::serial() != Some(serial) {
                    return;
                }
                let first = !side_panel::is_loaded();
                side_panel::loaded(serial);
                self.tell_side_panel_tab();
                if first && self.side_panel.wanted.as_ref().is_some_and(|w| w.focus) {
                    side_panel::focus();
                }
            }
            Event::Close(serial, why) => {
                if side_panel::serial() == Some(serial) {
                    self.close_side_panel(match why {
                        Why::PageClosed => "the page closed itself",
                        Why::Failed => "its process ended",
                    });
                }
            }
            Event::NewWindow(serial, url, request) => {
                // The new tab loads the address itself.
                web::answer_new_window(request.id, None);
                if side_panel::serial() != Some(serial) {
                    return;
                }
                let at = self.tabs.after_active();
                self.open_tab(&url, at);
            }
            Event::Message(serial, source, json) => {
                if side_panel::serial() != Some(serial) {
                    return;
                }
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                self.on_view_message(&source, &json, now);
            }
        }
    }

    // ---------- painting ----------

    pub(super) fn paint_side_panel(&self, g: &Painter, pal: &Palette) {
        let Some(frame) = self.side_panel.frame else { return };
        let Some(wanted) = &self.side_panel.wanted else { return };
        let (width, height) = self.client_size();
        let scale = self.scale;
        let px = |v: f32| v * scale;
        let maximized = self.is_maximized();
        let radii = tabbar::card_radii(frame.card, width, height, scale, maximized);
        let mut ring = tabbar::rounded_points(RectF::from(frame.card).inset(-0.5, -0.5), radii.map(|r| r + 0.5));
        ring.push(ring[0]);
        g.polyline(&ring, 1.0, pal.line);
        g.polygon(&tabbar::rounded_points(frame.card.into(), radii), pal.field);
        let h = frame.header;
        g.fill(RectF::new(h.left as f32, (h.bottom - 1) as f32, h.right as f32, h.bottom as f32), pal.line);

        let Some(extension) = self
            .extensions
            .registry
            .find_engine(&wanted.extension)
            .and_then(|i| self.extensions.registry.extensions.get(i))
        else {
            return;
        };
        let title = self.side_panel.rect_of(Part::Title, scale).unwrap_or(h);
        let over = |part| match (self.side_panel.pressed == Some(part), self.side_panel.hover == Some(part)) {
            (true, _) => (0.0, 1.0),
            (_, true) => (1.0, 0.0),
            _ => (0.0, 0.0),
        };
        // The name and the icon are one button when there is a choice.
        let choice = self.side_panel_extensions().len() > 1;
        if choice {
            let (hover, pressed) = over(Part::Title);
            let chip = RectF::from(title).inset(px(4.0), px(4.0));
            tabbar::ghost_ground(g, chip, px(size::RADIUS), hover, pressed, pal);
        }
        let mark = self.extension_mark(extension, None);
        let slot = RectF::new(
            title.left as f32 + px(10.0),
            title.top as f32,
            title.left as f32 + px(34.0),
            title.bottom as f32,
        );
        tabbar::draw_extension_mark(
            g,
            slot,
            &tabbar::ExtensionMark { badge: String::new(), enabled: true, ..mark },
            pal,
            scale,
        );
        let font = Font::new(px(size::TEXT), size::MEDIUM, Align::Leading);
        let text_right = title.right as f32 - if choice { px(26.0) } else { px(8.0) };
        let name = RectF::new(slot.right + px(2.0), title.top as f32, text_right, title.bottom as f32);
        g.text(&extension.name, name, font, pal.ink);
        if choice {
            let used = g.measure(&extension.name, font).min(name.width());
            let cx = name.left + used + px(10.0);
            let cy = (title.top + title.bottom) as f32 / 2.0 + px(1.0);
            let arm = px(CHEVRON);
            g.polyline(
                &[(cx - arm, cy - arm / 2.0), (cx, cy + arm / 2.0), (cx + arm, cy - arm / 2.0)],
                1.3 * scale,
                pal.ink_muted,
            );
        }
        let close = self.side_panel.rect_of(Part::Close, scale).unwrap_or(h);
        let (hover, pressed) = over(Part::Close);
        tabbar::ghost_ground(g, close.into(), px(size::RADIUS), hover, pressed, pal);
        let (cx, cy) = RectF::from(close).center();
        let arm = px(4.0);
        let ink = if hover > 0.0 || pressed > 0.0 { pal.ink } else { pal.ink_muted };
        g.line((cx - arm, cy - arm), (cx + arm, cy + arm), 1.3 * scale, ink);
        g.line((cx - arm, cy + arm), (cx + arm, cy - arm), 1.3 * scale, ink);
    }

    // ---------- the mouse ----------

    /// A press in the panel's header or on its grip. True when it was one.
    pub(super) fn side_panel_mouse_down(&mut self, x: i32, y: i32) -> bool {
        let Some(frame) = self.side_panel.frame else { return false };
        if frame.grip.contains(x, y) {
            if self.mode.is_some() {
                self.close_omnibar();
            }
            self.side_panel.resizing = true;
            unsafe {
                SetCapture(self.hwnd);
                SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
            }
            return true;
        }
        if !frame.card.contains(x, y) {
            return false;
        }
        if self.mode.is_some() {
            self.close_omnibar();
        }
        match self.side_panel.part_at(x, y, self.scale) {
            Some(Part::Close) => {
                self.side_panel.pressed = Some(Part::Close);
                self.invalidate_side_panel_header();
            }
            Some(Part::Title) => {
                self.side_panel.pressed = Some(Part::Title);
                self.invalidate_side_panel_header();
                self.side_panel_menu();
            }
            None => {}
        }
        true
    }

    /// The button comes up: a press on the close button that is still on it
    /// closes the panel.
    pub(super) fn side_panel_mouse_up(&mut self, x: i32, y: i32) -> bool {
        if self.side_panel.resizing {
            self.side_panel.resizing = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.save_settings();
            self.focus_page();
            return true;
        }
        let Some(pressed) = self.side_panel.pressed.take() else { return false };
        self.invalidate_side_panel_header();
        if pressed == Part::Close && self.side_panel.part_at(x, y, self.scale) == Some(Part::Close) {
            self.close_side_panel("the close button");
        }
        true
    }

    /// While the grip is held, the panel follows the pointer.
    pub(super) fn side_panel_drag(&mut self, x: i32) -> bool {
        if !self.side_panel.resizing {
            return false;
        }
        let Some(frame) = self.side_panel.frame else { return true };
        let scale = f64::from(self.scale);
        // The room is the page area with the panel in it (CSS pixels).
        let room = f64::from(frame.card.right - frame.page.left) / scale - side_panel::GRIP;
        let wanted =
            side_panel::clamp_width(side_panel::width_at(frame.card.right, x, scale).max(side_panel::MIN_WIDTH), room);
        if (wanted - self.settings.side_panel_width).abs() >= 0.5 {
            self.settings.side_panel_width = wanted;
            self.relayout();
        }
        unsafe {
            SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
        }
        true
    }

    /// The pointer moved over the header: the part under it lights.
    pub(super) fn side_panel_hover(&mut self, x: i32, y: i32) {
        if self.side_panel.frame.is_none() {
            return;
        }
        let part = self.side_panel.part_at(x, y, self.scale);
        if part != self.side_panel.hover {
            self.side_panel.hover = part;
            self.invalidate_side_panel_header();
        }
    }

    pub(super) fn side_panel_mouse_leave(&mut self) {
        if self.side_panel.hover.take().is_some() {
            self.invalidate_side_panel_header();
        }
    }

    /// The resize cursor over the grip (WM_SETCURSOR).
    pub(super) fn cursor_on_side_panel_grip(&self) -> bool {
        let Some(frame) = self.side_panel.frame else { return false };
        let mut point = POINT::default();
        unsafe {
            if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point).is_err() {
                return false;
            }
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut point);
        }
        frame.grip.contains(point.x, point.y)
    }

    fn invalidate_side_panel_header(&self) {
        if let Some(frame) = self.side_panel.frame {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&frame.header.win()), false);
            }
        }
    }

    // ---------- the menu ----------

    /// The panels that can be shown, to pick another one (checked: the one
    /// that is open).
    fn side_panel_menu(&mut self) {
        let Some(frame) = self.side_panel.frame else { return };
        let list = self.side_panel_extensions();
        if list.len() < 2 {
            self.side_panel.pressed = None;
            self.invalidate_side_panel_header();
            return;
        }
        let open = self.side_panel.wanted.as_ref().map(|w| w.extension.clone());
        let mut menu = Menu::new();
        for &index in &list {
            let extension = &self.extensions.registry.extensions[index];
            let mark = self.extension_mark(extension, None);
            let current = extension.engine_id == open;
            menu.check(MENU_PICK + index, &extension.name, current).icon(mark.icon, false);
        }
        let title = self.side_panel.rect_of(Part::Title, self.scale).unwrap_or(frame.header);
        let mut point = POINT { x: title.left + (8.0 * self.scale) as i32, y: title.bottom };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut point);
        }
        let chosen = self.show_menu_at(menu, Anchor::aligned(point.x, point.y, HAlign::Left, VAlign::Top));
        self.side_panel.pressed = None;
        self.invalidate_side_panel_header();
        if chosen >= MENU_PICK {
            let index = chosen - MENU_PICK;
            let id = self.extensions.registry.extensions.get(index).and_then(|e| e.engine_id.clone());
            if let Some(id) = id.filter(|id| open.as_deref() != Some(id.as_str())) {
                self.open_side_panel(&id, None, None, true);
            }
        }
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/unit/app/side_panel_ui.rs"]
#[rustfmt::skip]
mod tests;
