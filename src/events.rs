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
    /// Reading mode's script answered for a tab: "read" or "none" (JSON).
    ReaderAnswered(ViewId, String),
    /// After hiding something on `host`: whether the page still shows it
    /// (JSON true/false), and its selector.
    VeilShown(ViewId, String, String, String),
    /// The floating video's window asked for something.
    Float(crate::floater::FloatAct),
    /// A page left answered whether it has a video to float.
    FloatAnswer(ViewId, String),
    /// A page's picture, taken as it left the screen (base64 JPEG).
    Picture(ViewId, String),
    /// A store's extensions, as WebView2 has them: (view, store, [(id, name, on)]).
    ExtList(ViewId, String, Vec<(String, String, bool)>),
    /// An extension loaded into a store, or why not: (view, store, key, id).
    ExtAdded(ViewId, String, String, Result<String, String>),
    /// A page's own icon links, to check an icon from another site against:
    /// (view, icon address, icon, page, the links as JSON).
    IconLinks(ViewId, String, Vec<u8>, String, String),
}

thread_local! {
    static QUEUE: RefCell<VecDeque<AppEvent>> = const { RefCell::new(VecDeque::new()) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static POSTED: Cell<bool> = const { Cell::new(false) };
    /// The view under the pointer, so cursor changes apply at once.
    pub static HOVER: Cell<ViewId> = const { Cell::new(u64::MAX) };
    /// The tab being pointed at to hide things: its Ctrl+Z and Esc are Lull's.
    static PICKING: Cell<ViewId> = const { Cell::new(u64::MAX) };
}

pub fn set_picking(id: Option<ViewId>) {
    PICKING.with(|p| p.set(id.unwrap_or(u64::MAX)));
}

/// What a key pressed in view `id` means: Lull's shortcuts, and while that
/// view is being pointed at to hide things, its Ctrl+Z and Esc too.
pub fn command_for(id: ViewId, key: KeyPress) -> Option<shortcuts::Command> {
    if PICKING.with(|p| p.get()) == id && !key.alt && !key.shift {
        const VK_ESCAPE: u32 = 0x1B;
        if key.ctrl && key.vk == 'Z' as u32 {
            return Some(shortcuts::Command::UndoHide);
        }
        if !key.ctrl && key.vk == VK_ESCAPE {
            return Some(shortcuts::Command::Hide);
        }
    }
    shortcuts::command(key)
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
        match command_for(id, key) {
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
