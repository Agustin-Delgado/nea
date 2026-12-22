//! Extensions as the person meets them: the puzzle button and its native
//! menu, the pinned ones beside it, "Install extension" in the field when a
//! Web Store link is pasted, the developer's unpacked folders, and the
//! section in Settings. What is installed lives in `extensions::Registry`;
//! what the engine has loaded is brought in line with it (`sync_extensions`)
//! whenever a view exists to reach the profile through.
//!
//! WebView2 draws no extension UI (no toolbar, no popup bubble, no side
//! panel). The pop-up opens in a bubble of Nea's own (`bubble_ui`), the side
//! panel in a panel on the right of the window (`side_panel_ui`); an options
//! page opens as a tab (docs/extensions.md).

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use webview2_com::{
    Microsoft::Web::WebView2::Win32::{GetAvailableCoreWebView2BrowserVersionString, ICoreWebView2},
    take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

use super::{App, Row, with_app};
use crate::{
    extension_host::{self, HostEvent},
    extensions::{self, Extension, Outcome, Registry, Staged},
    inject,
    menu::{Anchor, HAlign, Menu, VAlign},
    settings_window::{self, ExtensionCommand},
    tabs::Live,
    webstore::{self, Answer, StoreRequest},
};

/// How long after the last start reload of an extension a failed page load
/// loads again: the stopped load ends a few milliseconds after the
/// extension comes back.
const CUT_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Asks the window to do something that opens a modal dialog (a folder
/// picker, a confirmation) once the app is no longer borrowed.
pub(super) const WM_APP_EXTENSION_ACTION: u32 = WM_APP + 41;
const ACTION_LOAD_UNPACKED: usize = 1;
const ACTION_REMOVE: usize = 2;
/// Asks the person about the first staged store package.
const ACTION_CONSENT: usize = 3;

const MENU_BASE: usize = 1000;
const MENU_STRIDE: usize = 16;
const ITEM_POPUP: usize = 0;
const ITEM_OPTIONS: usize = 1;
const ITEM_SIDE_PANEL: usize = 2;
const ITEM_ENABLED: usize = 3;
const ITEM_PINNED: usize = 4;
const ITEM_RELOAD: usize = 5;
const ITEM_REMOVE: usize = 6;
const ITEM_BUTTON: usize = 7;
/// The extension itself, at the top of the menu: what a click on its
/// button does in Chrome.
const ITEM_PRIMARY: usize = 8;
const MENU_INSTALL_HERE: usize = 900;
const MENU_LOAD_UNPACKED: usize = 901;
const MENU_SETTINGS: usize = 902;
const MENU_WEB_STORE: usize = 904;
/// Where "Get extensions" goes.
const WEB_STORE_URL: &str = "https://chromewebstore.google.com";
/// Used when the runtime's version can't be read.
const FALLBACK_BROWSER_VERSION: &str = "157.0.0.0";

#[derive(Default)]
pub(super) struct Extensions {
    pub(super) registry: Registry,
    /// Whether the running engine has extension support; None until the
    /// engine starts (it starts with the first page).
    pub(super) engine_on: Option<bool>,
    /// Folders the engine is loading, so a second sync doesn't load them twice.
    adding: Vec<String>,
    /// Store ids being downloaded, waiting for a yes, or being committed.
    installing: Vec<String>,
    /// Verified store packages that wait for the person's yes, in order.
    consent: Vec<Staged>,
    /// Store pages that wait for the end of an install: (store id, tab).
    pages: Vec<(String, u64)>,
    /// Store pages that wait for the end of a removal: (store id, tab).
    removing: Vec<(String, u64)>,
    /// Tabs showing a page of an extension being reloaded: the engine moves
    /// them off the page while it unloads, and they go back once it is in.
    restore: Vec<(String, Vec<(u64, String)>)>,
    synced: bool,
    /// Folders whose shim changed at start: the engine still runs the code
    /// it loaded before, so they load again, with no notice.
    reload: Vec<String>,
    quiet: Vec<String>,
    /// Until when a page load that fails loads again: a reload of an
    /// extension stops the loads that are in progress. At the first start
    /// of a new Nea, the load of the first tab stopped (status 9) 5 ms
    /// after its extension came back.
    cut_until: Option<std::time::Instant>,
    /// The tabs that loaded again: one time each.
    reloaded_tabs: Vec<u64>,
    /// Out-of-sight tabs that send a click on an extension's button.
    button_tabs: Vec<u64>,
    /// The engine's tab id of each tab, as the extensions know them.
    engine_tabs: std::collections::HashMap<i64, u64>,
    /// A tab the extension asked to show before Nea knew which tab it is:
    /// (engine tab id, when). Shown when the tab says its id.
    pending_show: Option<(i64, std::time::Instant)>,
    /// The last thing that happened, shown first in the menu.
    notice: Option<String>,
    /// What each extension set on its button, by its engine id
    /// (`action_look`). In memory only, as in Chrome.
    pub(super) looks: std::collections::HashMap<String, crate::action_look::Look>,
    /// What failed in each extension, by its engine id (`extension_errors`).
    pub(super) errors: crate::extension_errors::Errors,
    /// The commands that have a key now, by the number that
    /// `Command::Extension` carries: the extension (its engine id) and the
    /// name of the command. Made again by `rebuild_extension_shortcuts`.
    commands: Vec<(String, String)>,
    /// The icons of the buttons, decoded once: by folder and file. `None`:
    /// a file that is not a picture Nea reads (an SVG).
    icons: std::cell::RefCell<Icons>,
}

/// Folder and file -> the picture, or `None` for a file that is none.
type Icons = std::collections::HashMap<(String, String), Option<Rc<crate::image::Pixels>>>;

/// The side of a decoded icon: sharp at 16 DIP up to 200 %.
const ICON_SIDE: u32 = 32;
/// The decoded icons kept (4 KB each). An extension that sets a new file
/// for each frame of an animation fills it; past it, all are read again.
const MAX_ICONS: usize = 64;

impl Extensions {
    /// The place of a command that has a key in force (`Command::Extension`).
    pub(super) fn command_slot(&self, extension: &str, name: &str) -> Option<u16> {
        self.commands.iter().position(|(e, n)| e == extension && n == name).map(|i| i as u16)
    }

    /// The picture in `file` of the extension in `folder`, ready to draw.
    fn icon(&self, folder: &str, file: &str) -> Option<Rc<crate::image::Pixels>> {
        let key = (folder.to_string(), file.to_string());
        if let Some(known) = self.icons.borrow().get(&key) {
            return known.clone();
        }
        let path = crate::extension_shim::inside_path(file).map(|file| std::path::Path::new(folder).join(file));
        let size = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
        let icon = path
            .filter(|_| size > 0 && size <= crate::image::MAX_ICON_BYTES as u64)
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| crate::image::decode_square(&bytes, ICON_SIDE))
            .map(Rc::new);
        let mut icons = self.icons.borrow_mut();
        if icons.len() >= MAX_ICONS {
            icons.clear();
        }
        icons.insert(key, icon.clone());
        icon
    }

    pub(super) fn load() -> Self {
        let registry = Registry::load();
        extensions::sweep(&registry);
        let mut registry = registry;
        for extension in &mut registry.extensions {
            extensions::fill_button(extension);
            extensions::fill_commands(extension);
        }
        let reload = extensions::apply_shims(&registry);
        // A held list (the file could not be read) is not saved this run.
        let notice = crate::storage::is_held(&extensions::registry_path()).then(|| {
            "The list of extensions could not be read. Changes are not saved until the next start.".to_owned()
        });
        Self { registry, notice, reload, ..Default::default() }
    }
}

fn on_settings_command(command: ExtensionCommand, index: Option<usize>) {
    match command {
        // Both open a modal dialog: done from the window, not from here.
        ExtensionCommand::LoadUnpacked => {
            if let Some(hwnd) = with_app(|app| app.hwnd) {
                post_action(hwnd, ACTION_LOAD_UNPACKED, 0);
            }
        }
        ExtensionCommand::Remove => {
            if let (Some(index), Some(hwnd)) = (index, with_app(|app| app.hwnd)) {
                post_action(hwnd, ACTION_REMOVE, index);
            }
        }
        _ => {
            with_app(|app| app.settings_extension_command(command, index));
        }
    }
}

fn post_action(hwnd: HWND, action: usize, index: usize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_EXTENSION_ACTION, WPARAM(action), LPARAM(index as isize));
    }
}

/// The window messages that belong to extensions; None for any other.
pub(super) fn window_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        extensions::WM_APP_EXTENSION_INSTALLED => {
            if with_app(|app| app.extensions_installed()).is_none() {
                super::retry_later(hwnd, msg, wparam, lparam);
            }
            Some(LRESULT(0))
        }
        WM_APP_EXTENSION_ACTION => {
            match wparam.0 {
                ACTION_LOAD_UNPACKED => {
                    if let Some(folder) = pick_folder(hwnd) {
                        with_app(|app| app.add_unpacked(folder));
                    }
                }
                ACTION_CONSENT => {
                    let next =
                        with_app(|app| (!app.extensions.consent.is_empty()).then(|| app.extensions.consent.remove(0)));
                    match next {
                        None => super::retry_later(hwnd, msg, wparam, lparam),
                        Some(None) => {}
                        Some(Some(staged)) => {
                            let yes = confirm(hwnd, &extensions::consent_text(&staged.extension, &staged.warnings));
                            let mut staged = Some(staged);
                            with_app(|app| {
                                if let Some(staged) = staged.take() {
                                    app.consent_answered(staged, yes);
                                }
                            });
                            // No app to tell: the files go, and the next start sweeps the rest.
                            if let Some(staged) = staged {
                                extensions::discard_in_background(staged);
                            }
                        }
                    }
                }
                ACTION_REMOVE => {
                    let index = lparam.0 as usize;
                    let name =
                        with_app(|app| app.extensions.registry.extensions.get(index).map(|e| e.name.clone())).flatten();
                    if let Some(name) = name {
                        let yes = confirm(
                            hwnd,
                            &format!("Remove '{name}'?\n\nNea deletes its data, and it stops working in all tabs."),
                        );
                        with_app(|app| app.removal_answered(index, &name, yes));
                    }
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

fn confirm(owner: HWND, text: &str) -> bool {
    let _modal = crate::diag::modal();
    unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(text),
            w!("Extensions — Nea"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

/// The system folder picker (IFileOpenDialog with FOS_PICKFOLDERS).
fn pick_folder(owner: HWND) -> Option<PathBuf> {
    let _modal = crate::diag::modal();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(w!("Load unpacked extension: select the folder with manifest.json"));
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(PathBuf::from(take_pwstr(path)))
    }
}

/// The runtime's version, which the store wants to pick a compatible package.
fn browser_version() -> String {
    let mut version = PWSTR::null();
    unsafe {
        if GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version).is_ok() && !version.is_null() {
            let text = take_pwstr(version);
            // "157.0.3800.10 beta" -> the number.
            if let Some(number) = text.split_whitespace().next().filter(|n| !n.is_empty()) {
                return number.to_string();
            }
        }
    }
    FALLBACK_BROWSER_VERSION.to_string()
}

/// One line of the menu that shows when no extension is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmptyLine {
    /// Text that only informs: it is greyed and does nothing.
    Note(&'static str),
    Separator,
    /// A command: its menu id and its text.
    Command(usize, &'static str),
}

/// The menu with no extension installed: it says so and tells how to get
/// one. `store_here`: the page in view is the Web Store page of an extension.
fn empty_menu_lines(store_here: bool) -> Vec<EmptyLine> {
    let mut lines = vec![EmptyLine::Note("No extensions installed"), EmptyLine::Separator];
    if store_here {
        lines.push(EmptyLine::Command(MENU_INSTALL_HERE, "Install extension from this page"));
    }
    lines.push(EmptyLine::Command(MENU_WEB_STORE, "Get extensions from the Chrome Web Store…"));
    lines.push(EmptyLine::Command(MENU_SETTINGS, "Manage extensions…"));
    lines
}

fn append_empty_lines(menu: &mut Menu, lines: &[EmptyLine]) {
    for line in lines {
        match *line {
            EmptyLine::Note(text) => {
                menu.note(text);
            }
            EmptyLine::Separator => menu.separator(),
            EmptyLine::Command(id, text) => {
                menu.item(id, text);
            }
        }
    }
}

/// Takes out the tabs that wait for `id`.
fn take_pages(pages: &mut Vec<(String, u64)>, id: &str) -> Vec<u64> {
    let mut taken = Vec::new();
    pages.retain(|(i, tab)| {
        if i == id {
            taken.push(*tab);
            false
        } else {
            true
        }
    });
    taken
}

/// Seconds since 1970.
/// What the errors of an extension are kept by: the id that the engine
/// gave it, else its folder (a load that failed the first time).
fn errors_key(extension: &Extension) -> &str {
    extension.engine_id.as_deref().unwrap_or(&extension.path)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What a change of a button sets, for the trace: names, no values.
fn look_words(change: &crate::action_look::Change) -> String {
    let mut words = Vec::new();
    if change.reset {
        words.push("reset".to_string());
    }
    if let Some(title) = &change.title {
        words.push(format!("title={}", title.is_some()));
    }
    if let Some(badge) = &change.badge {
        words.push(format!("badge={:?}", badge.as_deref().unwrap_or("-")));
    }
    if change.badge_color.is_some() || change.text_color.is_some() {
        words.push("colours".to_string());
    }
    if let Some(enabled) = change.enabled {
        words.push(format!("enabled={enabled}"));
    }
    match &change.icon {
        Some(crate::action_look::Icon::File(path)) => words.push(format!("icon={path}")),
        Some(crate::action_look::Icon::Pixels(px)) => words.push(format!("icon={}x{}", px.width, px.height)),
        None => {}
    }
    words.join(" ")
}

fn source_label(extension: &Extension) -> &'static str {
    if extension.unpacked() { "Unpacked" } else { "Chrome Web Store" }
}

impl App {
    // ---------- what the rest of the app asks ----------

    /// The engine is about to start: extension support only if one is
    /// enabled, since each extension adds processes.
    pub(super) fn extensions_for_environment(&mut self) -> bool {
        let on = self.extensions.registry.any_enabled();
        self.extensions.engine_on = Some(on);
        on
    }

    /// For the strip: the button always shows (with no extension, its menu
    /// tells how to get one), with this many pinned ones beside it.
    pub(super) fn extension_slots(&self) -> Option<usize> {
        Some(self.extensions.registry.pinned().len())
    }

    /// The pinned extensions as the strip draws them, for the tab on screen.
    pub(super) fn extension_marks(&self) -> Vec<crate::tabbar::ExtensionMark> {
        let tab = self.shown_engine_tab();
        self.extensions.registry.extensions.iter().filter(|e| e.pinned).map(|e| self.extension_mark(e, tab)).collect()
    }

    /// The engine's id of the tab on screen, when an extension told it.
    fn shown_engine_tab(&self) -> Option<i64> {
        self.tabs.active.and_then(|tab| self.engine_tab_of(tab))
    }

    /// The button of one extension: what it set (`action_look`), else what
    /// its manifest says, else its initial.
    pub(super) fn extension_mark(&self, extension: &Extension, tab: Option<i64>) -> crate::tabbar::ExtensionMark {
        use crate::action_look::{Icon, Look};
        let none = Look::default();
        let look = extension.engine_id.as_ref().and_then(|id| self.extensions.looks.get(id)).unwrap_or(&none);
        let shown = look.shown(tab);
        let icon = match shown.icon {
            Some(Icon::Pixels(pixels)) => Some(pixels.clone()),
            Some(Icon::File(file)) => self.extensions.icon(&extension.path, file),
            None => None,
        };
        let icon =
            icon.or_else(|| extension.icon.as_ref().and_then(|file| self.extensions.icon(&extension.path, file)));
        crate::tabbar::ExtensionMark {
            initial: extension.initial(),
            icon,
            badge: shown.badge.to_string(),
            badge_color: shown.badge_color,
            text_color: shown.text_color,
            enabled: shown.enabled,
        }
    }

    /// The extensions as a script reads them: the list, what each button
    /// shows for the tab on screen, and the errors kept.
    pub(super) fn extension_states(&self) -> Vec<serde_json::Value> {
        let tab = self.shown_engine_tab();
        let offset = super::panel_ui::local_offset();
        let state = |e: &Extension| {
            let mark = self.extension_mark(e, tab);
            let errors = self.extensions.errors.of(errors_key(e));
            serde_json::json!({
                "name": e.name, "id": e.engine_id, "enabled": e.enabled, "pinned": e.pinned, "popup": e.popup,
                "button": {
                    "title": self.extension_title(e, tab),
                    "badge": mark.badge,
                    "badge_color": mark.badge_color,
                    "text_color": mark.text_color,
                    "enabled": mark.enabled,
                    "icon": mark.icon.as_ref().map(|i| [i.width, i.height]),
                },
                "errors": errors.iter().map(|entry| crate::extension_errors::line(entry, offset)).collect::<Vec<_>>(),
            })
        };
        self.extensions.registry.extensions.iter().map(state).collect()
    }

    /// What the tooltip of a pinned extension says: the title it set, else
    /// the one of its manifest, else its name.
    pub(super) fn extension_tip(&self, nth: usize) -> Option<String> {
        let extension = self.extensions.registry.extensions.iter().filter(|e| e.pinned).nth(nth)?;
        Some(self.extension_title(extension, self.shown_engine_tab()))
    }

    fn extension_title(&self, extension: &Extension, tab: Option<i64>) -> String {
        let set = extension.engine_id.as_ref().and_then(|id| self.extensions.looks.get(id));
        let set = set.and_then(|look| look.shown(tab).title.map(str::to_string));
        set.or_else(|| extension.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| extension.name.clone())
    }

    /// Whether the extension turned its button off for the tab on screen
    /// (`action.disable`): a click does nothing, as in Chrome.
    fn extension_button_off(&self, extension: &Extension) -> bool {
        let look = extension.engine_id.as_ref().and_then(|id| self.extensions.looks.get(id));
        look.is_some_and(|look| !look.shown(self.shown_engine_tab()).enabled)
    }

    /// The extension loads again, stops or goes: what it set is gone, as
    /// in Chrome. Its errors stay until the person clears them or it loads
    /// again.
    fn forget_extension_look(&mut self, engine_id: Option<&str>, path: &str) {
        if let Some(id) = engine_id {
            self.extensions.looks.remove(id);
            self.side_panel_extension_gone(id);
        }
        self.extensions.icons.borrow_mut().retain(|(folder, _), _| folder != path);
        self.invalidate();
    }

    /// A tab loads another page: what the extensions set for that tab is
    /// gone, as in Chrome. Nea sees the load itself, so no extension has
    /// to wake up and tell it.
    pub(super) fn extension_tab_navigates(&mut self, tab: u64) {
        if self.extensions.looks.is_empty() {
            return;
        }
        let Some(engine) = self.engine_tab_of(tab) else { return };
        for look in self.extensions.looks.values_mut() {
            look.forget_tab(engine);
        }
    }

    /// A tab closed: no extension keeps values for it.
    pub(super) fn extension_tab_gone(&mut self, tab: u64) {
        let Some(engine) = self.engine_tab_of(tab) else { return };
        self.extensions.engine_tabs.remove(&engine);
        self.side_panel_forget_tab(engine);
        for look in self.extensions.looks.values_mut() {
            look.forget_tab(engine);
        }
        self.extensions.looks.retain(|_, look| !look.is_empty());
    }

    /// A Web Store link in the field becomes a row that installs it.
    pub(super) fn extension_row(&self, text: &str) -> Option<(String, Row)> {
        let id = webstore::extension_id_from_link(text)?;
        let label = match self.extensions.registry.find_store(&id).map(|i| &self.extensions.registry.extensions[i]) {
            Some(installed) => format!("Update the extension '{}' from the Chrome Web Store", installed.name),
            None => format!("Install extension from the Chrome Web Store    {id}"),
        };
        Some((label, Row::InstallExtension(id)))
    }

    fn restart_needed(&self) -> bool {
        matches!(self.extensions.engine_on, Some(on) if on != self.extensions.registry.any_enabled())
    }

    fn any_webview(&self) -> Option<ICoreWebView2> {
        let active = self.tabs.active_tab().and_then(|t| match &t.live {
            Live::Ready(web) => Some(web.webview.clone()),
            _ => None,
        });
        active.or_else(|| {
            self.tabs.all().find_map(|t| match &t.live {
                Live::Ready(web) => Some(web.webview.clone()),
                _ => None,
            })
        })
    }

    /// Says what happened on the page in view (and keeps it for the menu).
    fn extension_notice(&mut self, text: String) {
        if let Some(web) = self.tabs.active_tab().and_then(|t| match &t.live {
            Live::Ready(web) => Some(web.webview.clone()),
            _ => None,
        }) {
            inject::execute(&web, &inject::toast_script(&text));
        }
        self.extensions.notice = Some(text);
        self.refresh_extension_views();
    }

    /// Strip, Settings and storage after a change of the list.
    fn refresh_extension_views(&mut self) {
        self.relayout_soft();
        self.rebuild_extension_shortcuts();
        self.sync_settings_extensions();
    }

    fn save_extensions(&mut self) {
        self.extensions.registry.save();
        self.refresh_extension_views();
    }

    // ---------- the engine ----------

    /// The first view after start: bring the profile in line once.
    pub(super) fn extensions_view_ready(&mut self) {
        if !self.extensions.synced {
            self.extensions.synced = true;
            self.sync_extensions();
        }
    }

    /// Loads (or reloads in place) a folder, keeping its open pages.
    fn load_folder(&mut self, webview: &ICoreWebView2, path: &str) {
        self.extensions.adding.push(path.to_string());
        let open = self
            .extensions
            .registry
            .find_path(path)
            .and_then(|i| self.extensions.registry.extensions[i].engine_id.clone())
            .map(|id| self.extension_tabs(&id))
            .unwrap_or_default();
        if !open.is_empty() {
            self.extensions.restore.push((path.to_string(), open));
        }
        extension_host::add(webview, path);
    }

    /// Loads a tab's page again when the start reload of an extension
    /// stopped its load (`Event::NavigationCompleted` with `ok` false).
    /// A cancel (a download, the person stops it) is not a failure, and
    /// does not load again.
    pub(super) fn load_again_if_cut(&mut self, id: u64, ok: bool, status: i32) -> bool {
        let cutting = !self.extensions.quiet.is_empty()
            || self.extensions.cut_until.is_some_and(|until| std::time::Instant::now() < until);
        if ok || !cutting || self.extensions.reloaded_tabs.contains(&id) {
            return false;
        }
        let Some(tab) = self.tabs.get(id) else { return false };
        let Live::Ready(web) = &tab.live else { return false };
        if !crate::web::is_real_navigation_failure(ok, status, &tab.url) {
            return false;
        }
        crate::diag::trace(|| format!("load again tab={id} status={status}: an extension reload stopped it"));
        web.navigate(&tab.url);
        self.extensions.reloaded_tabs.push(id);
        true
    }

    /// Tabs on one of the extension's pages: (tab, address).
    fn extension_tabs(&self, engine_id: &str) -> Vec<(u64, String)> {
        let prefix = format!("chrome-extension://{engine_id}/");
        self.tabs.all().filter(|t| t.url.starts_with(&prefix)).map(|t| (t.id, t.url.clone())).collect()
    }

    /// An extension that goes away takes its pages with it, as in Chrome.
    fn close_extension_tabs(&mut self, engine_id: Option<&str>) {
        let Some(engine_id) = engine_id else { return };
        self.close_popup_windows(Some(engine_id));
        for (tab, _) in self.extension_tabs(engine_id) {
            self.close_tab(tab);
        }
    }

    fn sync_extensions(&mut self) {
        if self.extensions.engine_on != Some(true) {
            return;
        }
        if let Some(webview) = self.any_webview() {
            extension_host::list(&webview);
        } else {
            // No view yet: the next one syncs.
            self.extensions.synced = false;
        }
    }

    pub(super) fn on_extension_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Listed(Ok(engine)) => {
                let plan = extensions::plan(&self.extensions.registry, &engine);
                self.extensions.registry.removed.retain(|id| engine.contains_key(id) && !plan.remove.contains(id));
                let Some(webview) = self.any_webview() else { return };
                for index in plan.add {
                    let path = self.extensions.registry.extensions[index].path.clone();
                    if !self.extensions.adding.contains(&path) {
                        self.load_folder(&webview, &path);
                    }
                }
                for path in std::mem::take(&mut self.extensions.reload) {
                    if !self.extensions.adding.contains(&path) && self.extensions.registry.find_path(&path).is_some() {
                        crate::diag::trace(|| format!("extension reload {path}"));
                        self.extensions.quiet.push(path.clone());
                        self.load_folder(&webview, &path);
                    }
                }
                extension_host::apply(&webview, plan.enable, plan.remove);
                self.extensions.registry.save();
            }
            HostEvent::Listed(Err(error)) => self.extension_notice(format!("Extensions: {error}")),
            HostEvent::Added(path, result) => {
                self.extensions.adding.retain(|p| *p != path);
                let quiet = self.extensions.quiet.iter().position(|p| *p == path);
                let quiet = quiet.map(|at| self.extensions.quiet.remove(at)).is_some();
                if quiet && self.extensions.quiet.is_empty() {
                    self.extensions.cut_until = Some(std::time::Instant::now() + CUT_GRACE);
                }
                if let Some(at) = self.extensions.restore.iter().position(|(p, _)| *p == path) {
                    let (_, open) = self.extensions.restore.remove(at);
                    for (id, url) in open {
                        if let Some(tab) = self.tabs.get_mut(id) {
                            tab.url = url.clone();
                            if let Live::Ready(web) = &tab.live {
                                web.navigate(&url);
                            }
                        }
                    }
                }
                let Some(index) = self.extensions.registry.find_path(&path) else { return };
                match result {
                    Ok((id, _)) => {
                        // What was kept by its folder (a load that failed
                        // before the engine gave it an id) is of the past.
                        self.extensions.errors.clear(&path);
                        let extension = &mut self.extensions.registry.extensions[index];
                        extension.engine_id = Some(id.clone());
                        let (enabled, name) = (extension.enabled, extension.name.clone());
                        if !enabled && let Some(webview) = self.any_webview() {
                            extension_host::apply(&webview, vec![(id, false)], Vec::new());
                        }
                        self.save_extensions();
                        if !quiet {
                            self.extension_notice(format!("Extension ready: {name}"));
                        }
                    }
                    Err(error) => {
                        let extension = &self.extensions.registry.extensions[index];
                        let name = extension.name.clone();
                        // Kept by the id the engine gave it the last
                        // time, else by its folder: the list of Settings
                        // finds it either way.
                        let key = errors_key(extension).to_string();
                        self.extensions.errors.add_load(&key, &error.to_string(), unix_now());
                        self.sync_settings_extensions();
                        self.extension_notice(format!("Cannot load '{name}': {error}"));
                    }
                }
            }
            HostEvent::Changed => {}
            HostEvent::StoreDownload(tab, id) => self.install_from_store(&id, Some(tab)),
        }
    }

    // ---------- installing ----------

    /// Installs a store extension: the download, the check and the unpack
    /// run on a worker thread; then the person says yes or no; then the
    /// files go in place on a worker thread. `page`: the store tab that
    /// waits for the answer, if the store's own button started it.
    pub(super) fn install_from_store(&mut self, id: &str, page: Option<u64>) {
        if let Some(tab) = page
            && !self.extensions.pages.iter().any(|(i, t)| i == id && *t == tab)
        {
            self.extensions.pages.push((id.to_string(), tab));
        }
        if self.extensions.installing.iter().any(|i| i == id) {
            return;
        }
        self.extensions.installing.push(id.to_string());
        self.extension_notice("Downloading the extension from the Chrome Web Store…".to_string());
        let hwnd = self.hwnd.0 as isize;
        let id = id.to_string();
        // The store gives some extensions only to signed-in persons: the
        // worker sends the session of the engine profile again if the first
        // try is refused.
        let webview = page.and_then(|tab| self.tab_webview(tab)).or_else(|| self.any_webview());
        let start = move |cookie: Option<String>| {
            extensions::stage_in_background(hwnd, id, browser_version, cookie);
        };
        match webview {
            Some(webview) => extension_host::cookie_header(&webview, webstore::UPDATE_SERVICE, start),
            None => start(None),
        }
    }

    fn tab_webview(&self, tab: u64) -> Option<ICoreWebView2> {
        self.tabs.get(tab).and_then(|t| match &t.live {
            Live::Ready(web) => Some(web.webview.clone()),
            _ => None,
        })
    }

    /// Gives the store pages that wait for `id` their answer.
    fn answer_store_pages(&mut self, id: &str, answer: Answer, installed: Option<&Extension>) {
        let (name, version) = installed.map_or(("", ""), |e| (e.name.as_str(), e.version.as_str()));
        let script = webstore::answer_script(id, answer, name, version);
        let pages = take_pages(&mut self.extensions.pages, id);
        self.run_in_tabs(&pages, &script);
    }

    fn run_in_tabs(&self, tabs: &[u64], script: &str) {
        for tab in tabs {
            if let Some(webview) = self.tab_webview(*tab) {
                inject::execute(&webview, script);
            }
        }
    }

    /// What the store page script asks (its own buttons).
    pub(super) fn store_page_request(&mut self, tab: u64, request: StoreRequest) {
        match request {
            StoreRequest::List => {
                let items: Vec<webstore::Listed> = self
                    .extensions
                    .registry
                    .extensions
                    .iter()
                    .filter_map(|e| {
                        Some(webstore::Listed {
                            id: e.store_id.clone()?,
                            name: e.name.clone(),
                            version: e.version.clone(),
                            enabled: e.enabled,
                        })
                    })
                    .collect();
                self.run_in_tabs(&[tab], &webstore::list_script(&items));
            }
            StoreRequest::Install(id) => self.install_from_store(&id, Some(tab)),
            StoreRequest::Remove(id) => match self.extensions.registry.find_store(&id) {
                Some(index) => {
                    if !self.extensions.removing.iter().any(|(i, t)| *i == id && *t == tab) {
                        self.extensions.removing.push((id, tab));
                    }
                    post_action(self.hwnd, ACTION_REMOVE, index);
                }
                None => self.run_in_tabs(&[tab], &webstore::removed_script(&id, false)),
            },
        }
    }

    /// The person answered the question about a removal.
    fn removal_answered(&mut self, index: usize, name: &str, yes: bool) {
        let store_id = self.extensions.registry.extensions.get(index).and_then(|e| e.store_id.clone());
        if yes {
            self.remove_extension(index, name);
        }
        if let Some(id) = store_id {
            let pages = take_pages(&mut self.extensions.removing, &id);
            self.run_in_tabs(&pages, &webstore::removed_script(&id, yes));
        }
    }

    /// The end of an install that did not happen.
    fn install_failed(&mut self, id: &str, answer: Answer, notice: String) {
        self.extensions.installing.retain(|i| i != id);
        self.answer_store_pages(id, answer, None);
        self.extension_notice(notice);
    }

    /// The worker thread finished one or more steps of store installs.
    fn extensions_installed(&mut self) {
        for (id, outcome) in extensions::take_finished() {
            match outcome {
                Outcome::Staged(staged) => {
                    self.extensions.consent.push(staged);
                    post_action(self.hwnd, ACTION_CONSENT, 0);
                }
                Outcome::Installed(extension) => {
                    self.extensions.installing.retain(|i| *i != id);
                    self.answer_store_pages(&id, Answer::Installed, Some(&extension));
                    self.extension_installed(extension);
                }
                Outcome::Failed(error) => {
                    self.install_failed(&id, Answer::Failed, format!("Cannot install the extension: {error}"))
                }
            }
        }
    }

    /// The person answered the question about a staged package.
    fn consent_answered(&mut self, staged: Staged, yes: bool) {
        if yes {
            self.extension_notice(format!("Installing: {}…", staged.extension.name));
            extensions::commit_in_background(self.hwnd.0 as isize, staged);
        } else {
            let (id, name) = (staged.id.clone(), staged.extension.name.clone());
            extensions::discard_in_background(staged);
            self.install_failed(&id, Answer::Cancelled, format!("Not installed: {name}"));
        }
    }

    /// A store extension is in its folder: the registry and the engine.
    fn extension_installed(&mut self, extension: Extension) {
        let name = extension.name.clone();
        let path = extension.path.clone();
        self.extensions.registry.upsert(extension);
        self.save_extensions();
        match self.extensions.engine_on {
            Some(true) => {
                // New or an update over loaded files: adding the
                // folder loads it, or reloads it in place.
                if let Some(webview) = self.any_webview() {
                    self.load_folder(&webview, &path);
                    self.extension_notice(format!("Installed: {name}. Loading…"));
                } else {
                    self.extensions.synced = false;
                    self.extension_notice(format!("Installed: {name}. It loads with the next tab."));
                }
            }
            Some(false) => self.extension_notice(format!(
                "Installed: {name}. It starts when you restart Nea. With no extensions, the engine starts without extension support to save memory."
            )),
            None => self.extension_notice(format!("Installed: {name}.")),
        }
    }

    fn add_unpacked(&mut self, folder: PathBuf) {
        match extensions::from_unpacked(&folder) {
            Ok(extension) => {
                let name = extension.name.clone();
                let path = extension.path.clone();
                self.extensions.registry.upsert(extension);
                self.save_extensions();
                match self.extensions.engine_on {
                    Some(true) => match self.any_webview() {
                        Some(webview) => {
                            self.load_folder(&webview, &path);
                        }
                        None => self.extensions.synced = false,
                    },
                    Some(false) => self.extension_notice(format!("Added: {name}. It starts when you restart Nea.")),
                    None => self.extension_notice(format!("Added: {name}.")),
                }
            }
            Err(error) => self.extension_notice(format!("Cannot load {}: {error}", folder.display())),
        }
    }

    // ---------- the person's actions ----------

    fn toggle_extension(&mut self, index: usize) {
        let Some(extension) = self.extensions.registry.extensions.get_mut(index) else { return };
        extension.enabled = !extension.enabled;
        let (enabled, name, engine_id) = (extension.enabled, extension.name.clone(), extension.engine_id.clone());
        self.close_popup_bubble("an extension changed");
        if !enabled {
            self.close_extension_tabs(engine_id.as_deref());
            let path = self.extensions.registry.extensions[index].path.clone();
            self.forget_extension_look(engine_id.as_deref(), &path);
        }
        self.save_extensions();
        if self.extensions.engine_on == Some(true) {
            self.sync_extensions();
        }
        let state = if enabled { "enabled" } else { "disabled" };
        let tail = if self.restart_needed() { " Restart Nea to turn extension support on or off." } else { "" };
        self.extension_notice(format!("{name}: {state}.{tail}"));
    }

    fn toggle_pin(&mut self, index: usize) {
        if let Some(extension) = self.extensions.registry.extensions.get_mut(index) {
            extension.pinned = !extension.pinned;
            self.save_extensions();
        }
    }

    fn reload_extension(&mut self, index: usize) {
        let Some(extension) = self.extensions.registry.extensions.get_mut(index) else { return };
        if let Err(error) = extensions::refresh(extension) {
            let name = extension.name.clone();
            self.extension_notice(format!("Cannot reload '{name}': {error}"));
            return;
        }
        let (path, name, engine_id) = (extension.path.clone(), extension.name.clone(), extension.engine_id.clone());
        self.close_popup_bubble("an extension loads again");
        self.forget_extension_look(engine_id.as_deref(), &path);
        if let Some(id) = &engine_id {
            self.extensions.errors.clear(id);
        }
        self.save_extensions();
        match (self.extensions.engine_on, self.any_webview()) {
            (Some(true), Some(webview)) => {
                self.load_folder(&webview, &path);
                self.extension_notice(format!("Reloading '{name}'…"));
            }
            _ => self.extension_notice(format!("'{name}' reloads when the engine has extension support.")),
        }
    }

    fn remove_extension(&mut self, index: usize, name: &str) {
        // The bubble knows its extension by its place in the list, and
        // the places change.
        self.close_popup_bubble("an extension is removed");
        let Some(extension) = self.extensions.registry.remove(index) else { return };
        self.close_extension_tabs(extension.engine_id.as_deref());
        self.forget_extension_look(extension.engine_id.as_deref(), &extension.path);
        if let Some(id) = &extension.engine_id {
            self.extensions.errors.clear(id);
        }
        if let (Some(true), Some(webview), Some(id)) =
            (self.extensions.engine_on, self.any_webview(), extension.engine_id.clone())
        {
            extension_host::apply(&webview, Vec::new(), vec![id.clone()]);
            self.extensions.registry.removed.retain(|r| *r != id);
        }
        extensions::delete_files(&extension);
        self.save_extensions();
        self.extension_notice(format!("Removed: {name}"));
    }

    /// A click on the button of an extension with no pop-up: its own code
    /// answers it (Claude opens its panel). The engine has no way to send
    /// the click, so a page of the extension sends it (extension_shim),
    /// out of sight, with the address of the tab on screen.
    fn click_extension_button(&mut self, index: usize) {
        self.open_action_page(index, None);
    }

    /// Opens `nea-action.html` of the extension out of sight, with the
    /// address of the tab on screen. Without `command` it is a click on the
    /// button; with one, it is a shortcut that fires `commands.onCommand`.
    /// False when the extension has no such page (an unpacked one).
    fn open_action_page(&mut self, index: usize, command: Option<&str>) -> bool {
        let shown = self.tabs.active_tab().map(|t| t.url.clone()).unwrap_or_default();
        let mut query = format!("url={}", crate::omnibox::encode_query(&shown));
        if let Some(name) = command {
            query.push_str(&format!("&command={}", crate::omnibox::encode_query(name)));
        }
        self.open_action_page_with(index, &query)
    }

    /// Opens `nea-action.html` of the extension out of sight with this
    /// query: what the page tells the extension is in it.
    pub(super) fn open_action_page_with(&mut self, index: usize, query: &str) -> bool {
        let Some(extension) = self.extensions.registry.extensions.get(index) else { return false };
        let Some(page) = extension.page_url(crate::extension_shim::ACTION_PAGE) else { return false };
        if extension.unpacked() {
            return false;
        }
        let url = format!("{page}?{query}");
        let at = self.tabs.after_active();
        let id = self.tabs.insert(&url, "", false, at);
        self.tabs.mark_test(id);
        self.extensions.button_tabs.push(id);
        self.wake(id);
        self.relayout_soft();
        true
    }

    /// A message of the extension shim, sent through the page of tab id
    /// (`source`: the address of that page).
    pub(super) fn on_shim_message(&mut self, id: u64, source: &str, message: crate::extension_shim::Message) {
        use crate::extension_shim::Message;
        match message {
            Message::Tab(engine) => {
                crate::diag::trace(|| format!("extension tab {engine} is {id}"));
                self.extensions.engine_tabs.retain(|_, tab| *tab != id);
                self.extensions.engine_tabs.insert(engine, id);
                if let Some((asked, at)) = self.extensions.pending_show
                    && asked == engine
                {
                    self.extensions.pending_show = None;
                    if crate::extension_shim::show_still_wanted(at, std::time::Instant::now())
                        && !self.locked()
                        && self.tabs.active != Some(id)
                    {
                        crate::diag::trace(|| format!("extension shows tab {id} (asked before it was known)"));
                        self.select(id);
                    }
                }
            }
            Message::Show(engine) => {
                self.extensions.engine_tabs.retain(|_, tab| self.tabs.get(*tab).is_some());
                crate::diag::trace(|| format!("extension asks to show {engine} (from {id})"));
                let Some(&tab) = self.extensions.engine_tabs.get(&engine) else {
                    // A new tab says its id only when its page has loaded.
                    self.extensions.pending_show = Some((engine, std::time::Instant::now()));
                    return;
                };
                self.extensions.pending_show = None;
                if self.locked() || self.tabs.active == Some(tab) {
                    return;
                }
                crate::diag::trace(|| format!("extension shows tab {tab}"));
                self.select(tab);
            }
            Message::Popup(engine_id) => {
                crate::diag::trace(|| format!("extension {engine_id} asks for its pop-up (from {id})"));
                if !self.locked() {
                    self.open_popup_asked(&engine_id);
                }
            }
            Message::Window { extension, id: window, op } => self.on_window_message(source, extension, window, op),
            Message::Capture(page, told) => {
                // Sent by the page that records, or passed on by the
                // extension through the page of another tab.
                self.capture_told(id, source.starts_with("chrome-extension://"), &page, told);
            }
            Message::Look { extension, tab, via, url, change } => {
                if !self.shim_speaks_for(source, &extension) {
                    return;
                }
                // Told through the page of the tab it is about: that
                // engine tab is this tab.
                if via.is_some() && via == tab {
                    self.extensions.engine_tabs.retain(|_, nea| *nea != id);
                    self.extensions.engine_tabs.insert(via.unwrap_or_default(), id);
                } else if let (Some(tab), Some(url)) = (tab, url)
                    && !self.extensions.engine_tabs.contains_key(&tab)
                {
                    // Else by its address, when one tab only has it.
                    let mut same = self.tabs.all().filter(|t| t.url == url).map(|t| t.id);
                    if let (Some(nea), None) = (same.next(), same.next())
                        && !self.extensions.engine_tabs.values().any(|known| *known == nea)
                    {
                        self.extensions.engine_tabs.insert(tab, nea);
                    }
                }
                crate::diag::trace(|| format!("extension {extension} look tab={tab:?}: {}", look_words(&change)));
                self.extensions.looks.entry(extension).or_default().apply(tab, change);
                self.extension_looks_changed();
            }
            Message::Failed { extension, error } => {
                if !self.shim_speaks_for(source, &extension) {
                    return;
                }
                crate::diag::trace(|| format!("extension {extension} error {:?}: {}", error.kind, error.text));
                self.extensions.errors.add(&extension, error, unix_now());
                self.sync_settings_extensions();
            }
            Message::SidePanel { extension, op } => {
                if self.shim_speaks_for(source, &extension) {
                    self.on_side_panel_op(extension, op);
                }
            }
            Message::Auth { extension, flow, op } => {
                if self.shim_speaks_for(source, &extension) {
                    self.on_auth_op(extension, flow, op);
                }
            }
        }
    }

    /// Whether a message that came through the page at `source` can be of
    /// the extension `engine_id`: one that Nea has, and, when the page is
    /// a page of an extension, that same one.
    pub(super) fn shim_speaks_for(&self, source: &str, engine_id: &str) -> bool {
        let own = source.strip_prefix("chrome-extension://").map(|rest| rest.split('/').next().unwrap_or_default());
        self.extensions.registry.find_engine(engine_id).is_some() && own.is_none_or(|id| id == engine_id)
    }

    /// A message of the page in a view that is not a tab (the pop-up
    /// bubble, a pop-up window, the side panel), read at `now`
    /// (milliseconds since 1970). Only what is about the extension itself
    /// is taken: its button, its errors, its windows, its panel, its
    /// sign-in windows. The page is no tab.
    pub(super) fn on_view_message(&mut self, source: &str, json: &str, now: u64) {
        use crate::extension_shim::Message;
        match crate::extension_shim::parse(json, crate::extension_shim::token(), now) {
            Some(Message::Look { extension, tab, url, change, .. }) => {
                self.on_shim_message(0, source, Message::Look { extension, tab, via: None, url, change });
            }
            Some(
                message @ (Message::Failed { .. }
                | Message::Window { .. }
                | Message::SidePanel { .. }
                | Message::Auth { .. }),
            ) => self.on_shim_message(0, source, message),
            _ => {}
        }
    }

    /// A button changed: the strip draws again.
    fn extension_looks_changed(&mut self) {
        self.invalidate();
    }

    /// The engine's tab id of tab `tab`, when an extension told it.
    pub(super) fn engine_tab_of(&self, tab: u64) -> Option<i64> {
        self.extensions.engine_tabs.iter().find(|(_, nea)| **nea == tab).map(|(engine, _)| *engine)
    }

    /// The page that sent a button click closes itself: true for it.
    pub(super) fn take_button_tab(&mut self, id: u64) -> bool {
        let found = self.extensions.button_tabs.contains(&id);
        self.extensions.button_tabs.retain(|t| *t != id);
        found
    }

    /// Opens one of the extension's pages in a tab next to the active one.
    fn open_extension_page(&mut self, index: usize, page: Option<String>) {
        let Some(extension) = self.extensions.registry.extensions.get(index) else { return };
        let Some(url) = page.and_then(|p| extension.page_url(&p)) else { return };
        let at = self.tabs.after_active();
        self.open_tab(&url, at);
    }

    /// A click on a pinned extension: what a click on its button does.
    pub(super) fn open_pinned_extension(&mut self, nth: usize) {
        let Some((index, _)) = self.extensions.registry.pinned().get(nth).copied() else { return };
        if self.extensions.registry.extensions.get(index).is_some_and(|e| self.extension_button_off(e)) {
            return;
        }
        if !self.open_extension(index) {
            self.extensions_menu();
        }
    }

    /// What a click on the extension's button does in Chrome: its own code
    /// answers the click (Claude opens its panel beside the page), else its
    /// pop-up (in a bubble), its side panel or its options open. False when it has
    /// nothing to open or cannot run now.
    fn open_extension(&mut self, index: usize) -> bool {
        let Some(extension) = self.extensions.registry.extensions.get(index) else { return false };
        if self.extensions.engine_on != Some(true) || !extension.enabled || extension.engine_id.is_none() {
            return false;
        }
        // The extension said that its button opens the panel (Claude does).
        if self.opens_panel_on_click(extension) && self.side_panel_extensions().contains(&index) {
            return self.toggle_side_panel(index);
        }
        if extensions::button_without_popup(extension) {
            self.click_extension_button(index);
            return true;
        }
        if extension.popup.is_none() && extension.side_panel.is_some() {
            return self.toggle_side_panel(index);
        }
        if extension.popup.is_some() {
            self.open_extension_popup(index);
            return true;
        }
        let page = extension.options.clone();
        if page.is_none() {
            return false;
        }
        self.open_extension_page(index, page);
        true
    }

    /// The pop-up of the extension, in its bubble; in a tab when no bubble
    /// can open now.
    fn open_extension_popup(&mut self, index: usize) {
        if !self.open_popup_bubble(index) {
            let popup = self.extensions.registry.extensions.get(index).and_then(|e| e.popup.clone());
            self.open_extension_page(index, popup);
        }
    }

    /// `action.openPopup()` of the extension with this engine id. A call
    /// while its pop-up is open changes nothing: it is not the second
    /// click, which closes.
    fn open_popup_asked(&mut self, engine_id: &str) {
        let found = self
            .extensions
            .registry
            .extensions
            .iter()
            .position(|e| e.enabled && e.popup.is_some() && e.engine_id.as_deref() == Some(engine_id));
        if let Some(index) = found.filter(|index| !crate::bubble::second_click(*index)) {
            self.open_popup_bubble(index);
        }
    }

    // ---------- keyboard shortcuts ----------

    /// The commands of the enabled extensions that the engine has loaded,
    /// as their manifests declare them, in the order of the list.
    fn declared_commands(&self) -> Vec<crate::extension_commands::Declared> {
        let mut declared = Vec::new();
        for extension in self.extensions.registry.extensions.iter().filter(|e| e.enabled) {
            let (Some(id), Some(commands)) = (&extension.engine_id, &extension.commands) else { continue };
            for command in commands {
                declared.push(crate::extension_commands::Declared {
                    extension: id.clone(),
                    extension_name: extension.name.clone(),
                    name: command.name.clone(),
                    description: command.description.clone(),
                    suggested: command.suggested.clone(),
                });
            }
        }
        declared
    }

    /// Makes the table of the extensions' shortcuts again, after anything
    /// that can change it: the list of extensions, what a manifest says, the
    /// choices of the person, and the chords of Nea (which win). It also
    /// tells Settings, and writes what `commands.getAll()` answers
    /// (`nea-commands.json`) into the folder of each store extension.
    pub(super) fn rebuild_extension_shortcuts(&mut self) {
        use crate::extension_commands::{self as commands, InForce};
        let declared = self.declared_commands();
        let in_force = commands::resolve(&declared, &self.settings.extension_shortcuts, &self.settings.shortcuts);
        let mut slots = Vec::new();
        let mut chords = Vec::new();
        for (command, force) in declared.iter().zip(&in_force) {
            if let Some(chord) = force.chord {
                chords.push((chord, slots.len() as u16));
                slots.push((command.extension.clone(), command.name.clone()));
            }
        }
        self.extensions.commands = slots;
        self.shortcuts.set_extensions(chords);
        for extension in self.extensions.registry.extensions.iter().filter(|e| e.enabled && !e.unpacked()) {
            let mine: Vec<(&commands::Declared, &InForce)> = declared
                .iter()
                .zip(&in_force)
                .filter(|(d, _)| extension.engine_id.as_deref() == Some(d.extension.as_str()))
                .collect();
            let text = (!mine.is_empty()).then(|| {
                let (named, forced): (Vec<_>, Vec<_>) = mine.iter().copied().unzip();
                commands::file_text(&named, &forced)
            });
            commands::write_file(Path::new(&extension.path), text.as_deref());
        }
        settings_window::set_extension_commands(declared);
    }

    /// A key of an extension command was pressed. What a click on the
    /// button of the extension does, for the three `_execute_*` commands;
    /// any other command is `commands.onCommand(name, tab)` in the
    /// extension, which `nea-action.html` delivers to its worker.
    pub(super) fn run_extension_command(&mut self, slot: u16) {
        let Some((id, name)) = self.extensions.commands.get(usize::from(slot)).cloned() else { return };
        let Some(index) = self.extensions.registry.find_engine(&id) else { return };
        let extension = &self.extensions.registry.extensions[index];
        if self.extensions.engine_on != Some(true) || !extension.enabled {
            return;
        }
        crate::diag::trace(|| format!("extension {id} command {name}"));
        if crate::extension_commands::is_action(&name) {
            // As the button: nothing when the extension turned it off.
            if !self.extension_button_off(extension) {
                self.open_extension(index);
            }
            return;
        }
        if !self.open_action_page(index, Some(&name)) {
            // An unpacked extension has no script of Nea to receive it.
            let error = crate::extension_errors::Reported {
                kind: crate::extension_errors::Kind::Api,
                text: "commands.onCommand: Nea cannot deliver a shortcut to an unpacked extension (it has no script of Nea)"
                    .to_string(),
                file: None,
                line: None,
                worker: true,
                count: 1,
            };
            self.extensions.errors.add(&id, error, unix_now());
            self.sync_settings_extensions();
        }
    }

    /// The puzzle button's menu: every extension with what can be done with
    /// it, then installing and Settings. With no extension: a short menu
    /// that tells how to get one.
    pub(super) fn extensions_menu(&mut self) {
        let store_here = self
            .tabs
            .active_tab()
            .and_then(|t| webstore::extension_id_from_link(&t.url))
            .filter(|id| self.extensions.registry.find_store(id).is_none());
        let engine_on = self.extensions.engine_on == Some(true);
        let shown_tab = self.shown_engine_tab();
        let mut menu = Menu::new();
        if let Some(notice) = &self.extensions.notice {
            let mut short: String = notice.chars().take(90).collect();
            if short.len() < notice.len() {
                short.push('…');
            }
            menu.note(&short);
            menu.separator();
        }
        if self.extensions.registry.extensions.is_empty() {
            append_empty_lines(&mut menu, &empty_menu_lines(store_here.is_some()));
        }
        // The extensions first, each one opened by a click as from its
        // button in Chrome; what can be done with them is under "Manage".
        for (i, extension) in self.extensions.registry.extensions.iter().enumerate() {
            let usable = engine_on && extension.enabled && extension.engine_id.is_some();
            let opens = extensions::button_without_popup(extension)
                || extension.popup.is_some()
                || extension.side_panel.is_some()
                || extension.options.is_some();
            let title =
                if extension.enabled { extension.name.clone() } else { format!("{} (disabled)", extension.name) };
            // The row shows what the button shows: the icon, the badge,
            // and a button that the extension turned off.
            let mark = self.extension_mark(extension, shown_tab);
            let rgb = |c: [u8; 4]| crate::design::Rgb(c[0], c[1], c[2]);
            menu.item(MENU_BASE + i * MENU_STRIDE + ITEM_PRIMARY, &title)
                .enabled(usable && opens && mark.enabled)
                .icon(mark.icon, !extension.enabled || !mark.enabled)
                .badge(if usable { &mark.badge } else { "" }, rgb(mark.badge_color), rgb(mark.text_color));
        }
        let with_panel = self.side_panel_extensions();
        let open_panel = self.side_panel.wanted_extension();
        let panel_label = |open: bool| if open { "Close side panel" } else { "Open side panel" };
        if let [only] = with_panel[..] {
            let extension = &self.extensions.registry.extensions[only];
            menu.separator();
            let open = extension.engine_id.as_deref() == open_panel;
            menu.item(MENU_BASE + only * MENU_STRIDE + ITEM_SIDE_PANEL, panel_label(open));
        } else if !with_panel.is_empty() {
            menu.separator();
            let mut sub = Menu::new();
            for &i in &with_panel {
                let extension = &self.extensions.registry.extensions[i];
                let open = extension.engine_id.as_deref() == open_panel;
                sub.check(MENU_BASE + i * MENU_STRIDE + ITEM_SIDE_PANEL, &extension.name, open);
            }
            menu.submenu("Open side panel", sub);
        }
        let mut manage = Menu::new();
        for (i, extension) in self.extensions.registry.extensions.iter().enumerate() {
            let mut sub = Menu::new();
            let base = MENU_BASE + i * MENU_STRIDE;
            let usable = engine_on && extension.enabled && extension.engine_id.is_some();
            let button = extensions::button_without_popup(extension);
            if button {
                sub.item(base + ITEM_BUTTON, "Open").enabled(usable);
            }
            let pages = [(ITEM_POPUP, &extension.popup, "Open pop-up"), (ITEM_OPTIONS, &extension.options, "Options")];
            for (item, page, label) in pages {
                if page.is_some() {
                    sub.item(base + item, label).enabled(usable);
                }
            }
            let has_panel = with_panel.contains(&i);
            if has_panel {
                let open = extension.engine_id.as_deref() == open_panel;
                sub.item(base + ITEM_SIDE_PANEL, panel_label(open)).enabled(usable);
            }
            if button || has_panel || pages.iter().any(|(_, p, _)| p.is_some()) {
                sub.separator();
            }
            sub.check(base + ITEM_ENABLED, "Enabled", extension.enabled);
            sub.check(base + ITEM_PINNED, "Pin next to the button", extension.pinned);
            if extension.unpacked() {
                sub.item(base + ITEM_RELOAD, "Reload from folder");
            }
            sub.item(base + ITEM_REMOVE, "Remove…");
            sub.separator();
            sub.note(&format!("Version {} · {}", extension.version, source_label(extension)));
            let title =
                if extension.enabled { extension.name.clone() } else { format!("{} (disabled)", extension.name) };
            manage.submenu(&title, sub);
        }
        if !self.extensions.registry.extensions.is_empty() {
            menu.separator();
            menu.submenu("Manage extensions", manage);
            if store_here.is_some() {
                menu.item(MENU_INSTALL_HERE, "Install extension from this page");
            }
            menu.item(MENU_LOAD_UNPACKED, "Load unpacked extension…");
            menu.item(MENU_SETTINGS, "Extensions in Settings…");
            menu.separator();
            menu.note(if self.restart_needed() {
                "Restart Nea to apply the extension changes"
            } else {
                "Each enabled extension adds processes and memory"
            });
        }

        // Under the button, its right edge on the button's; beside the
        // button and up from it when the tabs are at the side.
        let button = self.layout.extensions;
        let (mut point, h, v) = if self.layout.gear_at_foot() {
            (POINT { x: button.right, y: button.top }, HAlign::Left, VAlign::Bottom)
        } else {
            (POINT { x: button.right, y: button.bottom }, HAlign::Right, VAlign::Top)
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut point);
        }
        let chosen = self.show_menu_at(menu, Anchor::aligned(point.x, point.y, h, v));
        match chosen {
            0 => {}
            MENU_INSTALL_HERE => {
                if let Some(id) = store_here {
                    self.install_from_store(&id, None);
                }
            }
            MENU_LOAD_UNPACKED => post_action(self.hwnd, ACTION_LOAD_UNPACKED, 0),
            MENU_WEB_STORE => {
                let at = self.tabs.after_active();
                self.open_tab(WEB_STORE_URL, at);
            }
            MENU_SETTINGS => self.open_settings(),
            id if id >= MENU_BASE => {
                let (index, item) = ((id - MENU_BASE) / MENU_STRIDE, (id - MENU_BASE) % MENU_STRIDE);
                let Some(extension) = self.extensions.registry.extensions.get(index) else { return };
                match item {
                    ITEM_PRIMARY => {
                        self.open_extension(index);
                    }
                    ITEM_BUTTON => self.click_extension_button(index),
                    ITEM_POPUP => self.open_extension_popup(index),
                    ITEM_OPTIONS => self.open_extension_page(index, extension.options.clone()),
                    ITEM_SIDE_PANEL => {
                        self.toggle_side_panel(index);
                    }
                    ITEM_ENABLED => self.toggle_extension(index),
                    ITEM_PINNED => self.toggle_pin(index),
                    ITEM_RELOAD => self.reload_extension(index),
                    ITEM_REMOVE => post_action(self.hwnd, ACTION_REMOVE, index),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // ---------- Settings ----------

    /// Wires the Extensiones section of an open settings window.
    pub(super) fn attach_settings_extensions(&mut self) {
        settings_window::set_extension_handler(on_settings_command);
        self.sync_settings_extensions();
    }

    fn sync_settings_extensions(&self) {
        let rows: Vec<String> = self
            .extensions
            .registry
            .extensions
            .iter()
            .map(|e| {
                // After the tab: the quieter text at the row's right end.
                let mut parts = vec![if e.enabled { "On" } else { "Off" }.to_string()];
                if e.pinned {
                    parts.push("Pinned".to_string());
                }
                let errors = self.extensions.errors.count(errors_key(e));
                if errors > 0 {
                    parts.push(settings_window::errors_button_text(errors));
                }
                parts.push(source_label(e).to_string());
                if !e.version.is_empty() {
                    parts.push(e.version.clone());
                }
                format!("{}\t{}", e.name.replace('\t', " "), parts.join(" · "))
            })
            .collect();
        let offset = super::panel_ui::local_offset();
        let errors = self
            .extensions
            .registry
            .extensions
            .iter()
            .map(|e| {
                let entries = self.extensions.errors.of(errors_key(e));
                settings_window::ExtensionErrors {
                    name: e.name.clone(),
                    enabled: e.enabled,
                    pinned: e.pinned,
                    lines: entries.iter().rev().map(|entry| crate::extension_errors::line(entry, offset)).collect(),
                    details: entries.iter().rev().map(|entry| crate::extension_errors::detail(entry, offset)).collect(),
                }
            })
            .collect();
        let enabled = self.extensions.registry.extensions.iter().filter(|e| e.enabled).count();
        let note = if self.restart_needed() {
            "Restart Nea to apply the changes. The engine sets extension support when it starts.".to_string()
        } else if enabled == 0 {
            "With no enabled extensions, the engine starts without extension support and uses no memory for it."
                .to_string()
        } else {
            format!("{enabled} enabled. Each one adds its own processes and memory (about 20-40 MB).")
        };
        settings_window::set_extensions(&rows, &note, errors);
    }

    fn settings_extension_command(&mut self, command: ExtensionCommand, index: Option<usize>) {
        let Some(index) = index.filter(|i| *i < self.extensions.registry.extensions.len()) else { return };
        match command {
            ExtensionCommand::Toggle => self.toggle_extension(index),
            ExtensionCommand::Pin => self.toggle_pin(index),
            ExtensionCommand::Reload => self.reload_extension(index),
            ExtensionCommand::ClearErrors => {
                let key = errors_key(&self.extensions.registry.extensions[index]).to_string();
                self.extensions.errors.clear(&key);
                self.sync_settings_extensions();
            }
            ExtensionCommand::CopyErrors => {
                let extension = &self.extensions.registry.extensions[index];
                let entries = self.extensions.errors.of(errors_key(extension));
                let offset = super::panel_ui::local_offset();
                let text = crate::extension_errors::copy_text(&extension.name, &extension.version, entries, offset);
                super::set_clipboard(self.hwnd, &text);
            }
            ExtensionCommand::Remove | ExtensionCommand::LoadUnpacked => {}
        }
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../../tests/unit/app/extensions_ui.rs"]
#[rustfmt::skip]
mod tests;
