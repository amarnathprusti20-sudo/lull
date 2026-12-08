#![windows_subsystem = "windows"]

//! Lull: Milestone 0. One native window hosting one WebView2 tab.

mod engine;

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

const START_URL: &str = "https://www.google.com/";

thread_local! {
    static TAB: RefCell<Option<engine::Tab>> = const { RefCell::new(None) };
}

fn main() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hwnd = create_main_window()?;

    let env = engine::Engine::new()?;
    let tab = env.create_tab(hwnd)?;
    tab.fit_to(hwnd)?;
    tab.navigate(START_URL)?;
    TAB.with(|t| *t.borrow_mut() = Some(tab));

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    TAB.with(|t| t.borrow_mut().take());
    Ok(())
}

fn create_main_window() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LullMainWindow"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);

        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("LullMainWindow"),
            w!("Lull"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            800,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            TAB.with(|t| {
                if let Ok(t) = t.try_borrow() {
                    if let Some(tab) = t.as_ref() {
                        let _ = tab.fit_to(hwnd);
                    }
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
