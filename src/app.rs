//! The browser itself: tabs, the UI page, layout and what every command does.
//! Behaviour follows Search (see LICENSE-Search); PLAN.md has the RAM rules:
//! a tab gets a web view only when it is shown.

use std::{rc::Rc, time::Instant};

use serde_json::{Value, json};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT},
        WindowsAndMessaging::{GetClientRect, IsZoomed, PostMessageW, SetWindowTextW, WM_CLOSE},
    },
};

use crate::{
    address, clip,
    engine::{Compositor, Engine, Host, Layer, NewWindowRequest, Sink, View, ViewEvent, ViewId, ViewKind},
    events::{self, AppEvent},
    history::{self, History},
    prefs::Prefs,
    session::{SavedTab, Session},
    popup::Popup,
    settings::SettingsWindow,
    shortcuts::Command,
    store, ui_files,
};

pub const UI_ID: ViewId = 0;
pub const SETTINGS_ID: ViewId = 1;
const FIRST_TAB: ViewId = 100;
const UI_HOST: &str = "lull.example";
const ICON_HOST: &str = "lull-icons.example";
const MOST_CLOSED: usize = 25;

/// How long the column takes to fold or come back (and the UI's CSS uses).
pub const FOLD_MS: f32 = 240.0;

/// The page card moving between where it was and where it goes.
struct FoldAnim {
    from: Rect,
    to: Rect,
    from_radius: f32,
    to_radius: f32,
    rows_top: bool,
    start: Instant,
}

/// How long a tab waits out of sight before it sleeps. Debug builds take
/// LULL_SLEEP_SECS instead, so the rules can be tried without the wait.
fn sleep_wait(minutes: u32) -> std::time::Duration {
    #[cfg(debug_assertions)]
    if let Some(s) = std::env::var("LULL_SLEEP_SECS").ok().and_then(|v| v.parse().ok()) {
        return std::time::Duration::from_secs(s);
    }
    std::time::Duration::from_secs(minutes as u64 * 60)
}

/// CSS's cubic-bezier(.25, .8, .25, 1), so the page and the UI move as one.
fn ease(x: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.25f32, 0.8f32, 0.25f32, 1.0f32);
    let bez = |t: f32, a: f32, b: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    // Find t for x by bisection (monotonic in t), then y at t.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(mid, x1, x2) < x { lo = mid } else { hi = mid }
    }
    bez((lo + hi) / 2.0, y1, y2)
}

/// Windows' "Animation effects" setting.
fn motion_on() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut windows::core::BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, p: POINT) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.w && p.y < self.y + self.h
    }
}

/// Where the UI page says things are (physical pixels), for hit-testing.
#[derive(Default)]
pub struct Regions {
    pub drag: Vec<Rect>,
    pub nodrag: Vec<Rect>,
    pub min: Option<Rect>,
    pub max: Option<Rect>,
    pub close: Option<Rect>,
    /// Parts of the page area the UI draws over (menus, slid-out sidebar).
    pub capture: Vec<Rect>,
    /// The UI covers everything (floating field, dialogs).
    pub full: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Ui,
    Page(ViewId),
}

enum Pending {
    None,
    Navigate(String),
    Popup(NewWindowRequest),
}

struct Tab {
    id: ViewId,
    url: String,
    title: String,
    name: Option<String>,
    icon: String,
    icon_ver: u64,
    view: Option<View>,
    creating: bool,
    pending: Pending,
    loading: bool,
    back: bool,
    forward: bool,
    audible: bool,
    muted: bool,
    opener: Option<ViewId>,
    touched: u64,
    blocked: Option<String>,
    draft: bool,
    /// The last address written to history for this tab.
    recorded: String,
    /// Pages from before this tab's web view was made (a reopened or
    /// restored tab): WebView2 can't put them back in its own list, so Back
    /// and Forward walk them here, one location.replace at a time.
    carried: Trail,
    /// The view's own back/forward list (urls, DevTools entry ids, index),
    /// refreshed whenever it changes.
    live: Vec<LiveEntry>,
    live_at: usize,
    /// When the tab last left the screen: the sleep timer counts from here.
    left: Instant,
    /// Its page was let go by sleeping; showing it rebuilds it.
    slept: bool,
    /// A sleep check is waiting for the page's answer.
    asking: bool,
    /// Where the page was scrolled when it went to sleep, put back if its
    /// page has to be rebuilt.
    scroll: Option<(f64, f64)>,
}

struct LiveEntry {
    url: String,
    id: i64,
    title: String,
}

/// Back pages oldest first, forward pages nearest first.
#[derive(Clone, Default)]
struct Trail {
    back: Vec<String>,
    fwd: Vec<String>,
}

/// How many pages either way a saved tab keeps.
const MOST_TRAIL: usize = 50;

impl Trail {
    fn capped(mut self) -> Self {
        if self.back.len() > MOST_TRAIL {
            self.back.drain(..self.back.len() - MOST_TRAIL);
        }
        self.fwd.truncate(MOST_TRAIL);
        self
    }
}

impl Tab {
    /// Every page either way: the carried ones, then the view's own.
    fn trail(&self) -> Trail {
        let real = |e: &&LiveEntry| !e.url.is_empty() && e.url != "about:blank";
        let mut t = self.carried.clone();
        if let Some(_) = self.live.get(self.live_at) {
            t.back.extend(self.live[..self.live_at].iter().filter(real).map(|e| e.url.clone()));
            t.fwd.extend(self.live[self.live_at + 1..].iter().filter(real).map(|e| e.url.clone()));
        }
        t.capped()
    }

    fn can_back(&self) -> bool {
        self.back || (self.live_at == 0 && !self.carried.back.is_empty())
    }

    fn can_forward(&self) -> bool {
        self.forward || !self.carried.fwd.is_empty()
    }

    /// `steps` pages back (or forward) through the carried pages, in place.
    fn walk_carried(&mut self, back: bool, steps: usize) -> bool {
        let Some(view) = &self.view else { return false };
        if self.live_at != 0 {
            return false;
        }
        let (from, to) = if back { (&mut self.carried.back, &mut self.carried.fwd) } else { (&mut self.carried.fwd, &mut self.carried.back) };
        if steps == 0 || steps > from.len() {
            return false;
        }
        let mut here = self.url.clone();
        for _ in 0..steps {
            let next = if back { from.pop().unwrap() } else { from.remove(0) };
            if back {
                to.insert(0, here);
            } else {
                to.push(here);
            }
            here = next;
        }
        let _ = view.replace(&here);
        true
    }

    fn new(id: ViewId, url: &str) -> Self {
        Tab {
            id,
            url: url.to_string(),
            title: String::new(),
            name: None,
            icon: String::new(),
            icon_ver: 0,
            view: None,
            creating: false,
            pending: if url.is_empty() { Pending::None } else { Pending::Navigate(url.to_string()) },
            loading: false,
            back: false,
            forward: false,
            audible: false,
            muted: false,
            opener: None,
            touched: history::now(),
            blocked: None,
            draft: false,
            recorded: String::new(),
            carried: Trail::default(),
            live: Vec::new(),
            live_at: 0,
            left: Instant::now(),
            slept: false,
            asking: false,
            scroll: None,
        }
    }

    fn blank(&self) -> bool {
        self.url.is_empty() && self.view.is_none() && !self.creating
    }

    fn shown_title(&self) -> String {
        if let Some(n) = &self.name {
            return n.clone();
        }
        if !self.title.is_empty() {
            return self.title.clone();
        }
        if !self.url.is_empty() {
            return address::pretty(&self.url);
        }
        "New Tab".into()
    }

    fn letter(&self) -> String {
        if let Some(p) = address::parts(&self.url) {
            let host = p.host.strip_prefix("www.").unwrap_or(p.host);
            if let Some(c) = host.chars().find(|c| c.is_alphanumeric()) {
                return c.to_uppercase().to_string();
            }
            if p.scheme == "file" {
                if let Some(c) = p.rest.rsplit('/').next().and_then(|f| f.chars().next()) {
                    return c.to_uppercase().to_string();
                }
            }
        }
        if self.url.is_empty() { String::new() } else { "•".into() }
    }
}

struct Closed {
    index: usize,
    url: String,
    title: String,
    name: Option<String>,
    icon: String,
    trail: Trail,
}

pub struct App {
    pub hwnd: HWND,
    engine: Engine,
    comp: Compositor,
    page_layer: Layer,
    ui_layer: Layer,
    sink: Rc<dyn Sink>,
    pub ui: Option<View>,
    ui_ready: bool,
    tabs: Vec<Tab>,
    active: ViewId,
    next_id: ViewId,
    closed: Vec<Closed>,
    mru: Vec<ViewId>,
    recent_walk: Option<(Vec<ViewId>, usize, Instant)>,
    pub prefs: Prefs,
    folded: bool,
    pub fullscreen: bool,
    /// Where the page is drawn.
    pub card: Rect,
    /// The card's corner radius as last placed (physical px).
    radius: f32,
    /// Ctrl+S in progress: the page slides with the column.
    anim: Option<FoldAnim>,
    animate_next: bool,
    /// The page's card including the address row above the page, if any.
    hole: Rect,
    pub scale: f32,
    size: (i32, i32),
    pub regions: Regions,
    field_open: bool,
    history: History,
    session_dirty: bool,
    ui_dirty: bool,
    settings: Option<SettingsWindow>,
    popups: Vec<Popup>,
    pub last_middle: Option<Instant>,
    /// When a page last got a left or middle press (pop-unders come with one).
    pub last_press: Option<Instant>,
    /// The link under the last press on a page, as that page said.
    pub pressed_link: Option<(ViewId, String)>,
    /// Your own filters, as Settings shows them.
    filters: crate::shield::custom::Status,
    /// Back or Forward held: which way, and where its menu goes (CSS px).
    rewind: Option<(bool, f64, f64)>,
    pub focus: Target,
    ui_dir: std::path::PathBuf,
}

impl App {
    pub fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let prefs = Prefs::load();
        crate::shield::configure(prefs.shield, &prefs.shield_paused);
        let engine = Engine::new(&store::file("WebView2"))?;
        let comp = Compositor::new(hwnd)?;
        let page_layer = comp.layer()?;
        let ui_layer = comp.layer()?;
        let ui_dir = ui_files::install();
        let _ = std::fs::create_dir_all(store::file("Favicons"));

        let mut app = App {
            hwnd,
            engine,
            comp,
            page_layer,
            ui_layer,
            sink: events::sink(),
            ui: None,
            ui_ready: false,
            tabs: Vec::new(),
            active: 0,
            next_id: FIRST_TAB,
            closed: Vec::new(),
            mru: Vec::new(),
            recent_walk: None,
            prefs,
            folded: false,
            fullscreen: false,
            card: Rect::default(),
            radius: 0.0,
            anim: None,
            animate_next: false,
            hole: Rect::default(),
            scale: 1.0,
            size: (0, 0),
            regions: Regions::default(),
            field_open: false,
            history: History::load(),
            session_dirty: false,
            ui_dirty: true,
            settings: None,
            popups: Vec::new(),
            last_middle: None,
            last_press: None,
            pressed_link: None,
            filters: Default::default(),
            rewind: None,
            focus: Target::Ui,
            ui_dir,
        };
        app.restore();
        dlog!("app: {} tabs, ui dir {:?}", app.tabs.len(), app.ui_dir);

        let visual = app.comp.child(&app.ui_layer)?;
        app.engine.create_view(
            hwnd,
            UI_ID,
            ViewKind::Ui,
            Host::Visual(visual, app.ui_layer.visual.clone()),
            app.sink.clone(),
            |r| {
                dlog!("ui view callback: ok={}", r.is_ok());
                events::post(AppEvent::Ready(UI_ID, r))
            },
        )?;
        dlog!("ui view requested");

        let active = app.active;
        if !app.tab(active).map(|t| t.url.is_empty()).unwrap_or(true) {
            app.ensure_view(active);
        }
        // Debug builds: LULL_LOAD_ALL loads every restored tab, so sleeping
        // can be tried without going to each.
        #[cfg(debug_assertions)]
        if std::env::var_os("LULL_LOAD_ALL").is_some() {
            let ids: Vec<ViewId> = app.tabs.iter().filter(|t| !t.url.is_empty()).map(|t| t.id).collect();
            for id in ids {
                app.ensure_view(id);
            }
        }
        app.layout();
        app.filters_start(false);
        Ok(app)
    }

    // ---- tabs -----------------------------------------------------------

    fn new_id(&mut self) -> ViewId {
        self.next_id += 1;
        self.next_id
    }

    fn index(&self, id: ViewId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn tab(&self, id: ViewId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: ViewId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn active_tab(&self) -> Option<&Tab> {
        self.tab(self.active)
    }

    fn active_view(&self) -> Option<&View> {
        self.active_tab().and_then(|t| t.view.as_ref())
    }

    fn restore(&mut self) {
        let session = Session::load().unwrap_or_default();
        self.folded = session.folded;
        // Asked to stay out of the way: the column starts folded.
        if self.prefs.sidebar && self.prefs.sidebar_hides {
            self.folded = true;
        }
        let fresh = self.prefs.start_fresh;
        for (i, saved) in session.tabs.iter().enumerate() {
            if saved.url.is_empty() || saved.url == "about:blank" {
                continue;
            }
            if fresh && saved.name.is_none() {
                continue;
            }
            let id = self.new_id();
            let mut t = Tab::new(id, &saved.url);
            t.recorded = saved.url.clone();
            t.title = saved.title.clone();
            t.name = saved.name.clone();
            t.muted = saved.muted;
            t.touched = saved.touched;
            t.icon = saved.icon.clone();
            t.carried = Trail { back: saved.back.clone(), fwd: saved.forward.clone() };
            self.tabs.push(t);
            if !fresh && i as i64 == session.active {
                self.active = id;
            }
        }
        if fresh || session.active < 0 || self.tab(self.active).is_none() {
            // A blank tab in front.
            let id = self.new_id();
            self.tabs.push(Tab::new(id, ""));
            self.active = id;
        }
        let mut order: Vec<&Tab> = self.tabs.iter().collect();
        order.sort_by(|a, b| b.touched.cmp(&a.touched));
        self.mru = order.into_iter().map(|t| t.id).collect();
        self.touch(self.active);
    }

    fn touch(&mut self, id: ViewId) {
        self.mru.retain(|&x| x != id);
        self.mru.insert(0, id);
        if let Some(t) = self.tab_mut(id) {
            t.touched = history::now();
        }
    }

    /// Make the web view for a tab if it has none. It is made hidden; what
    /// it should show waits in `pending`.
    fn ensure_view(&mut self, id: ViewId) {
        let Some(t) = self.tab_mut(id) else { return };
        if t.view.is_some() || t.creating {
            return;
        }
        t.creating = true;
        let made = self.comp.child(&self.page_layer).and_then(|visual| {
            self.engine.create_view(
                self.hwnd,
                id,
                ViewKind::Page,
                Host::Visual(visual, self.page_layer.visual.clone()),
                self.sink.clone(),
                move |r| events::post(AppEvent::Ready(id, r)),
            )
        });
        if made.is_err() {
            if let Some(t) = self.tab_mut(id) {
                t.creating = false;
            }
        }
    }

    // ---- sleeping tabs (PLAN.md's RAM strategy; rules after Search's Sleep)

    /// Why a tab has to stay awake, the clock aside; None when nothing keeps it.
    fn awake_because(&self, t: &Tab) -> Option<&'static str> {
        if t.id == self.active {
            return Some("on screen");
        }
        if t.view.is_none() || t.creating {
            return Some("no page");
        }
        if t.loading {
            return Some("still loading");
        }
        if t.audible {
            return Some("playing sound");
        }
        // A sign-in tab hands its answer back to the page that opened it.
        if self.active_tab().is_some_and(|a| a.opener == Some(t.id)) {
            return Some("the page on screen came from it");
        }
        None
    }

    /// Once a minute: ask each tab left alone long enough whether it holds
    /// anything typed, then put it to sleep (see sleep_answer).
    pub fn sleep_sweep(&mut self) {
        let minutes = self.prefs.tabs_sleep_minutes;
        if minutes == 0 {
            return;
        }
        let wait = sleep_wait(minutes);
        let due: Vec<ViewId> = self
            .tabs
            .iter()
            .filter(|t| !t.asking && t.left.elapsed() >= wait && self.awake_because(t).is_none())
            .map(|t| t.id)
            .collect();
        for id in due {
            let Some(t) = self.tab_mut(id) else { continue };
            let Some(view) = &t.view else { continue };
            let asked = view.eval(
                "[!!(globalThis.__lullDrafts && __lullDrafts()), scrollX, scrollY]",
                move |json| events::post(AppEvent::SleepAsked(id, json)),
            );
            t.asking = asked.is_ok();
        }
    }

    /// The page answered: nothing typed, and nothing else woke it meanwhile,
    /// so it sleeps.
    fn sleep_answer(&mut self, id: ViewId, json: &str) {
        let Some(t) = self.tab_mut(id) else { return };
        t.asking = false;
        let answer: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        // A page that couldn't answer (still starting, a PDF) may sleep.
        if answer[0].as_bool() == Some(true) {
            dlog!("sleep {id}: holding something typed");
            return;
        }
        let place = answer[1].as_f64().zip(answer[2].as_f64());
        let wait = sleep_wait(self.prefs.tabs_sleep_minutes);
        let Some(t) = self.tab(id) else { return };
        if self.prefs.tabs_sleep_minutes == 0 || t.left.elapsed() < wait {
            return;
        }
        if let Some(why) = self.awake_because(t) {
            dlog!("sleep {id}: {why}");
            return;
        }
        // Asleep, the page is let go to free its memory, as Search does; the
        // tab keeps its address, its pages either way and its place.
        self.unload(id);
        if let Some(t) = self.tab_mut(id) {
            t.scroll = place;
            t.slept = true;
            dlog!("slept {id}");
        }
        self.ui_dirty = true;
    }

    /// Let a tab's page go: it keeps its address, its pages either way and
    /// its place, and is rebuilt when next shown.
    fn unload(&mut self, id: ViewId) {
        let Some(t) = self.tab_mut(id) else { return };
        t.carried = t.trail();
        t.live.clear();
        t.live_at = 0;
        t.slept = false;
        t.asking = false;
        t.view = None;
        t.loading = false;
        t.audible = false;
        t.pending = Pending::Navigate(t.url.clone());
    }

    fn activate(&mut self, id: ViewId) {
        if self.tab(id).is_none() {
            return;
        }
        if id != self.active {
            if let Some(v) = self.active_view() {
                let _ = v.set_visible(false);
                let _ = v.set_memory_low(true);
            }
            let old = self.active;
            if let Some(t) = self.tab_mut(old) {
                t.left = Instant::now();
            }
            self.active = id;
        }
        self.touch(id);
        let (has_url, has_view) = {
            let t = self.tab(id).unwrap();
            (!t.url.is_empty(), t.view.is_some())
        };
        if has_url && !has_view {
            self.ensure_view(id);
        }
        if let Some(v) = self.active_view() {
            let _ = v.set_visible(true);
            let _ = v.set_memory_low(false);
        }
        if let Some(t) = self.tab_mut(id) {
            t.slept = false;
            // A page still there is where it was scrolled; the place is kept
            // only for a page that has to be rebuilt.
            if t.view.is_some() {
                t.scroll = None;
            }
        }
        if !has_url && !has_view {
            self.open_field("blank");
        } else if has_view && !self.field_open {
            self.focus_page();
        }
        self.comp.commit();
        self.session_dirty = true;
        self.ui_dirty = true;
    }

    /// Where a new tab goes. Links: after their opener (following its earlier
    /// links) unless tabs.newPlace says top or end. Ctrl+T: the end, or after
    /// the current tab with tabs.newAfterCurrent.
    fn insert_at(&self, opener: Option<ViewId>) -> usize {
        let place = self.prefs.tabs_new_place.as_str();
        if place == "top" {
            return 0;
        }
        let from = match opener {
            Some(o) if place == "next" => o,
            None if place == "next" && self.prefs.tabs_new_after_current => self.active,
            _ => return self.tabs.len(),
        };
        let Some(mut i) = self.index(from) else { return self.tabs.len() };
        i += 1;
        if opener.is_some() {
            while i < self.tabs.len() && self.tabs[i].opener == Some(from) {
                i += 1;
            }
        }
        i
    }

    fn new_tab(&mut self) {
        if !self.prefs.tabs_new_every_time {
            if let Some(id) = self.tabs.iter().find(|t| t.blank() && !t.draft).map(|t| t.id) {
                self.activate(id);
                self.open_field("blank");
                return;
            }
        }
        let at = self.insert_at(None);
        let id = self.new_id();
        self.tabs.insert(at, Tab::new(id, ""));
        self.activate(id);
    }

    fn add_tab(&mut self, url: &str, opener: Option<ViewId>, front: bool) -> ViewId {
        let at = self.insert_at(opener);
        let id = self.new_id();
        let mut t = Tab::new(id, url);
        t.opener = opener;
        self.tabs.insert(at, t);
        self.ensure_view(id);
        if front {
            self.activate(id);
        } else {
            self.mru.push(id);
            self.ui_dirty = true;
            self.session_dirty = true;
        }
        id
    }

    fn navigate(&mut self, id: ViewId, url: String) {
        let Some(t) = self.tab_mut(id) else { return };
        t.url = url.clone();
        t.blocked = None;
        t.draft = false;
        t.loading = true;
        match &t.view {
            Some(v) => {
                let _ = v.navigate(&url);
            }
            None => t.pending = Pending::Navigate(url),
        }
        self.ensure_view(id);
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    /// The field was submitted. `how`: here, new (front), background.
    fn open(&mut self, text: &str, how: &str, shift: bool) {
        let template = if shift {
            self.prefs.shift_template().unwrap_or(self.prefs.template()).to_string()
        } else {
            self.prefs.template().to_string()
        };
        let Some(url) = address::resolve(text, &template) else { return };
        self.field_open = false;
        match how {
            "new" | "background" => {
                let opener = Some(self.active);
                self.add_tab(&url, opener, how == "new");
            }
            _ => {
                let id = self.active;
                self.navigate(id, url);
                if self.active_view().is_some() {
                    self.focus_page();
                }
            }
        }
    }

    fn close(&mut self, id: ViewId) {
        let Some(idx) = self.index(id) else { return };
        let was_page = !self.tabs[idx].url.is_empty();
        if self.tabs.len() == 1 {
            let quit = if was_page { self.prefs.tabs_close_window_with_page } else { !self.prefs.tabs_keep_window };
            if quit {
                unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                return;
            }
            if !was_page {
                return;
            }
        }
        let tab = self.tabs.remove(idx);
        self.mru.retain(|&x| x != id);
        if was_page {
            self.closed.push(Closed {
                index: idx,
                url: tab.url.clone(),
                title: tab.title.clone(),
                name: tab.name.clone(),
                icon: tab.icon.clone(),
                trail: tab.trail(),
            });
            if self.closed.len() > MOST_CLOSED {
                self.closed.remove(0);
            }
        }
        drop(tab.view);
        if self.tabs.is_empty() {
            let nid = self.new_id();
            self.tabs.push(Tab::new(nid, ""));
            self.active = nid;
            self.activate(nid);
            return;
        }
        if id == self.active {
            let back_to_opener = tab.opener.filter(|o| self.tab(*o).is_some() && self.mru.first() == Some(o));
            let next = if self.prefs.tabs_close_goes_back {
                self.mru.first().copied()
            } else {
                back_to_opener
            }
            .unwrap_or_else(|| self.tabs[idx.min(self.tabs.len() - 1)].id);
            self.active = next;
            self.activate(next);
        }
        self.comp.commit();
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    fn close_many(&mut self, ids: Vec<ViewId>) {
        for id in ids {
            self.close(id);
        }
    }

    fn reopen(&mut self) {
        let Some(c) = self.closed.pop() else { return };
        let id = self.new_id();
        let mut t = Tab::new(id, &c.url);
        t.recorded = c.url.clone();
        t.title = c.title;
        t.name = c.name;
        t.icon = c.icon;
        t.carried = c.trail;
        let at = c.index.min(self.tabs.len());
        self.tabs.insert(at, t);
        self.activate(id);
    }

    fn duplicate(&mut self, id: ViewId) {
        let Some(t) = self.tab(id) else { return };
        if t.url.is_empty() {
            return;
        }
        let (url, title, icon, trail) = (t.url.clone(), t.title.clone(), t.icon.clone(), t.trail());
        let at = self.index(id).unwrap() + 1;
        let nid = self.new_id();
        let mut n = Tab::new(nid, &url);
        n.recorded = url.clone();
        n.title = title;
        n.icon = icon;
        n.carried = trail;
        self.tabs.insert(at, n);
        self.activate(nid);
    }

    fn step_tab(&mut self, by: isize) {
        let Some(i) = self.index(self.active) else { return };
        let n = self.tabs.len() as isize;
        let j = ((i as isize + by) % n + n) % n;
        let id = self.tabs[j as usize].id;
        self.activate(id);
    }

    fn recent_tab(&mut self, back: bool) {
        let fresh = match &self.recent_walk {
            Some((_, _, at)) => at.elapsed().as_millis() > 1200,
            None => true,
        };
        if fresh {
            self.recent_walk = Some((self.mru.clone(), 0, Instant::now()));
        }
        let Some((order, pos, at)) = self.recent_walk.as_mut() else { return };
        if order.len() < 2 {
            return;
        }
        let n = order.len();
        *pos = if back { (*pos + n - 1) % n } else { (*pos + 1) % n };
        *at = Instant::now();
        let id = order[*pos];
        self.activate(id);
    }

    fn move_tab(&mut self, id: ViewId, to: usize) {
        let Some(i) = self.index(id) else { return };
        let t = self.tabs.remove(i);
        self.tabs.insert(to.min(self.tabs.len()), t);
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    // ---- field, focus, layout --------------------------------------------

    fn open_field(&mut self, mode: &str) {
        self.field_open = mode == "page";
        if let Some(ui) = &self.ui {
            let _ = ui.focus();
            self.focus = Target::Ui;
            let _ = ui.post_json(&json!({"t": "field", "mode": mode}).to_string());
        }
    }

    fn focus_page(&mut self) {
        if let Some(v) = self.active_view() {
            let _ = v.focus();
            self.focus = Target::Page(self.active);
        }
    }

    pub fn focus_target(&mut self, t: Target) {
        if self.focus == t {
            return;
        }
        match t {
            Target::Ui => {
                if let Some(ui) = &self.ui {
                    let _ = ui.focus();
                }
            }
            Target::Page(id) => {
                if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                    let _ = v.focus();
                }
            }
        }
        self.focus = t;
    }

    pub fn refocus(&mut self) {
        let t = self.focus;
        self.focus = Target::Ui;
        if t == Target::Ui {
            if let Some(ui) = &self.ui {
                let _ = ui.focus();
            }
        } else {
            self.focus_target(t);
        }
    }

    /// The view that should get the mouse at `p` (client pixels).
    pub fn target_at(&self, p: POINT) -> Target {
        if self.regions.full || self.regions.capture.iter().any(|r| r.contains(p)) {
            return Target::Ui;
        }
        if self.card.contains(p) && self.active_view().is_some() {
            return Target::Page(self.active);
        }
        Target::Ui
    }

    pub fn view_of(&self, t: Target) -> Option<&View> {
        match t {
            Target::Ui => self.ui.as_ref(),
            Target::Page(id) => self.tab(id).and_then(|t| t.view.as_ref()),
        }
    }

    /// The point relative to a target's view.
    pub fn local(&self, t: Target, p: POINT) -> POINT {
        match t {
            Target::Ui => p,
            Target::Page(_) => POINT { x: p.x - self.card.x, y: p.y - self.card.y },
        }
    }

    pub fn layout(&mut self) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        self.size = (w, h);
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let s = dpi as f32 / 96.0;
        self.scale = s;
        let px = |v: f64| (v as f32 * s).round() as i32;
        let p = &self.prefs;
        let (card, radius) = if self.fullscreen {
            (Rect { x: 0, y: 0, w, h }, 0.0)
        } else if p.sidebar {
            let col = if self.folded { 0 } else { px(p.sidebar_width) };
            let right = p.sidebar_position == "right";
            if p.layout_cards && self.folded && !p.sidebar_hides {
                // Folded with Ctrl+S: the card takes the whole window, square.
                (Rect { x: 0, y: 0, w, h }, 0.0)
            } else if p.layout_cards {
                let gap = px(8.0);
                let lead = if right { gap } else { col.max(gap) };
                let trail = if right { col.max(gap) } else { gap };
                (Rect { x: lead, y: gap, w: w - lead - trail, h: h - 2 * gap }, 10.0 * s)
            } else {
                let x = if right { 0 } else { col };
                (Rect { x, y: 0, w: w - col, h }, 0.0)
            }
        } else {
            let strip = if self.folded { 0 } else { px(if p.tabs_compact { 36.0 } else { 52.0 }) };
            (Rect { x: 0, y: strip, w, h: h - strip }, 0.0)
        };
        let hole = Rect { w: card.w.max(1), h: card.h.max(1), ..card };
        // Address "above the page": a row inside the card, the page under it.
        let row = if !self.fullscreen && p.sidebar && p.layout_cards && p.address_shown && p.address_place == "page" {
            px(40.0)
        } else {
            0
        };
        let card = Rect { y: hole.y + row, h: (hole.h - row).max(1), ..hole };
        self.hole = hole;
        let top = if row > 0 { 0.0 } else { radius };
        let from = self.card;
        let from_radius = self.radius;
        self.card = card;
        self.radius = radius;
        let animate = std::mem::take(&mut self.animate_next)
            && !self.fullscreen
            && from.w > 1
            && (from.x, from.y, from.w, from.h) != (card.x, card.y, card.w, card.h)
            && motion_on();
        // While it moves, the page keeps the larger of its two sizes, so it
        // never shows a gap; the UI's frame covers whatever lies outside.
        let (bw, bh) = if animate { (from.w.max(card.w), from.h.max(card.h)) } else { (card.w, card.h) };
        if animate {
            self.anim = Some(FoldAnim { from, to: card, from_radius, to_radius: radius, rows_top: row > 0, start: Instant::now() });
            self.page_layer.place(from.x as f32, from.y as f32, from.w as f32, from.h as f32, if row > 0 { 0.0 } else { from_radius }, from_radius);
            unsafe {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(self.hwnd), crate::window::TIMER_FOLD, 8, None);
            }
        } else {
            self.anim = None;
            self.page_layer.place(card.x as f32, card.y as f32, card.w as f32, card.h as f32, top, radius);
        }
        self.ui_layer.place(0.0, 0.0, w as f32, h as f32, 0.0, 0.0);
        let bounds = RECT { left: 0, top: 0, right: bw, bottom: bh };
        for t in &self.tabs {
            if let Some(v) = &t.view {
                let _ = v.set_bounds(bounds);
            }
        }
        if let Some(ui) = &self.ui {
            let _ = ui.set_bounds(RECT { left: 0, top: 0, right: w, bottom: h });
        }
        self.comp.commit();
        self.ui_dirty = true;
    }

    /// One frame of the fold. True while there are frames to come.
    pub fn fold_tick(&mut self) -> bool {
        let Some(a) = &self.anim else { return false };
        let t = (a.start.elapsed().as_secs_f32() * 1000.0 / FOLD_MS).min(1.0);
        let e = ease(t);
        let mix = |a: i32, b: i32| a as f32 + (b - a) as f32 * e;
        let r = a.from_radius + (a.to_radius - a.from_radius) * e;
        self.page_layer.place(
            mix(a.from.x, a.to.x),
            mix(a.from.y, a.to.y),
            mix(a.from.w, a.to.w),
            mix(a.from.h, a.to.h),
            if a.rows_top { 0.0 } else { r },
            r,
        );
        self.comp.commit();
        if t >= 1.0 {
            self.anim = None;
            self.layout();
            return false;
        }
        true
    }

    pub fn parent_moved(&self) {
        for t in &self.tabs {
            if let Some(v) = &t.view {
                v.notify_parent_moved();
            }
        }
        if let Some(ui) = &self.ui {
            ui.notify_parent_moved();
        }
    }

    // ---- events -----------------------------------------------------------

    pub fn handle(&mut self, event: AppEvent) {
        match event {
            AppEvent::Ready(id, result) => self.on_ready(id, result),
            AppEvent::View(id, e) => self.on_view_event(id, e),
            AppEvent::Key(id, c) => {
                dlog!("key {id}: {c:?}");
                if let Some(i) = self.popup_of(id) {
                    self.popup_key(i, c);
                } else {
                    self.command(c);
                }
            }
            AppEvent::SleepAsked(id, json) => self.sleep_answer(id, &json),
            AppEvent::PopupFocus(h) => {
                if let Some(p) = self.popups.iter().find(|p| p.hwnd.0 as isize == h) {
                    p.focus();
                }
            }
            AppEvent::PopupClosed(h) => {
                if let Some(i) = self.popups.iter().position(|p| p.hwnd.0 as isize == h) {
                    self.popups.remove(i).close();
                }
            }
            AppEvent::SettingsClosed => {
                if let Some(s) = self.settings.take() {
                    s.close();
                }
            }
            AppEvent::Relayout => {
                self.layout();
                if let Some(s) = &self.settings {
                    s.fit();
                }
                for p in &self.popups {
                    p.fit();
                }
            }
        }
    }

    /// After a batch of events: tell the UI, remember the session.
    pub fn settle(&mut self) {
        if self.ui_dirty {
            self.ui_dirty = false;
            self.push_state();
        }
        if self.session_dirty {
            self.session_dirty = false;
            crate::window::schedule_save(self.hwnd);
        }
    }

    fn on_ready(&mut self, id: ViewId, result: windows::core::Result<View>) {
        dlog!("ready {id}: {:?}", result.as_ref().err());
        let view = match result {
            Ok(v) => v,
            Err(_) => {
                if let Some(t) = self.tab_mut(id) {
                    t.creating = false;
                }
                return;
            }
        };
        match id {
            UI_ID => {
                let _ = view.map_folder(UI_HOST, &self.ui_dir);
                let _ = view.map_folder(ICON_HOST, &store::file("Favicons"));
                let _ = view.set_color_scheme(&self.prefs.look);
                let (w, h) = self.size;
                let _ = view.set_bounds(RECT { left: 0, top: 0, right: w, bottom: h });
                let _ = view.set_visible(true);
                let _ = view.navigate(&format!("https://{UI_HOST}/index.html"));
                self.ui = Some(view);
                self.comp.commit();
            }
            id if self.popup_of(id).is_some() => self.popup_ready(id, view),
            SETTINGS_ID => {
                if let Some(s) = &mut self.settings {
                    let _ = view.map_folder(UI_HOST, &self.ui_dir);
                    s.attach(view, &format!("https://{UI_HOST}/settings.html"));
                }
            }
            _ => {
                let card = self.card;
                let active = self.active;
                let field_open = self.field_open;
                let Some(t) = self.tab_mut(id) else { return };
                t.creating = false;
                let _ = view.set_bounds(RECT { left: 0, top: 0, right: card.w, bottom: card.h });
                if t.muted {
                    let _ = view.set_muted(true);
                }
                view.set_page_script(&crate::shield::page_script());
                match std::mem::replace(&mut t.pending, Pending::None) {
                    Pending::Navigate(url) => {
                        let _ = view.navigate(&url);
                        t.loading = true;
                    }
                    Pending::Popup(req) => {
                        let _ = req.fulfill(&view);
                        t.loading = true;
                    }
                    Pending::None => {}
                }
                if id == active {
                    let _ = view.set_visible(true);
                } else {
                    let _ = view.set_memory_low(true);
                }
                t.view = Some(view);
                if id == active && !field_open {
                    self.focus_page();
                }
                self.comp.commit();
                self.ui_dirty = true;
            }
        }
    }

    fn on_view_event(&mut self, id: ViewId, e: ViewEvent) {
        // A web page's own messages: only the class and id names it uses,
        // for your own filters' generic hide rules.
        let page_url = self
            .tab(id)
            .map(|t| t.url.clone())
            .or_else(|| self.popups.iter().find(|p| p.page_id == id).map(|p| p.url.clone()));
        if let Some(url) = &page_url {
            match &e {
                ViewEvent::Message(json) => {
                    if let Ok(v) = serde_json::from_str::<Value>(json) {
                        if v["t"] == "pressed" {
                            if let Some(h) = v["h"].as_str().filter(|h| h.len() < 8192) {
                                self.pressed_link = Some((id, h.to_string()));
                            }
                        } else if v["t"] == "cosmetic" {
                            let list = |k: &str| -> Vec<String> {
                                v[k].as_array()
                                    .map(|a| a.iter().filter_map(|x| x.as_str()).take(5000).map(str::to_string).collect())
                                    .unwrap_or_default()
                            };
                            if let Some(js) = crate::shield::custom_class_ids(url, &list("c"), &list("i")) {
                                if let Some(v) = self.page_view(id) {
                                    let _ = v.eval(&js, |_| {});
                                }
                            }
                        }
                    }
                    return;
                }
                ViewEvent::DocStart => {
                    if let (Some(js), Some(v)) = (crate::shield::custom_cosmetics(url), self.page_view(id)) {
                        let _ = v.eval(&js, |_| {});
                    }
                    return;
                }
                _ => {}
            }
        }
        if let ViewEvent::Message(json) = e {
            if let Ok(v) = serde_json::from_str::<Value>(&json) {
                self.on_message(id, &v);
            }
            return;
        }
        if let ViewEvent::Internal(req) = e {
            self.answer_internal(req);
            return;
        }
        if let Some(i) = self.popup_of(id) {
            self.popup_event(i, e);
            return;
        }
        if id < FIRST_TAB {
            return;
        }
        let active = self.active;
        match e {
            ViewEvent::TitleChanged(title) => {
                let Some(t) = self.tab_mut(id) else { return };
                t.title = title.clone();
                let url = t.url.clone();
                self.history.title(&url, &title);
                if id == active {
                    self.set_window_title();
                }
            }
            ViewEvent::SourceChanged(url) => {
                let Some(t) = self.tab_mut(id) else { return };
                if url.is_empty() || url == "about:blank" {
                    return;
                }
                let changed = history::key_of(&t.recorded) != history::key_of(&url);
                t.url = url.clone();
                if changed {
                    t.recorded = url.clone();
                }
                let title = t.title.clone();
                if changed {
                    self.history.visit(&url, &title);
                    crate::window::schedule_history(self.hwnd);
                }
            }
            ViewEvent::NavList(json) => {
                let Ok(v) = serde_json::from_str::<Value>(&json) else { return };
                let Some(t) = self.tab_mut(id) else { return };
                t.live = v["entries"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|e| LiveEntry {
                                url: e["url"].as_str().unwrap_or("").to_string(),
                                id: e["id"].as_i64().unwrap_or(0),
                                title: e["title"].as_str().unwrap_or("").to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                t.live_at = v["currentIndex"].as_i64().unwrap_or(0).max(0) as usize;
                // Off the view's first page by a new page: the carried
                // forward pages are gone, as a new page drops forward pages.
                if t.live_at > 0 {
                    t.carried.fwd.clear();
                }
                self.session_dirty = true;
                if id == active {
                    self.show_rewind();
                }
            }
            ViewEvent::Loading(on) => {
                let Some(t) = self.tab_mut(id) else { return };
                t.loading = on;
                if !on {
                    if let (Some((x, y)), Some(v)) = (t.scroll.take(), &t.view) {
                        let _ = v.eval(&format!("scrollTo({x}, {y})"), |_| {});
                    }
                    // Debug builds: LULL_PROBE is a script each loaded page
                    // runs, its answer logged, for tests on the hidden desktop.
                    #[cfg(debug_assertions)]
                    if let (Ok(js), Some(v)) = (std::env::var("LULL_PROBE"), &t.view) {
                        let url = t.url.clone();
                        let _ = v.eval(&js, move |r| dlog!("probe {url}: {r}"));
                    }
                    let (url, title) = (t.url.clone(), t.title.clone());
                    self.history.title(&url, &title);
                }
            }
            ViewEvent::History { back, forward } => {
                let Some(t) = self.tab_mut(id) else { return };
                t.back = back;
                t.forward = forward;
                if let Some(v) = &t.view {
                    let _ = v.nav_list(move |json| events::post(AppEvent::View(id, ViewEvent::NavList(json))));
                }
            }
            ViewEvent::Favicon { uri, png } => self.on_favicon(id, &uri, png),
            ViewEvent::Audio(on) => {
                let Some(t) = self.tab_mut(id) else { return };
                t.audible = on;
            }
            ViewEvent::Fullscreen(on) => {
                if id == active {
                    crate::window::set_fullscreen(self.hwnd, on);
                    self.fullscreen = on;
                    self.layout();
                }
            }
            ViewEvent::NewWindow(req) => self.on_new_window(id, req),
            ViewEvent::Crashed => {
                // Its page gone (a crash, or Windows taking back a sleeping
                // tab's memory): the tab keeps its address, its pages either
                // way and its place, and is rebuilt when next shown.
                if self.tab(id).is_none() {
                    return;
                }
                self.unload(id);
                if id == active {
                    self.ensure_view(id);
                }
            }
            ViewEvent::CloseRequested => {
                // A tab a page opened may close itself, as in other browsers.
                if self.tab(id).is_some_and(|t| t.opener.is_some()) {
                    self.close(id);
                }
            }
            ViewEvent::Message(_) | ViewEvent::Cursor(_) | ViewEvent::Internal(_) | ViewEvent::DocStart => {}
        }
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    /// The blocker's settings changed: every tab's pages from now on start
    /// with the new rules. Pages already open change when they load again,
    /// as Settings says.
    /// Build your own filters again from the settings, fetching the lists
    /// that are due (all of them with `force`: Update now).
    fn filters_start(&mut self, force: bool) {
        let on = self.prefs.shield && self.prefs.shield_custom;
        crate::shield::custom::start(
            crate::shield::custom::Inputs {
                on,
                mine: self.prefs.shield_my_filters.clone(),
                lists: self.prefs.shield_lists.clone(),
            },
            force,
            self.hwnd,
        );
        if on {
            self.filters.compiling = true;
            self.filters.trouble = None;
        } else {
            self.filters = Default::default();
        }
        self.push_prefs_to_settings();
    }

    /// The web page view `id`: a tab's or a pop-up window's.
    fn page_view(&self, id: ViewId) -> Option<&View> {
        self.tab(id)
            .and_then(|t| t.view.as_ref())
            .or_else(|| self.popups.iter().find(|p| p.page_id == id).and_then(|p| p.page.as_ref()))
    }

    /// A build of your own filters finished (WM_FILTERS).
    pub fn filters_done(&mut self) {
        let Some((engine, status)) = crate::shield::custom::take() else { return };
        if let Some(engine) = engine {
            crate::shield::set_custom(engine);
        }
        self.filters = status;
        self.push_prefs_to_settings();
    }

    /// Each sleep tick: fetch the lists again once a day.
    pub fn filters_tick(&mut self) {
        if self.prefs.shield
            && self.prefs.shield_custom
            && !self.filters.refreshing
            && !self.filters.compiling
            && crate::shield::custom::due(&self.prefs.shield_lists)
        {
            self.filters_start(false);
        }
    }

    fn shield_changed(&mut self) {
        crate::shield::configure(self.prefs.shield, &self.prefs.shield_paused);
        let script = crate::shield::page_script();
        for t in &self.tabs {
            if let Some(v) = &t.view {
                v.set_page_script(&script);
            }
        }
        for p in &self.popups {
            if let Some(v) = &p.page {
                v.set_page_script(&script);
            }
        }
    }

    /// A lull:// page: lull://memory, or a page saying there is none.
    fn answer_internal(&mut self, req: crate::engine::InternalRequest) {
        let path = req.uri.trim_start_matches("lull://").trim_end_matches('/').to_ascii_lowercase();
        if path == "memory" {
            let counts = crate::memory::TabCounts {
                total: self.tabs.iter().filter(|t| !t.url.is_empty()).count(),
                awake: self.tabs.iter().filter(|t| t.view.is_some()).count(),
                asleep: self.tabs.iter().filter(|t| t.slept).count(),
                unloaded: self.tabs.iter().filter(|t| t.view.is_none() && !t.slept && !t.url.is_empty()).count(),
            };
            self.engine.answer(req, move |procs| crate::memory::page(procs, counts));
        } else {
            let uri = req.uri.clone();
            self.engine.answer(req, move |_| crate::memory::not_found(&uri));
        }
    }

    fn on_favicon(&mut self, id: ViewId, uri: &str, png: Option<Vec<u8>>) {
        let Some(t) = self.tab_mut(id) else { return };
        if uri.is_empty() {
            t.icon.clear();
            return;
        }
        let Some(png) = png else { return };
        let host = address::parts(&t.url).map(|p| p.host.to_ascii_lowercase()).unwrap_or_default();
        let key: String = host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
        if key.is_empty() {
            return;
        }
        let name = format!("{key}.png");
        let path = store::file("Favicons").join(&name);
        let same = std::fs::read(&path).map(|old| old == png).unwrap_or(false);
        if !same {
            let _ = store::write_atomic(&path, &png);
            t.icon_ver += 1;
        }
        t.icon = name;
    }

    fn go_back(&mut self) {
        let id = self.active;
        let Some(t) = self.tab_mut(id) else { return };
        if t.back {
            if let Some(v) = &t.view {
                let _ = v.go_back();
            }
        } else {
            t.walk_carried(true, 1);
        }
    }

    fn go_forward(&mut self) {
        let id = self.active;
        let Some(t) = self.tab_mut(id) else { return };
        if !t.walk_carried(false, 1) {
            if let Some(v) = &t.view {
                let _ = v.go_forward();
            }
        }
    }

    /// Back or Forward held: every page that way, nearest first, each with
    /// its site's icon when Lull has one. The view's own pages go by entry
    /// id; carried ones by how many steps away they are.
    fn show_rewind(&mut self) {
        let Some((back, x, y)) = self.rewind.take() else { return };
        let Some(t) = self.active_tab() else { return };
        let real = |u: &str| !u.is_empty() && u != "about:blank";
        let mut rows: Vec<(String, String, Value)> = Vec::new();
        let at = t.live_at.min(t.live.len());
        if back {
            for e in t.live[..at].iter().rev().filter(|e| real(&e.url)) {
                rows.push((e.url.clone(), e.title.clone(), json!({"entry": e.id})));
            }
            for (k, u) in t.carried.back.iter().rev().enumerate() {
                rows.push((u.clone(), String::new(), json!({"steps": k + 1})));
            }
        } else {
            for (k, u) in t.carried.fwd.iter().enumerate() {
                rows.push((u.clone(), String::new(), json!({"steps": k + 1})));
            }
            for e in t.live.iter().skip(at + 1).filter(|e| real(&e.url)) {
                rows.push((e.url.clone(), e.title.clone(), json!({"entry": e.id})));
            }
        }
        if rows.is_empty() {
            return;
        }
        let folder = store::file("Favicons");
        let items: Vec<Value> = rows
            .into_iter()
            .map(|(url, title, mut how)| {
                let host = address::parts(&url).map(|p| p.host.to_ascii_lowercase()).unwrap_or_default();
                let key: String = host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
                let icon = if !key.is_empty() && folder.join(format!("{key}.png")).exists() {
                    format!("https://{ICON_HOST}/{key}.png")
                } else {
                    String::new()
                };
                let title = Some(title)
                    .filter(|t| !t.is_empty())
                    .or_else(|| self.history.title_of(&url).map(str::to_string))
                    .unwrap_or_else(|| if host.is_empty() { url.clone() } else { host.clone() });
                how["url"] = json!(url);
                how["title"] = json!(title);
                how["icon"] = json!(icon);
                how
            })
            .collect();
        self.post_ui(json!({"t": "rewind", "back": back, "x": x, "y": y, "items": items}));
    }

    fn on_new_window(&mut self, id: ViewId, req: NewWindowRequest) {
        // Search's PopUnders: a tab for another site than the page's, the
        // asking frame's and the pressed link's, opened by a press, is
        // refused and shows in the tab's sign as a refused pop-up does.
        let pressed = self.last_press.is_some_and(|t| t.elapsed().as_millis() < 1000);
        if req.user_initiated && pressed && req.size.is_none() {
            let link = self.pressed_link.as_ref().filter(|(v, _)| *v == id).map(|(_, h)| h.clone());
            if let Some(t) = self.tab_mut(id) {
                if crate::shield::active_on(&t.url)
                    && crate::shield::pop_under(&req.uri, &t.url, req.frame.as_deref(), link.as_deref(), false)
                {
                    dlog!("pop-under refused: {}", req.uri);
                    t.blocked = Some(req.uri.clone());
                    self.ui_dirty = true;
                    return; // dropping req cancels it
                }
            }
        }
        self.open_new_window(id, req);
    }

    fn open_new_window(&mut self, id: ViewId, req: NewWindowRequest) {
        if !req.user_initiated {
            // Pop-up without a click: blocked; the tab shows a sign to open it.
            if let Some(t) = self.tab_mut(id) {
                t.blocked = Some(req.uri.clone());
            }
            return; // dropping req cancels it
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let middle = self.last_middle.map(|t| t.elapsed().as_millis() < 800).unwrap_or(false);
        let front = !(ctrl || middle) || shift;
        // A window the page sizes itself: a small window, unless Settings
        // says tabs, or Ctrl or the middle button asked for a tab.
        if req.size.is_some() && self.prefs.tabs_popup_windows && !(ctrl || middle) {
            self.open_popup(req);
            return;
        }
        let nid = self.add_tab(&req.uri.clone(), Some(id), false);
        if let Some(t) = self.tab_mut(nid) {
            t.pending = Pending::Popup(req);
        }
        if front {
            self.activate(nid);
        }
    }

    // ---- pop-up windows -------------------------------------------------

    /// The pop-up that owns view `id` (its page or its band).
    fn popup_of(&self, id: ViewId) -> Option<usize> {
        self.popups.iter().position(|p| p.page_id == id || p.band_id == id)
    }

    fn open_popup(&mut self, req: NewWindowRequest) {
        let (page_id, band_id) = (self.new_id(), self.new_id());
        let size = req.size;
        let Ok(p) = Popup::open(self.hwnd, size, page_id, band_id, req) else { return };
        let parent = p.hwnd;
        self.popups.push(p);
        for (id, kind) in [(band_id, ViewKind::Ui), (page_id, ViewKind::Page)] {
            let _ = self.engine.create_view(parent, id, kind, Host::Window, self.sink.clone(), move |r| {
                events::post(AppEvent::Ready(id, r))
            });
        }
    }

    fn popup_ready(&mut self, id: ViewId, view: View) {
        let Some(i) = self.popup_of(id) else { return };
        let ui_dir = self.ui_dir.clone();
        let p = &mut self.popups[i];
        if id == p.band_id {
            let _ = view.map_folder(UI_HOST, &ui_dir);
            let _ = view.set_visible(true);
            let _ = view.navigate(&format!("https://{UI_HOST}/popup.html"));
            p.band = Some(view);
        } else {
            view.set_page_script(&crate::shield::page_script());
            if let Some(req) = p.request.take() {
                let _ = req.fulfill(&view);
            }
            let _ = view.set_visible(true);
            let _ = view.focus();
            p.page = Some(view);
        }
        p.fit();
    }

    fn popup_event(&mut self, i: usize, e: ViewEvent) {
        match e {
            ViewEvent::TitleChanged(title) => {
                self.history.title(&self.popups[i].url, &title);
                self.popups[i].title = title;
                self.popups[i].push();
            }
            ViewEvent::SourceChanged(url) if !url.is_empty() && url != "about:blank" => {
                if history::key_of(&self.popups[i].url) != history::key_of(&url) {
                    self.history.visit(&url, &self.popups[i].title);
                    crate::window::schedule_history(self.hwnd);
                }
                self.popups[i].url = url;
                self.popups[i].push();
            }
            ViewEvent::CloseRequested | ViewEvent::Crashed => {
                self.popups.remove(i).close();
            }
            // A link out of a pop-up: a tab in the main window.
            ViewEvent::NewWindow(req) => {
                if req.user_initiated {
                    let url = req.uri.clone();
                    drop(req);
                    let id = self.add_tab(&url, None, true);
                    self.activate(id);
                }
            }
            _ => {}
        }
    }

    /// Shortcuts in a pop-up: Ctrl+W closes it, reload reloads it; the
    /// rest belong to the main window's tabs and do nothing here.
    fn popup_key(&mut self, i: usize, c: Command) {
        let p = &self.popups[i];
        match c {
            Command::CloseTab | Command::CloseWindow => p.door("close"),
            Command::Reload => {
                if let Some(v) = &p.page {
                    let _ = v.reload();
                }
            }
            Command::ReloadHard => {
                if let Some(v) = &p.page {
                    let _ = v.reload_hard();
                }
            }
            Command::Back => {
                if let Some(v) = &p.page {
                    let _ = v.go_back();
                }
            }
            Command::Forward => {
                if let Some(v) = &p.page {
                    let _ = v.go_forward();
                }
            }
            Command::CopyAddress => {
                clip::set_text(p.hwnd, &p.url);
            }
            _ => {}
        }
    }

    pub fn fit_popup(&self, hwnd: HWND) {
        if let Some(p) = self.popups.iter().find(|p| p.hwnd == hwnd) {
            p.fit();
        }
    }


    fn set_window_title(&self) {
        let title = match self.active_tab() {
            Some(t) if !t.url.is_empty() => format!("{} - Lull", t.shown_title()),
            _ => "Lull".into(),
        };
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &windows::core::HSTRING::from(title));
        }
    }

    // ---- commands ---------------------------------------------------------

    pub fn command(&mut self, c: Command) {
        dlog!("command {c:?}");
        let active = self.active;
        match c {
            Command::NewTab => self.new_tab(),
            Command::CloseTab => {
                if self.field_open && !self.prefs.tabs_close_under_field {
                    self.post_ui(json!({"t": "closeField"}));
                    self.field_open = false;
                } else {
                    self.close(active);
                }
            }
            Command::CloseWindow => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Command::ReopenClosed => self.reopen(),
            Command::OpenAddress => {
                let blank = self.active_tab().map(|t| t.blank()).unwrap_or(true);
                self.open_field(if blank { "blank" } else { "page" });
            }
            Command::Back => self.go_back(),
            Command::Forward => self.go_forward(),
            Command::PrevTab => self.step_tab(-1),
            Command::NextTab => self.step_tab(1),
            Command::RecentTab { back } => self.recent_tab(back),
            Command::Reload => {
                if let Some(v) = self.active_view() {
                    let _ = v.reload();
                }
            }
            Command::ReloadHard => {
                if let Some(v) = self.active_view() {
                    let _ = v.reload_hard();
                }
            }
            Command::Stop => {
                if let Some(v) = self.active_view() {
                    let _ = v.stop();
                }
            }
            Command::ToggleLayout => {
                self.prefs.sidebar = !self.prefs.sidebar;
                self.prefs.save();
                self.layout();
                self.push_prefs_to_settings();
            }
            Command::Fold => {
                self.folded = !self.folded;
                self.animate_next = true;
                self.layout();
                self.session_dirty = true;
            }
            Command::Duplicate => self.duplicate(active),
            Command::CopyAddress => {
                if let Some(t) = self.active_tab() {
                    if !t.url.is_empty() {
                        clip::set_text(self.hwnd, &t.url);
                    }
                }
            }
            Command::PasteAndGo => {
                if let Some(text) = clip::get_text(self.hwnd) {
                    let text = text.trim().to_string();
                    if !text.is_empty() {
                        self.open(&text, "here", false);
                    }
                }
            }
            Command::SelectTab(n) => {
                let id = if n >= 8 { self.tabs.last().map(|t| t.id) } else { self.tabs.get(n).map(|t| t.id) };
                if let Some(id) = id {
                    self.activate(id);
                }
            }
            Command::Settings => self.open_settings(),
        }
        self.ui_dirty = true;
    }

    fn open_settings(&mut self) {
        if let Some(s) = &self.settings {
            s.show();
            return;
        }
        match SettingsWindow::open(self.hwnd) {
            Ok(win) => {
                let parent = win.hwnd;
                self.settings = Some(win);
                let _ = self.engine.create_view(parent, SETTINGS_ID, ViewKind::Ui, Host::Window, self.sink.clone(), |r| {
                    events::post(AppEvent::Ready(SETTINGS_ID, r))
                });
            }
            Err(_) => {}
        }
    }

    pub fn fit_settings(&self) {
        if let Some(s) = &self.settings {
            s.fit();
        }
    }

    pub fn focus_settings(&self) {
        if let Some(s) = &self.settings {
            s.focus();
        }
    }

    // ---- messages from Lull's own pages -------------------------------------

    fn on_message(&mut self, from: ViewId, v: &Value) {
        let t = v["t"].as_str().unwrap_or("");
        if t != "regions" && t != "suggest" {
            dlog!("msg {from}: {t}");
        }
        let id = v["id"].as_u64().unwrap_or(self.active);
        let text = v["text"].as_str().unwrap_or("");
        if let Some(i) = self.popup_of(from) {
            match t {
                "ready" => self.popups[i].push(),
                "win" => self.popups[i].door(v["a"].as_str().unwrap_or("")),
                _ => {}
            }
            return;
        }
        if from == SETTINGS_ID {
            match t {
                "ready" => {
                    self.push_prefs_to_settings();
                    self.fit_settings();
                }
                "win" => {
                    if let Some(s) = &self.settings {
                        s.door(v["a"].as_str().unwrap_or(""));
                    }
                }
                "filtersUpdate" => self.filters_start(true),
                "set" => {
                    let key = v["key"].as_str().unwrap_or("");
                    let lists_before = self.prefs.shield_lists.clone();
                    if self.prefs.set(key, v["value"].clone()) {
                        for gone in lists_before.iter().filter(|l| !self.prefs.shield_lists.contains(l)) {
                            crate::shield::custom::forget(gone);
                        }
                        if matches!(key, "shield" | "shield.custom" | "shield.myFilters" | "shield.lists") {
                            self.filters_start(false);
                        }
                        self.prefs.save();
                        // Hide the column: it folds now (and comes out when
                        // turned off); back to the column, it rests that way.
                        if key == "sidebar.hides" || key == "sidebar" {
                            let folded = self.prefs.sidebar && self.prefs.sidebar_hides;
                            if folded != self.folded {
                                self.folded = folded;
                                self.animate_next = key == "sidebar.hides";
                                self.session_dirty = true;
                            }
                        }
                        if key.starts_with("shield") {
                            self.shield_changed();
                        }
                        if key == "look" {
                            if let Some(ui) = &self.ui {
                                let _ = ui.set_color_scheme(&self.prefs.look);
                            }
                            crate::window::set_dark(self.hwnd, &self.prefs.look);
                            if let Some(s) = &self.settings {
                                crate::window::set_dark(s.hwnd, &self.prefs.look);
                            }
                        }
                        self.layout();
                    }
                    self.push_prefs_to_settings();
                }
                _ => {}
            }
            self.ui_dirty = true;
            return;
        }
        match t {
            "log" => {
                dlog!("js: {}", v["text"].as_str().unwrap_or(""));
            }
            "ready" => {
                self.ui_ready = true;
                self.set_window_title();
                if self.active_tab().map(|t| t.blank()).unwrap_or(false) {
                    self.open_field("blank");
                }
            }
            "regions" => self.set_regions(v),
            "go" => {
                let how = v["how"].as_str().unwrap_or("here");
                self.open(text, how, v["shift"].as_bool().unwrap_or(false));
            }
            "suggest" => {
                let items = self.history.suggest(text, 3);
                let completion = History::completion(text.trim(), &items);
                let search = address::url_from(text).is_none() && address::file_url(text).is_none();
                self.post_ui(json!({
                    "t": "suggest", "seq": v["seq"], "items": items,
                    "completion": completion, "search": search,
                    "engine": address::engine_name(&self.prefs.search_engine),
                }));
            }
            "field" => {
                self.field_open = v["open"].as_bool().unwrap_or(false);
                if !self.field_open {
                    self.focus_page();
                }
            }
            "draft" => {
                if let Some(t) = self.tab_mut(id) {
                    t.draft = v["has"].as_bool().unwrap_or(false);
                }
            }
            "newTab" => self.new_tab(),
            "reloadHard" => self.command(Command::ReloadHard),
            "rewind" => {
                self.rewind = Some((
                    v["back"].as_bool().unwrap_or(true),
                    v["x"].as_f64().unwrap_or(0.0),
                    v["y"].as_f64().unwrap_or(0.0),
                ));
                let active = self.active;
                if let Some(view) = self.active_view() {
                    let _ = view.nav_list(move |json| {
                        events::post(AppEvent::View(active, ViewEvent::NavList(json)));
                    });
                } else {
                    self.show_rewind();
                }
            }
            "rewindGo" => {
                let url = v["url"].as_str().unwrap_or("").to_string();
                match v["how"].as_str().unwrap_or("here") {
                    "here" => {
                        let active = self.active;
                        if let Some(entry) = v["entry"].as_i64() {
                            if let Some(view) = self.active_view() {
                                let _ = view.go_to_entry(entry);
                            }
                        } else if let Some(steps) = v["steps"].as_u64() {
                            let back = v["back"].as_bool().unwrap_or(true);
                            let walked = self.tab_mut(active).map(|t| t.walk_carried(back, steps as usize)).unwrap_or(false);
                            if !walked && !url.is_empty() {
                                self.navigate(active, url);
                            }
                        }
                    }
                    how if !url.is_empty() => {
                        let opener = Some(self.active);
                        self.add_tab(&url, opener, how == "new");
                    }
                    _ => {}
                }
            }
            "activate" => self.activate(id),
            "close" => self.close(id),
            "move" => self.move_tab(id, v["to"].as_u64().unwrap_or(0) as usize),
            "duplicate" => self.duplicate(id),
            "reopen" => self.reopen(),
            "closeOthers" => {
                let ids = self.tabs.iter().filter(|t| t.id != id).map(|t| t.id).collect();
                self.activate(id);
                self.close_many(ids);
            }
            "closeAbove" | "closeBelow" => {
                let Some(i) = self.index(id) else { return };
                let ids = if t == "closeAbove" {
                    self.tabs[..i].iter().map(|t| t.id).collect()
                } else {
                    self.tabs[i + 1..].iter().map(|t| t.id).collect()
                };
                self.close_many(ids);
            }
            "mute" => {
                if let Some(t) = self.tab_mut(id) {
                    t.muted = !t.muted;
                    let m = t.muted;
                    if let Some(v) = &t.view {
                        let _ = v.set_muted(m);
                    }
                }
            }
            "rename" => {
                if let Some(t) = self.tab_mut(id) {
                    let n = text.trim();
                    t.name = (!n.is_empty()).then(|| n.to_string());
                }
            }
            "copy" => {
                let kind = v["kind"].as_str().unwrap_or("address");
                if let Some(t) = self.tab(id) {
                    let out = match kind {
                        "clean" => address::clean_link(&t.url),
                        "markdown" => format!("[{}]({})", t.shown_title().replace(']', "\\]"), t.url),
                        _ => t.url.clone(),
                    };
                    if !t.url.is_empty() {
                        clip::set_text(self.hwnd, &out);
                    }
                }
            }
            "cardBlocker" => {
                // The card's Block Ads and Trackers line: the setting for the
                // site and its subdomains, then the page loads again with it.
                let on = v["on"].as_bool().unwrap_or(true);
                let Some(url) = self.tab(id).map(|t| t.url.clone()) else { return };
                let Some(host) = crate::shield::site_of(&url) else { return };
                let mut sites = self.prefs.shield_paused.clone();
                if on {
                    let h = crate::shield::host_of(&url).unwrap_or(host.clone());
                    sites.retain(|p| !(h == *p || (p.contains('.') && h.ends_with(&format!(".{p}")))) && *p != host);
                } else {
                    sites.push(host);
                }
                if self.prefs.set("shield.paused", json!(sites)) {
                    self.prefs.save();
                    self.shield_changed();
                    self.push_prefs_to_settings();
                }
                if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                    let _ = v.reload();
                }
            }
            "openBlocked" => {
                let url = self.tab_mut(id).and_then(|t| t.blocked.take());
                if let Some(url) = url {
                    self.add_tab(&url, Some(id), true);
                }
            }
            "dismissBlocked" => {
                if let Some(t) = self.tab_mut(id) {
                    t.blocked = None;
                }
            }
            "escapeBlank" => {
                if self.tabs.len() > 1 && self.active_tab().map(|t| t.blank()).unwrap_or(false) {
                    let back = self.mru.iter().copied().find(|&x| x != self.active);
                    let me = self.active;
                    if let Some(b) = back {
                        self.activate(b);
                    }
                    self.close(me);
                }
            }
            "back" => self.command(Command::Back),
            "forward" => self.command(Command::Forward),
            "reload" => self.command(Command::Reload),
            "stop" => self.command(Command::Stop),
            "fold" => self.command(Command::Fold),
            "toggleLayout" => self.command(Command::ToggleLayout),
            "settings" => self.open_settings(),
            "sidebarWidth" => {
                if let Some(w) = v["w"].as_f64() {
                    self.prefs.sidebar_width = w.clamp(120.0, 440.0);
                    if v["done"].as_bool().unwrap_or(false) {
                        self.prefs.save();
                        self.push_prefs_to_settings();
                    }
                    self.layout();
                }
            }
            "focusPage" => self.focus_page(),
            _ => {}
        }
        self.ui_dirty = true;
    }

    fn set_regions(&mut self, v: &Value) {
        let s = self.scale;
        let rect = |r: &Value| -> Option<Rect> {
            let f = |k: &str| r[k].as_f64().map(|x| (x as f32 * s).round() as i32);
            Some(Rect { x: f("x")?, y: f("y")?, w: f("w")?, h: f("h")? })
        };
        let list = |k: &str| -> Vec<Rect> { v[k].as_array().map(|a| a.iter().filter_map(rect).collect()).unwrap_or_default() };
        self.regions = Regions {
            drag: list("drag"),
            nodrag: list("nodrag"),
            min: rect(&v["min"]),
            max: rect(&v["max"]),
            close: rect(&v["close"]),
            capture: list("capture"),
            full: v["full"].as_bool().unwrap_or(false),
        };
    }

    fn post_ui(&self, v: Value) {
        if let Some(ui) = &self.ui {
            let _ = ui.post_json(&v.to_string());
        }
    }

    fn push_prefs_to_settings(&self) {
        if let Some(s) = &self.settings {
            let engines: Vec<Value> =
                address::ENGINES.iter().map(|e| json!({"key": e.0, "name": e.1})).collect();
            s.post(&json!({"t": "prefs", "prefs": self.prefs, "engines": engines, "filters": self.filters}).to_string());
        }
    }

    /// What the site card says about a tab's page: the site as a person says
    /// it, whether the connection is private (null: not a web page), and the
    /// host the blocker line is about with whether blocking is on there
    /// (null: no blocker line).
    fn site_card(&self, t: &Tab) -> Option<Value> {
        if t.url.is_empty() || t.blank() {
            return None;
        }
        let lower = t.url.to_ascii_lowercase();
        let web = lower.starts_with("http://") || lower.starts_with("https://");
        let name = match crate::shield::host_of(&t.url) {
            Some(h) if web => h.strip_prefix("www.").map(str::to_string).unwrap_or(h),
            _ if lower.starts_with("file:") => "File".to_string(),
            _ => t.url.split(':').next().unwrap_or("").to_string(),
        };
        let secure = web.then(|| lower.starts_with("https://") || address::at_rest(&t.url).is_some_and(|r| !r.insecure));
        let blocker = if web && self.prefs.shield { crate::shield::site_of(&t.url) } else { None };
        Some(json!({
            "name": name,
            "secure": secure,
            "blocker": blocker,
            "blocking": crate::shield::active_on(&t.url),
        }))
    }

    fn push_state(&self) {
        if !self.ui_ready {
            return;
        }
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "title": t.shown_title(),
                    "url": t.url,
                    "edit": if t.url.is_empty() { String::new() } else { address::editable(&t.url) },
                    "rest": if self.prefs.tabs_address { address::at_rest(&t.url) } else { None },
                    "icon": if t.icon.is_empty() { String::new() } else { format!("https://{ICON_HOST}/{}?v={}", t.icon, t.icon_ver) },
                    "letter": t.letter(),
                    "loading": t.loading && t.view.is_some(),
                    "asleep": (t.view.is_none() && !t.creating && !t.url.is_empty()),
                    "blank": t.blank(),
                    "muted": t.muted,
                    "audible": t.audible,
                    "blocked": t.blocked,
                    "named": t.name.is_some(),
                })
            })
            .collect();
        let s = self.scale.max(0.01);
        let c = self.card;
        let hl = self.hole;
        let active = self.active_tab();
        let state = json!({
            "t": "state",
            "tabs": tabs,
            "active": self.active,
            "back": active.map(|t| t.can_back()).unwrap_or(false),
            "forward": active.map(|t| t.can_forward()).unwrap_or(false),
            "prefs": self.prefs,
            "folded": self.folded,
            "anim": if self.anim.is_some() { FOLD_MS } else { 0.0 },
            "fullscreen": self.fullscreen,
            "maximized": unsafe { IsZoomed(self.hwnd) }.as_bool(),
            "card": {"x": c.x as f32 / s, "y": c.y as f32 / s, "w": c.w as f32 / s, "h": c.h as f32 / s},
            "hole": {"x": hl.x as f32 / s, "y": hl.y as f32 / s, "w": hl.w as f32 / s, "h": hl.h as f32 / s},
            "engine": address::engine_name(&self.prefs.search_engine),
            "canReopen": !self.closed.is_empty(),
            "site": active.and_then(|t| self.site_card(t)),
        });
        let _ = self.ui.as_ref().map(|ui| ui.post_json(&state.to_string()));
    }

    // ---- saving -----------------------------------------------------------

    pub fn save_session(&self) {
        let tabs: Vec<SavedTab> = self
            .tabs
            .iter()
            .filter(|t| !t.url.is_empty())
            .map(|t| SavedTab {
                url: t.url.clone(),
                title: t.title.clone(),
                name: t.name.clone(),
                muted: t.muted,
                touched: t.touched,
                icon: t.icon.clone(),
                back: t.trail().back,
                forward: t.trail().fwd,
            })
            .collect();
        let active = self
            .tabs
            .iter()
            .filter(|t| !t.url.is_empty())
            .position(|t| t.id == self.active)
            .map(|i| i as i64)
            .unwrap_or(-1);
        Session { tabs, active, folded: self.folded }.save();
    }

    pub fn save_history(&mut self) {
        self.history.save();
    }

    /// Before the window goes: write everything and close every view.
    pub fn shutdown(&mut self) {
        self.save_session();
        self.history.save();
        if let Some(s) = self.settings.take() {
            s.close();
        }
        for t in &mut self.tabs {
            t.view = None;
            t.pending = Pending::None;
        }
        self.ui = None;
    }
}
