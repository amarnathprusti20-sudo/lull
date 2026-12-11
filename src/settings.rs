//! The Settings window: a small separate window (like Search's) with Lull's
//! settings page in a windowed web view from the same environment.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

use crate::engine::View;

pub struct SettingsWindow {
    pub hwnd: HWND,
    view: Option<View>,
}

impl SettingsWindow {
    pub fn open(owner: HWND) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(crate::window::settings_proc),
                hInstance: instance.into(),
                lpszClassName: w!("LullSettings"),
            hIcon: crate::window::app_icon(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);
            let s = GetDpiForWindow(owner).max(96) as i32;
            let (cw, ch) = (720 * s / 96, 640 * s / 96);
            let mut r = RECT::default();
            let _ = GetWindowRect(owner, &mut r);
            let x = r.left + ((r.right - r.left) - cw) / 2;
            let y = r.top + ((r.bottom - r.top) - ch) / 2;
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("LullSettings"),
                w!("Lull Settings"),
                WS_OVERLAPPEDWINDOW,
                x.max(0),
                y.max(0),
                cw,
                ch,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            crate::window::set_dark(hwnd, &crate::prefs::Prefs::load().look);
            // Apply the frame change (WM_NCCALCSIZE drops the caption).
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            let _ = ShowWindow(hwnd, SW_SHOW);
            Ok(Self { hwnd, view: None })
        }
    }

    pub fn attach(&mut self, view: View, url: &str) {
        let _ = view.set_visible(true);
        let _ = view.navigate(url);
        let _ = view.focus();
        self.view = Some(view);
        self.fit();
    }

    pub fn fit(&self) {
        if let Some(v) = &self.view {
            let mut r = RECT::default();
            let zoomed = unsafe { IsZoomed(self.hwnd).as_bool() };
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut r);
            }
            // The top edge stays the window's, for resizing.
            if !zoomed {
                r.top = crate::window::frame(self.hwnd).1;
            }
            let _ = v.set_bounds(r);
            let _ = v.post_json(&format!(r#"{{"t":"win","max":{zoomed}}}"#));
        }
    }

    /// A click on one of the title band's doors.
    pub fn door(&self, which: &str) {
        unsafe {
            match which {
                "min" => {
                    let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                }
                "max" => {
                    let zoomed = IsZoomed(self.hwnd).as_bool();
                    let _ = ShowWindow(self.hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
                }
                "close" => {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ => {}
            }
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn post(&self, json: &str) {
        if let Some(v) = &self.view {
            let _ = v.post_json(json);
        }
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn focus(&self) {
        if let Some(v) = &self.view {
            let _ = v.focus();
        }
    }

    pub fn close(mut self) {
        self.view = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
