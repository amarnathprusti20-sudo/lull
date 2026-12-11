#![windows_subsystem = "windows"]

//! Lull: a small, quiet, low-RAM browser for Windows. See PLAN.md.

/// Debug builds only: append a line to %LOCALAPPDATA%\Lull\debug.log.
macro_rules! dlog {
    ($($t:tt)*) => {
        if cfg!(debug_assertions) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::store::file("debug.log")) {
                let _ = writeln!(f, $($t)*);
            }
        }
    };
}

mod address;
mod app;
mod clip;
mod curtain;
mod engine;
mod events;
mod history;
mod memory;
mod popup;
mod prefs;
mod session;
mod settings;
mod shield;
mod shortcuts;
mod store;
mod floater;
mod bookmarks;
mod pins;
mod vault;
mod updater;
mod extensions;
mod sync;
mod hello;
mod crypt;
mod import;
mod profiles;
mod routes;
mod spaces;
mod split;
mod switcher;
mod ui_files;
mod window;

use windows::{
    Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SW_SHOW, ShowWindow, TranslateMessage, IsWindowVisible},
        },
    },
    core::Result,
};

fn main() -> Result<()> {
    if cfg!(debug_assertions) {
        std::panic::set_hook(Box::new(|info| dlog!("PANIC: {info}")));
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Addresses from Windows (Lull as the default browser, a link from
    // another app): to the Lull already open, if there is one.
    let links: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect();
    let quiet = cfg!(debug_assertions) && std::env::var_os("LULL_QUIET").is_some();
    if !quiet && window::hand_to_running(&links) {
        return Ok(());
    }
    // A finished update waiting from last time takes its place first.
    updater::settle();

    let hwnd = window::create()?;
    events::set_window(hwnd);
    let mut app = app::App::new(hwnd)?;
    window::set_dark(hwnd, &app.prefs.look);
    if !links.is_empty() {
        app.open_external(&links);
    }
    window::start(app);
    unsafe {
        // The first look for an update a minute after start, then hourly.
        let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), window::TIMER_UPDATE, 60_000, None);
    }

    unsafe {
        if cfg!(debug_assertions) && std::env::var_os("LULL_QUIET").is_some() {
            // Test runs: shown without taking the foreground, on another
            // monitor when there is one, and beneath every other window.
            window::show_quietly(hwnd);
        } else if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
