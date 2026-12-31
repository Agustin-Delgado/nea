#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action_look;
mod anim;
mod app;
mod app_icon;
mod autofill;
mod bench;
mod bookmark_bar;
mod bookmarks;
mod bubble;
mod capture;
mod context_menu;
mod corners;
mod cover;
mod crx;
mod curtain;
mod default_browser;
mod design;
mod diag;
mod dock;
mod download_watch;
mod downloads;
mod edit_keys;
mod engine_exit;
mod extension_commands;
mod extension_errors;
mod extension_host;
mod extension_shim;
mod extensions;
mod fade;
mod favicon;
mod frame;
mod gfx;
mod gpu_ids;
mod hello;
mod history;
mod hovercard;
mod http;
mod image;
mod inject;
mod installer;
mod journal;
mod legacy;
mod link_click;
mod list_scroll;
mod lock_screen;
mod look;
mod memory;
mod menu;
mod msg_param;
mod notifications;
mod notify_watch;
mod omnibar;
mod omnibox;
mod pacer;
mod panels;
mod picker_view;
mod pip;
mod popup_window;
mod profile_delete;
mod profile_launch;
mod profile_lock;
mod profile_picker;
mod profiles;
mod reader;
mod select;
mod session;
mod settings;
mod settings_window;
mod shield;
mod shortcuts;
mod side_panel;
mod space_card;
mod spaces;
mod split;
mod spots;
mod sqlite;
mod storage;
mod stray_engine;
mod system_dll;
mod tab_groups;
mod tabbar;
mod tabs;
mod text_focus;
mod tooltip;
mod unzip;
mod update_sign;
mod updater;
mod vault;
mod vault_bar;
mod vault_crypto;
mod vault_import;
mod vault_watch;
mod vault_worker;
mod web;
mod web_auth;
mod webstore;
mod widgets;
mod window_launch;

// Shared by the tests that use the real Credential Manager.
#[cfg(all(test, nea_tests))]
#[path = "../tests/support/credentials.rs"]
#[rustfmt::skip]
mod test_credentials;

// Input generators for the fuzz loops.
#[cfg(all(test, nea_tests))]
#[path = "../tests/support/fuzz.rs"]
#[rustfmt::skip]
mod test_fuzz;

// Fuzz loops over every parser of outside data.
#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/fuzz.rs"]
#[rustfmt::skip]
mod fuzz_tests;

use windows::Win32::{
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        Threading::{GetCurrentProcess, TerminateProcess},
    },
    UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
};

fn main() -> windows::core::Result<()> {
    // "Restart to update": the instance that started this one closes first.
    updater::wait_for_previous();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        // The manifest already asks for this; the call covers a build without it.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if let Some(code) = installer::run_from_args() {
        std::process::exit(code);
    }
    // Before any file is read: what the former name left behind moves over.
    legacy::migrate();
    if let Some(code) = installer::move_legacy_install() {
        std::process::exit(code);
    }
    let mut launch = window_launch::from_args(std::env::args_os().skip(1));
    // Then the profile: its folders and passwords, before anything is read.
    // The move above only ever looks at profile 0's.
    let registry = profile_launch::load();
    let facts = profiles::StartFacts {
        named: profile_launch::named(std::env::args_os().skip(1), &registry),
        choose: std::env::args_os().skip(1).any(|a| a == profiles::ARG_CHOOSE),
        new_window: launch.new_window,
        link: default_browser::link_from_args(std::env::args_os().skip(1)).is_some(),
        restart: std::env::var_os(updater::WAIT_VAR).is_some(),
    };
    let several = registry.shown();
    let start = profiles::start(facts, &registry, || profile_launch::last_used(&registry));
    let asks = start == profiles::Start::Choose;
    let profile = match start {
        profiles::Start::Open(id) => id,
        profiles::Start::Choose => {
            // The new version asks, so nobody chooses twice.
            if updater::apply_pending() {
                return Ok(());
            }
            match profile_picker::run(registry) {
                Some(id) => id,
                None => return Ok(()),
            }
        }
    };
    profile_launch::apply(profile, several || asks);
    if launch.new_window {
        window_launch::set_startup(launch);
    } else {
        // A link from another app: to this profile's open window, if there is one.
        if let Some(link) = default_browser::link_from_args(std::env::args_os().skip(1))
            && default_browser::hand_over(link, profile_launch::current())
        {
            return Ok(());
        }
        // Opening Nea a second time while a primary window for this profile is
        // already running starts a clean window instead of duplicating all tabs
        // from session.json.
        if profile_launch::find_primary_window(profile_launch::current()).is_some() {
            launch.new_window = true;
            window_launch::set_startup(launch);
        }
    }
    installer::refresh_browser_entry();
    // A verified update was waiting: the new executable is already running.
    if !asks && updater::apply_pending() {
        return Ok(());
    }
    diag::install(&storage::data_dir());
    journal::install(&storage::data_dir());
    app::run()?;
    profile_launch::note_last();
    profile_delete::wait();
    // The window closed and saved the session: the update goes in, and the
    // new version starts.
    // It looks after the engine of this one (`engine_exit::clear_way`).
    if updater::restart_requested() {
        updater::restart_into_update();
    } else if !profile_launch::other_window(profile_launch::current(), Default::default()) {
        engine_exit::finish(journal::engine());
    }
    end()
}

/// Ends the process at once: everything is saved, the pages are closed.
/// The usual way out runs the detach code of the engine's library. That one
/// waits for its watch on the browser process, on a thread that Windows has
/// already ended, when that process is still there: after the profile picker
/// the process stayed for ever, with no window. With the engine gone
/// (`engine_exit::finish`) it does not, but the engine can stay longer than
/// this process: another window uses it, or the limit passed.
fn end() -> ! {
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}
