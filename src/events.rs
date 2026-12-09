//! A queue between WebView2 callbacks and the app. Callbacks only push here
//! and poke the main window; the window drains the queue with the app
//! borrowed, so no callback ever runs inside another one's borrow.

use std::{cell::Cell, cell::RefCell, collections::VecDeque, rc::Rc};

use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, SetCursor, WM_APP},
};

use crate::{
    engine::{KeyPress, Sink, View, ViewEvent, ViewId},
    shortcuts::{self, Command},
};

pub const WM_DRAIN: u32 = WM_APP + 1;

pub enum AppEvent {
    View(ViewId, ViewEvent),
    Ready(ViewId, windows::core::Result<View>),
    /// A shortcut pressed in a view (the view decides where it applies).
    Key(ViewId, Command),
    SettingsClosed,
    /// A pop-up window's close button or Alt+F4 (its HWND).
    PopupClosed(isize),
    /// A pop-up window came to the front: its page takes the keys.
    PopupFocus(isize),
    Relayout,
    /// A tab asked before sleeping: the page's answer
    /// `[holds something typed, scrollX, scrollY]` as JSON.
    SleepAsked(ViewId, String),
}

thread_local! {
    static QUEUE: RefCell<VecDeque<AppEvent>> = const { RefCell::new(VecDeque::new()) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static POSTED: Cell<bool> = const { Cell::new(false) };
    /// The view under the pointer, so cursor changes apply at once.
    pub static HOVER: Cell<ViewId> = const { Cell::new(u64::MAX) };
}

pub fn set_window(hwnd: HWND) {
    WINDOW.with(|w| w.set(hwnd.0 as isize));
}

pub fn post(event: AppEvent) {
    QUEUE.with(|q| q.borrow_mut().push_back(event));
    if !POSTED.with(|p| p.replace(true)) {
        poke();
    }
}

fn poke() {
    let raw = WINDOW.with(|w| w.get());
    let sent = raw != 0
        && unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_DRAIN, WPARAM(0), LPARAM(0)) }.is_ok();
    if !sent {
        // No window yet (or the post failed): leave it for the next kick.
        POSTED.with(|p| p.set(false));
    }
}

/// Make sure queued events get drained (after the app was busy).
pub fn kick() {
    let waiting = QUEUE.with(|q| !q.borrow().is_empty());
    if waiting && !POSTED.with(|p| p.replace(true)) {
        poke();
    }
}

/// The app was busy: leave the events queued for the next kick.
pub fn release() {
    POSTED.with(|p| p.set(false));
}

pub fn next() -> Option<AppEvent> {
    let e = QUEUE.with(|q| q.borrow_mut().pop_front());
    if e.is_none() {
        POSTED.with(|p| p.set(false));
    }
    e
}

/// The sink every view reports to.
pub struct Queue;

impl Sink for Queue {
    fn event(&self, id: ViewId, event: ViewEvent) {
        if let ViewEvent::Cursor(c) = event {
            if HOVER.with(|h| h.get()) == id {
                unsafe {
                    SetCursor(Some(c));
                }
            }
            return;
        }
        post(AppEvent::View(id, event));
    }

    fn key(&self, id: ViewId, key: KeyPress) -> bool {
        match shortcuts::command(key) {
            Some(cmd) => {
                post(AppEvent::Key(id, cmd));
                true
            }
            None => false,
        }
    }

    fn blocks(&self, _id: ViewId, url: &str, page: &str, kind: &str) -> bool {
        let blocked = crate::shield::blocks(url, page, kind);
        if blocked {
            dlog!("blocked {kind} {url}");
        }
        blocked
    }
}

pub fn sink() -> Rc<dyn Sink> {
    Rc::new(Queue)
}
