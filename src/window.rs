//! The main window: no Windows title bar (Lull's UI draws the band and the
//! minimise/maximise/close buttons), mouse input forwarded to whichever view
//! is under the pointer, and the Settings window's messages.

use std::cell::{Cell, RefCell};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmSetWindowAttribute,
            Gdi::{
                CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST,
                MONITORINFO, MonitorFromWindow, ScreenToClient,
            },
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        },
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, Result, w},
};

use crate::{
    app::{App, Target, UI_ID},
    engine::{Button, Mouse},
    events::{self, AppEvent, HOVER, WM_DRAIN},
    shortcuts::Command,
    store,
};

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static CAPTURE: Cell<Option<Target>> = const { Cell::new(None) };
    static LAST: Cell<Option<Target>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static NC_PRESSED: Cell<u32> = const { Cell::new(0) };
    static SAVED: RefCell<Option<(WINDOWPLACEMENT, i32)>> = const { RefCell::new(None) };
    static DARK: Cell<bool> = const { Cell::new(false) };
}

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const TIMER_SESSION: usize = 1;
const TIMER_HISTORY: usize = 2;
pub const TIMER_FOLD: usize = 3;
/// Every second while a video floats.
pub const TIMER_FLOAT: usize = 9;
/// Once, a moment after a page shows or loads: its picture.
pub const TIMER_PICTURE: usize = 10;
/// The next sync pass (Search: every half minute, and a moment after a change).
pub const TIMER_SYNC: usize = 11;
/// The next look for an update: a minute after start, then hourly.
pub const TIMER_UPDATE: usize = 12;
/// Once a minute: put tabs left alone long enough to sleep.
const TIMER_SLEEP: usize = 4;
#[cfg(not(debug_assertions))]
const SLEEP_TICK: u32 = 60_000;
/// Debug builds look every 5 seconds, for LULL_SLEEP_SECS.
#[cfg(debug_assertions)]
const SLEEP_TICK: u32 = 5_000;

/// Run `f` with the app, unless it is already in use (then nothing happens
/// and the event queue is drained later).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let r = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        a.as_mut().map(f)
    });
    if r.is_some() {
        events::kick();
    }
    r
}

#[derive(Serialize, Deserialize)]
struct Placement {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    max: bool,
}

/// Hands `links` to a Lull already running (WM_COPYDATA) and brings its
/// window forward. False when there is none.
pub fn hand_to_running(links: &[String]) -> bool {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    unsafe {
        let Ok(other) = FindWindowW(w!("LullMainWindow"), None) else { return false };
        if other.0.is_null() {
            return false;
        }
        let text: Vec<u16> = links.join("\n").encode_utf16().collect();
        let data = COPYDATASTRUCT { dwData: LULL_LINKS, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
        let _ = SendMessageW(other, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&data as *const _ as isize)));
        if IsIconic(other).as_bool() {
            let _ = ShowWindow(other, SW_RESTORE);
        }
        let _ = SetForegroundWindow(other);
        true
    }
}

/// WM_COPYDATA's mark for links handed over by another lull.exe.
const LULL_LINKS: usize = 0x4C554C4C;

/// Lull's icon, from lull.exe's own resources (build.rs): the windows'
/// title bars and the taskbar.
pub fn app_icon() -> HICON {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        LoadIconW(Some(instance.into()), windows::core::PCWSTR(1 as _)).unwrap_or_default()
    }
}

pub fn create() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(main_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LullMainWindow"),
            hIcon: crate::window::app_icon(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let saved: Option<Placement> = store::read_json(&store::file("window.json"));
        let (x, y, cw, ch) = match &saved {
            Some(p) if p.w > 200 && p.h > 200 => (p.x, p.y, p.w, p.h),
            _ => (CW_USEDEFAULT, CW_USEDEFAULT, 1280, 800),
        };
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("LullMainWindow"),
            w!("Lull"),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            cw,
            ch,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        // Apply the frame change (WM_NCCALCSIZE below drops the title bar).
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        if saved.map(|p| p.max).unwrap_or(false) {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        }
        Ok(hwnd)
    }
}

pub fn start(app: App) {
    dlog!("start");
    let hwnd = app.hwnd;
    APP.with(|a| *a.borrow_mut() = Some(app));
    unsafe {
        SetTimer(Some(hwnd), TIMER_SLEEP, SLEEP_TICK, None);
    }
    events::kick();
}

fn save_placement(hwnd: HWND) {
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            let r = wp.rcNormalPosition;
            store::write_json(
                &store::file("window.json"),
                &Placement { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, max: IsZoomed(hwnd).as_bool() },
            );
        }
    }
}

pub fn schedule_save(hwnd: HWND) {
    unsafe {
        SetTimer(Some(hwnd), TIMER_SESSION, 1200, None);
    }
}

pub fn schedule_history(hwnd: HWND) {
    unsafe {
        SetTimer(Some(hwnd), TIMER_HISTORY, 5000, None);
    }
}

fn system_dark() -> bool {
    let mut v = 1u32;
    let mut size = 4u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut size),
        );
    }
    v == 0
}

/// Dark window frame (shadow, border, Alt+Tab) to match the look.
pub fn set_dark(hwnd: HWND, look: &str) {
    let dark = look == "dark" || (look != "light" && system_dark());
    DARK.with(|d| d.set(dark));
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
    let on = BOOL::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE, (&on as *const BOOL).cast(), 4);
    }
}

/// A page asked for (or left) fullscreen: the window covers its monitor.
pub fn set_fullscreen(hwnd: HWND, on: bool) {
    unsafe {
        if on {
            if SAVED.with(|s| s.borrow().is_some()) {
                return;
            }
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut wp);
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            SAVED.with(|s| *s.borrow_mut() = Some((wp, style)));
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
            SetWindowLongW(hwnd, GWL_STYLE, (style & !(WS_OVERLAPPEDWINDOW.0 as i32)) | WS_POPUP.0 as i32);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        } else if let Some((wp, style)) = SAVED.with(|s| s.borrow_mut().take()) {
            SetWindowLongW(hwnd, GWL_STYLE, style);
            let _ = SetWindowPlacement(hwnd, &wp);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
        }
    }
}

pub(crate) fn frame(hwnd: HWND) -> (i32, i32) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad)
    }
}

fn lo(l: isize) -> i32 {
    (l & 0xFFFF) as i16 as i32
}
fn hi(l: isize) -> i32 {
    ((l >> 16) & 0xFFFF) as i16 as i32
}

fn target_id(t: Target) -> u64 {
    match t {
        Target::Ui => UI_ID,
        Target::Page(id) => id,
    }
}

fn send(app: &App, t: Target, m: Mouse, keys: u32, p: POINT) {
    if let Some(v) = app.view_of(t) {
        v.send_mouse(m, keys, app.local(t, p));
    }
}

/// Mouse input in the client area goes to the view under the pointer (or the
/// one that has the mouse captured).
fn mouse(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let keys = (wparam.0 & 0xFFFF) as u32;
    let xbtn = ((wparam.0 >> 16) & 0xFFFF) as u16;
    let mut p = POINT { x: lo(lparam.0), y: hi(lparam.0) };
    let ev = match msg {
        WM_MOUSEMOVE => Mouse::Move,
        WM_LBUTTONDOWN => Mouse::Down(Button::Left),
        WM_RBUTTONDOWN => Mouse::Down(Button::Right),
        WM_MBUTTONDOWN => Mouse::Down(Button::Middle),
        WM_XBUTTONDOWN => Mouse::Down(Button::X(xbtn)),
        WM_LBUTTONUP => Mouse::Up(Button::Left),
        WM_RBUTTONUP => Mouse::Up(Button::Right),
        WM_MBUTTONUP => Mouse::Up(Button::Middle),
        WM_XBUTTONUP => Mouse::Up(Button::X(xbtn)),
        WM_LBUTTONDBLCLK => Mouse::Double(Button::Left),
        WM_RBUTTONDBLCLK => Mouse::Double(Button::Right),
        WM_MBUTTONDBLCLK => Mouse::Double(Button::Middle),
        WM_XBUTTONDBLCLK => Mouse::Double(Button::X(xbtn)),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            let d = xbtn as i16;
            if msg == WM_MOUSEWHEEL { Mouse::Wheel(d) } else { Mouse::HWheel(d) }
        }
        _ => return,
    };

    if !TRACKING.with(|t| t.replace(true)) {
        let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    with_app(|app| {
        let target = CAPTURE.with(|c| c.get()).unwrap_or_else(|| app.target_at(p));
        if let Some(last) = LAST.with(|l| l.get()) {
            if last != target {
                send(app, last, Mouse::Leave, 0, p);
            }
        }
        LAST.with(|l| l.set(Some(target)));
        HOVER.with(|h| h.set(target_id(target)));

        match ev {
            Mouse::Down(b) => {
                if CAPTURE.with(|c| c.get()).is_none() {
                    unsafe {
                        SetCapture(hwnd);
                    }
                    CAPTURE.with(|c| c.set(Some(target)));
                }
                app.focus_target(target);
                if matches!((b, target), (Button::Middle, Target::Page(_))) {
                    app.last_middle = Some(std::time::Instant::now());
                }
                if matches!((b, target), (Button::Left | Button::Middle, Target::Page(_))) {
                    app.last_press = Some(std::time::Instant::now());
                    app.pressed_link = None;
                }
            }
            Mouse::Double(_) => app.focus_target(target),
            _ => {}
        }

        // Mouse buttons 4 and 5 are Back and Forward, wherever the pointer is.
        match ev {
            Mouse::Up(Button::X(n)) => app.command(if n == 1 { Command::Back } else { Command::Forward }),
            Mouse::Down(Button::X(_)) | Mouse::Double(Button::X(_)) => {}
            _ => send(app, target, ev, keys, p),
        }

        if let Mouse::Up(_) = ev {
            const BUTTONS: u32 = 0x0001 | 0x0002 | 0x0010 | 0x0020 | 0x0040;
            if keys & BUTTONS == 0 {
                CAPTURE.with(|c| c.set(None));
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
        }
        if let Some(c) = app.view_of(target).and_then(|v| v.cursor()) {
            unsafe {
                SetCursor(Some(c));
            }
        }
        app.settle();
    });
}

fn hit_test(hwnd: HWND, lparam: LPARAM, base: LRESULT) -> LRESULT {
    if base.0 as u32 != HTCLIENT {
        return base;
    }
    let mut p = POINT { x: lo(lparam.0), y: hi(lparam.0) };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    let (fx, fy) = frame(hwnd);
    let full = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.fullscreen))).unwrap_or(false);
    if !zoomed && !full && p.y < fy {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        return LRESULT(if p.x < fx * 2 {
            HTTOPLEFT
        } else if p.x >= rc.right - fx * 2 {
            HTTOPRIGHT
        } else {
            HTTOP
        } as isize);
    }
    let hit = APP.with(|a| {
        let a = a.try_borrow().ok()?;
        let app = a.as_ref()?;
        let r = &app.regions;
        if app.fullscreen {
            return Some(HTCLIENT);
        }
        if r.close.is_some_and(|c| c.contains(p)) {
            return Some(HTCLOSE);
        }
        if r.max.is_some_and(|c| c.contains(p)) {
            return Some(HTMAXBUTTON);
        }
        if r.min.is_some_and(|c| c.contains(p)) {
            return Some(HTMINBUTTON);
        }
        if !r.full
            && r.drag.iter().any(|d| d.contains(p))
            && !r.nodrag.iter().any(|d| d.contains(p))
            && app.target_at(p) == Target::Ui
        {
            return Some(HTCAPTION);
        }
        Some(HTCLIENT)
    });
    LRESULT(hit.unwrap_or(HTCLIENT) as isize)
}

/// Hover and press on the drawn caption buttons, which Windows reports as
/// non-client input, are passed to the UI page so it can show them.
fn nc_to_ui(hwnd: HWND, m: Mouse, lparam: LPARAM) {
    let mut p = POINT { x: lo(lparam.0), y: hi(lparam.0) };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    with_app(|app| {
        HOVER.with(|h| h.set(UI_ID));
        LAST.with(|l| l.set(Some(Target::Ui)));
        send(app, Target::Ui, m, 0, p);
    });
}

extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let top = params.rgrc[0].top;
                let full = SAVED.with(|s| s.borrow().is_some());
                let r = DefWindowProcW(hwnd, msg, wparam, lparam);
                if full {
                    return r;
                }
                params.rgrc[0].top = top + if IsZoomed(hwnd).as_bool() { frame(hwnd).1 } else { 0 };
                LRESULT(0)
            }
            WM_NCHITTEST => {
                let base = DefWindowProcW(hwnd, msg, wparam, lparam);
                hit_test(hwnd, lparam, base)
            }
            WM_NCMOUSEMOVE => {
                let ht = wparam.0 as u32;
                if matches!(ht, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) {
                    nc_to_ui(hwnd, Mouse::Move, lparam);
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_NCMOUSELEAVE => {
                with_app(|app| send(app, Target::Ui, Mouse::Leave, 0, POINT::default()));
                NC_PRESSED.with(|n| n.set(0));
                LRESULT(0)
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if matches!(wparam.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => {
                NC_PRESSED.with(|n| n.set(wparam.0 as u32));
                nc_to_ui(hwnd, Mouse::Down(Button::Left), lparam);
                LRESULT(0)
            }
            WM_NCLBUTTONUP if matches!(wparam.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => {
                nc_to_ui(hwnd, Mouse::Up(Button::Left), lparam);
                let pressed = NC_PRESSED.with(|n| n.replace(0));
                if pressed == wparam.0 as u32 {
                    match pressed {
                        HTMINBUTTON => {
                            let _ = ShowWindow(hwnd, SW_MINIMIZE);
                        }
                        HTMAXBUTTON => {
                            let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                        }
                        _ => {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_LBUTTONUP
            | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK
            | WM_XBUTTONDBLCLK | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                mouse(hwnd, msg, wparam, lparam);
                if matches!(msg, WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK) { LRESULT(1) } else { LRESULT(0) }
            }
            WM_MOUSELEAVE => {
                TRACKING.with(|t| t.set(false));
                if CAPTURE.with(|c| c.get()).is_none() {
                    if let Some(last) = LAST.with(|l| l.take()) {
                        with_app(|app| send(app, last, Mouse::Leave, 0, POINT::default()));
                    }
                    HOVER.with(|h| h.set(u64::MAX));
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                CAPTURE.with(|c| c.set(None));
                LRESULT(0)
            }
            WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
                let hover = HOVER.with(|h| h.get());
                let c = APP.with(|a| {
                    let a = a.try_borrow().ok()?;
                    let app = a.as_ref()?;
                    let t = if hover == UI_ID { Target::Ui } else { Target::Page(hover) };
                    app.view_of(t)?.cursor()
                });
                SetCursor(Some(c.unwrap_or_else(|| LoadCursorW(None, IDC_ARROW).unwrap_or_default())));
                LRESULT(1)
            }
            WM_SIZE => {
                if with_app(|app| {
                    app.layout();
                    app.settle();
                })
                .is_none()
                {
                    events::post(AppEvent::Relayout);
                }
                LRESULT(0)
            }
            WM_MOVE | WM_MOVING => {
                with_app(|app| app.parent_moved());
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(hwnd).max(96) as i32;
                mmi.ptMinTrackSize = POINT { x: 480 * s / 96, y: 360 * s / 96 };
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                    with_app(|app| app.refocus());
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                with_app(|app| set_dark(hwnd, &app.prefs.look));
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                match wparam.0 {
                    TIMER_SESSION => {
                        with_app(|app| app.save_session());
                    }
                    TIMER_HISTORY => {
                        with_app(|app| app.save_history());
                    }
                    TIMER_SLEEP => {
                        with_app(|app| {
                            app.sleep_sweep();
                            app.filters_tick();
                        });
                        SetTimer(Some(hwnd), TIMER_SLEEP, SLEEP_TICK, None);
                    }
                    TIMER_FOLD => {
                        if with_app(|app| app.fold_tick()) == Some(true) {
                            SetTimer(Some(hwnd), TIMER_FOLD, 8, None);
                        }
                    }
                    TIMER_UPDATE => {
                        SetTimer(Some(hwnd), TIMER_UPDATE, 60 * 60 * 1000, None);
                        with_app(|app| app.update_check(false));
                    }
                    TIMER_SYNC => {
                        KillTimer(Some(hwnd), TIMER_SYNC).ok();
                        with_app(|app| {
                            app.sync_pass();
                            app.settle();
                        });
                    }
                    TIMER_PICTURE => {
                        KillTimer(Some(hwnd), TIMER_PICTURE).ok();
                        with_app(|app| app.take_pictures());
                    }
                    TIMER_FLOAT => {
                        if with_app(|app| app.float_tick()) == Some(true) {
                            SetTimer(Some(hwnd), TIMER_FLOAT, 1000, None);
                        }
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => {
                // Search's frame colour until the UI page paints over it.
                paint_frame(hwnd, wparam);
                LRESULT(1)
            }
            crate::shield::custom::WM_FILTERS => {
                with_app(|app| app.filters_done());
                LRESULT(0)
            }
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT);
                if data.dwData == LULL_LINKS && !data.lpData.is_null() {
                    let words = std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2);
                    let links: Vec<String> = String::from_utf16_lossy(words).split('\n').filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
                    with_app(|app| {
                        app.open_external(&links);
                        app.settle();
                    });
                }
                LRESULT(1)
            }
            crate::updater::WM_UPDATE => {
                with_app(|app| app.push_prefs_to_settings());
                LRESULT(0)
            }
            crate::app::WM_EXT => {
                with_app(|app| {
                    app.ext_jobs_done();
                    app.settle();
                });
                LRESULT(0)
            }
            crate::app::WM_IMPORT => {
                with_app(|app| app.import_done());
                LRESULT(0)
            }
            crate::hello::WM_HELLO => {
                with_app(|app| app.hello_done());
                LRESULT(0)
            }
            crate::app::WM_FEEDS => {
                with_app(|app| { app.feeds_done(); app.settle(); });
                LRESULT(0)
            }
            WM_DRAIN => {
                drain();
                LRESULT(0)
            }
            WM_CLOSE => {
                save_placement(hwnd);
                with_app(|app| app.shutdown());
                let app = APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.take()));
                drop(app);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn drain() {
    dlog!("drain");
    APP.with(|a| {
        let Ok(mut guard) = a.try_borrow_mut() else { return events::release() };
        let Some(app) = guard.as_mut() else { return events::release() };
        while let Some(e) = events::next() {
            app.handle(e);
        }
        app.settle();
    });
}

fn paint_frame(hwnd: HWND, wparam: WPARAM) {
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let c = if DARK.with(|d| d.get()) { 0x131313 } else { 0xF4F4F4 };
        let brush = CreateSolidBrush(COLORREF(c));
        FillRect(HDC(wparam.0 as *mut _), &rc, brush);
        let _ = DeleteObject(brush.into());
    }
}

/// Lull's small windows (Settings, pop-ups) draw their own title band: no
/// caption, the top few pixels left to the window for resizing.
fn own_frame(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    unsafe {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let top = params.rgrc[0].top;
                let _ = DefWindowProcW(hwnd, msg, wparam, lparam);
                params.rgrc[0].top = top + if IsZoomed(hwnd).as_bool() { frame(hwnd).1 } else { 0 };
                Some(LRESULT(0))
            }
            WM_NCHITTEST => {
                let base = DefWindowProcW(hwnd, msg, wparam, lparam);
                if base.0 as u32 != HTCLIENT || IsZoomed(hwnd).as_bool() {
                    return Some(base);
                }
                let mut p = POINT { x: lo(lparam.0), y: hi(lparam.0) };
                let _ = ScreenToClient(hwnd, &mut p);
                let (fx, fy) = frame(hwnd);
                if p.y >= fy {
                    return Some(base);
                }
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                Some(LRESULT(if p.x < fx * 2 {
                    HTTOPLEFT
                } else if p.x >= rc.right - fx * 2 {
                    HTTOPRIGHT
                } else {
                    HTTOP
                } as isize))
            }
            WM_ERASEBKGND => {
                paint_frame(hwnd, wparam);
                Some(LRESULT(1))
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

pub extern "system" fn popup_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(r) = own_frame(hwnd, msg, wparam, lparam) {
        return r;
    }
    unsafe {
        match msg {
            WM_SIZE => {
                if with_app(|app| app.fit_popup(hwnd)).is_none() {
                    events::post(AppEvent::Relayout);
                }
                LRESULT(0)
            }
            WM_ACTIVATE | WM_SETFOCUS => {
                if msg == WM_SETFOCUS || (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                    // Through the queue: it may come while the app is busy
                    // (the window opening from inside an event).
                    events::post(AppEvent::PopupFocus(hwnd.0 as isize));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                events::post(AppEvent::PopupClosed(hwnd.0 as isize));
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

pub extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(r) = own_frame(hwnd, msg, wparam, lparam) {
        return r;
    }
    unsafe {
        match msg {
            WM_SIZE => {
                if with_app(|app| app.fit_settings()).is_none() {
                    events::post(AppEvent::Relayout);
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                    with_app(|app| app.focus_settings());
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                events::post(AppEvent::SettingsClosed);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Debug test runs (LULL_QUIET): show the window without activating it,
/// moved to a monitor other than the primary one if there is one, at the
/// bottom of the z-order.
pub fn show_quietly(hwnd: HWND) {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    const MONITORINFOF_PRIMARY: u32 = 1;
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(m, &mut mi) }.as_bool() && mi.dwFlags & MONITORINFOF_PRIMARY == 0 {
            unsafe { *(out.0 as *mut Option<RECT>) = Some(mi.rcWork) };
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut other: Option<RECT> = None;
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut other as *mut _ as isize));
        let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        match other {
            Some(r) => {
                let (w, h) = ((r.right - r.left) * 3 / 4, (r.bottom - r.top) * 3 / 4);
                let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), r.left + 40, r.top + 40, w, h, flags);
            }
            None => {
                let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE);
            }
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// The file picker for one kind of file: its path, or None when cancelled.
pub fn pick_file(owner: HWND, title: &str, kind: &str, pattern: &str) -> Option<String> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let o = d.GetOptions().ok()?;
        d.SetOptions(o | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        let _ = d.SetTitle(&windows::core::HSTRING::from(title));
        let name = windows::core::HSTRING::from(kind);
        let spec = windows::core::HSTRING::from(pattern);
        let filters = [COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(name.as_ptr()), pszSpec: windows::core::PCWSTR(spec.as_ptr()) }];
        let _ = d.SetFileTypes(&filters);
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// The folder picker: a folder's path, or None when cancelled.
pub fn pick_folder(owner: HWND, title: &str) -> Option<String> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let o = d.GetOptions().ok()?;
        d.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = d.SetTitle(&windows::core::HSTRING::from(title));
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s
    }
}
