//! Floating video: a small window above every other, Lull's own, that a
//! playing video's page is moved into when you leave its tab. The page is
//! the same page: only everything but the video is made invisible, and the
//! web view changes windows, so the video never stops. After Search's
//! Float.swift (MIT, see LICENSE-Search).
//!
//! Drag it anywhere to move it, pull an edge to size it, double-click to go
//! back to the tab, right-click for play, pause, skip and close.

use windows::{
    core::{w, Interface, Result},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionTarget, IDCompositionVisual2},
            Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::*,
        },
    },
};

use crate::events::{self, AppEvent};

/// What the window was asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloatAct {
    /// Back to the tab it came from.
    Return,
    Toggle,
    Skip(i32),
    Close,
    /// It was moved or sized: the page goes with it.
    Resized,
}

pub struct Floater {
    pub hwnd: HWND,
    pub tab: crate::engine::ViewId,
    device: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    pub visual: IDCompositionVisual2,
}

const MENU_TOGGLE: usize = 1;
const MENU_BACK10: usize = 2;
const MENU_FWD10: usize = 3;
const MENU_RETURN: usize = 4;
const MENU_CLOSE: usize = 5;

impl Floater {
    /// A window for a video `aspect` wide to its height, in the bottom
    /// right corner of the screen `owner` is on, 12 pixels in.
    pub fn open(owner: HWND, tab: crate::engine::ViewId, aspect: f64) -> Result<Floater> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: w!("LullFloat"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                style: CS_DBLCLKS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi);
            let work = mi.rcWork;
            let s = GetDpiForWindow(owner).max(96) as f64 / 96.0;
            let aspect = if aspect.is_finite() && aspect > 0.2 && aspect < 5.0 { aspect } else { 16.0 / 9.0 };
            let w = (400.0 * s).round() as i32;
            let h = (400.0 * s / aspect).round() as i32;
            let m = (12.0 * s).round() as i32;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                w!("LullFloat"),
                w!("Video"),
                WS_POPUP | WS_THICKFRAME,
                work.right - w - m,
                work.bottom - h - m,
                w,
                h,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            crate::window::set_dark(hwnd, "dark");
            let device: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let visual: IDCompositionVisual2 = device.CreateVisual()?;
            target.SetRoot(&visual)?;
            device.Commit()?;
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            // On screen without taking the keys from where you went.
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(Floater { hwnd, tab, device, _target: target, visual })
        }
    }

    pub fn commit(&self) {
        unsafe {
            let _ = self.device.Commit();
        }
    }

    /// The window's inside, in pixels.
    pub fn size(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right - r.left, r.bottom - r.top)
    }

    pub fn close(self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Drop for Floater {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
        let _ = self.visual.as_raw();
    }
}

fn act(a: FloatAct) {
    events::post(AppEvent::Float(a));
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // No caption or border drawn: the whole window is the video.
            WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
            WM_NCHITTEST => {
                let p = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let e = (6 * GetDpiForWindow(hwnd).max(96) / 96) as i32;
                let (l, t, rr, b) = (p.x < r.left + e, p.y < r.top + e, p.x >= r.right - e, p.y >= r.bottom - e);
                LRESULT(match (l, t, rr, b) {
                    (true, true, _, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, _, true, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTTOP,
                    (_, _, true, _) => HTRIGHT,
                    (.., true) => HTBOTTOM,
                    // Anywhere else moves it.
                    _ => HTCAPTION,
                } as isize)
            }
            WM_NCLBUTTONDBLCLK => {
                act(FloatAct::Return);
                LRESULT(0)
            }
            WM_NCRBUTTONUP | WM_CONTEXTMENU => {
                let menu = CreatePopupMenu().unwrap_or_default();
                let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE, w!("Play or Pause"));
                let _ = AppendMenuW(menu, MF_STRING, MENU_BACK10, w!("Back 10 Seconds"));
                let _ = AppendMenuW(menu, MF_STRING, MENU_FWD10, w!("Forward 10 Seconds"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(menu, MF_STRING, MENU_RETURN, w!("Back to Tab"));
                let _ = AppendMenuW(menu, MF_STRING, MENU_CLOSE, w!("Close"));
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetForegroundWindow(hwnd);
                let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, Some(0), hwnd, None);
                let _ = DestroyMenu(menu);
                match chosen.0 as usize {
                    MENU_TOGGLE => act(FloatAct::Toggle),
                    MENU_BACK10 => act(FloatAct::Skip(-10)),
                    MENU_FWD10 => act(FloatAct::Skip(10)),
                    MENU_RETURN => act(FloatAct::Return),
                    MENU_CLOSE => act(FloatAct::Close),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                match wparam.0 as u16 {
                    0x20 => act(FloatAct::Toggle),
                    0x25 => act(FloatAct::Skip(-10)),
                    0x27 => act(FloatAct::Skip(10)),
                    0x1B => act(FloatAct::Close),
                    0x0D => act(FloatAct::Return),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_SIZE => {
                act(FloatAct::Resized);
                LRESULT(0)
            }
            WM_CLOSE => {
                act(FloatAct::Close);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
