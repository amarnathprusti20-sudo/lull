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

    let hwnd = window::create()?;
    events::set_window(hwnd);
    let app = app::App::new(hwnd)?;
    window::set_dark(hwnd, &app.prefs.look);
    window::start(app);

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
