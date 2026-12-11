//! Small windows for sized website pop-ups (a "Sign in with…" box, a
//! checkout), after the original's "Open sized pop-ups in small windows":
//! the page under a thin band showing its site, with Lull's own doors.
//! The band is a small Lull page; the site's page is a windowed web view.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::{HSTRING, Result, w},
};

use crate::engine::{NewWindowRequest, View, ViewId};

/// The band's height, in CSS px (DIPs).
const BAND: i32 = 36;

pub struct Popup {
    pub hwnd: HWND,
    pub page_id: ViewId,
    pub band_id: ViewId,
    pub page: Option<View>,
    pub band: Option<View>,
    /// Held until the page's view exists, then handed it.
    pub request: Option<NewWindowRequest>,
    pub url: String,
    pub title: String,
    /// Opened from a private tab: its private store, and nothing kept.
    pub private: Option<u32>,
}

impl Popup {
    /// A window sized for a page of `size` (DIPs; 480 by 600 when the page
    /// gave none), centred on the screen the main window is on.
    pub fn open(owner: HWND, size: Option<(u32, u32)>, page_id: ViewId, band_id: ViewId, request: Option<NewWindowRequest>, start: &str) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(crate::window::popup_proc),
                hInstance: instance.into(),
                lpszClassName: w!("LullPopup"),
            hIcon: crate::window::app_icon(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);

            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi);
            let work = mi.rcWork;
            let s = GetDpiForWindow(owner).max(96) as i32;
            let (pw, ph) = size.map(|(w, h)| (w as i32, h as i32)).unwrap_or((480, 600));
            let ww = (pw.max(200) * s / 96).min(work.right - work.left);
            let wh = ((ph.max(150) + BAND) * s / 96).min(work.bottom - work.top);
            let x = work.left + ((work.right - work.left) - ww) / 2;
            let y = work.top + ((work.bottom - work.top) - wh) / 2;

            let url = request.as_ref().map(|r| r.uri.clone()).unwrap_or_else(|| start.to_string());
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("LullPopup"),
                &HSTRING::from(host_of(&url)),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                ww,
                wh,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            crate::window::set_dark(hwnd, &crate::prefs::Prefs::load().look);
            // Apply the frame change (WM_NCCALCSIZE drops the caption).
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            let _ = ShowWindow(hwnd, SW_SHOW);
            Ok(Self {
                hwnd,
                page_id,
                band_id,
                page: None,
                band: None,
                request,
                url,
                title: String::new(),
                private: None,
            })
        }
    }

    /// The band across the top, the page under it; the top edge left to the
    /// window for resizing.
    pub fn fit(&self) {
        let mut r = RECT::default();
        let zoomed = unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
            IsZoomed(self.hwnd).as_bool()
        };
        let s = unsafe { GetDpiForWindow(self.hwnd).max(96) } as i32;
        let top = if zoomed { 0 } else { crate::window::frame(self.hwnd).1 };
        let split = BAND * s / 96;
        if let Some(b) = &self.band {
            let _ = b.set_bounds(RECT { left: 0, top, right: r.right, bottom: split });
        }
        if let Some(p) = &self.page {
            let _ = p.set_bounds(RECT { left: 0, top: split, right: r.right, bottom: r.bottom });
        }
        self.push();
    }

    /// Tell the band what to show.
    pub fn push(&self) {
        let Some(b) = &self.band else { return };
        let zoomed = unsafe { IsZoomed(self.hwnd).as_bool() };
        // A page the opener writes itself (about:blank) is neither.
        let secure = if self.url.is_empty() || self.url.starts_with("about:") {
            serde_json::Value::Null
        } else {
            serde_json::Value::Bool(self.url.starts_with("https://"))
        };
        let msg = serde_json::json!({
            "t": "page", "host": host_of(&self.url), "secure": secure,
            "title": self.title, "max": zoomed,
        });
        let _ = b.post_json(&msg.to_string());
        unsafe {
            let caption = if self.title.is_empty() { host_of(&self.url) } else { self.title.clone() };
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(caption));
        }
    }

    pub fn focus(&self) {
        if let Some(p) = &self.page {
            let _ = p.focus();
        }
    }

    /// A click on one of the band's doors.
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

    pub fn close(mut self) {
        self.page = None;
        self.band = None;
        self.request = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The site, as the band shows it: its host without "www.".
fn host_of(url: &str) -> String {
    let host = crate::address::parts(url).map(|p| p.host).unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}
