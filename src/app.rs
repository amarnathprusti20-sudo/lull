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

use crate::pins::{self, FeedItem, PinDef, PinFolder};
use crate::session::TabGroup;
use crate::split::{self, Seam, Split};
use crate::spaces::{self, Space};
use crate::{
    address, clip,
    curtain::{self, Curtain, Veil},
    engine::{Compositor, Engine, Host, Layer, NewWindowRequest, Profile, Sink, View, ViewEvent, ViewId, ViewKind},
    events::{self, AppEvent},
    history::{self, History},
    prefs::Prefs,
    session::{SavedTab, Session},
    popup::Popup,
    settings::SettingsWindow,
    shortcuts::Command,
    store, switcher, ui_files,
};

pub const UI_ID: ViewId = 0;
pub const SETTINGS_ID: ViewId = 1;
const FIRST_TAB: ViewId = 100;
const UI_HOST: &str = "lull.example";
const ICON_HOST: &str = "lull-icons.example";
const MOST_CLOSED: usize = 25;
/// Reading mode's extraction script and sheet, from Search (MIT, see
/// LICENSE-Search).
/// A page's own icon links, as JSON.
const ICON_LINKS_JS: &str = "JSON.stringify([...document.querySelectorAll('link[rel~=icon i],link[rel=\"shortcut icon\" i],link[rel=apple-touch-icon i]')].map(l=>l.href))";

/// Floating video, from Search's Float.swift (see src/page/float).
const FLOAT_WATCH: &str = include_str!("page/float/float-watch.js");
const FORMS: &str = include_str!("page/forms.js");
/// The "Add to Lull" button on extension store pages.
const STORE: &str = include_str!("page/store.js");
/// lull://extensions: one search for Firefox Add-ons and the Chrome Web Store.
const ADDONS: &str = include_str!("../ui/addons.html");
const FLOAT_REAL: &str = include_str!("page/float/float-real.js");
const FLOAT_ON: &str = include_str!("page/float/float-on.js");
const FLOAT_OFF: &str = include_str!("page/float/float-off.js");
const FLOAT_GONE: &str = include_str!("page/float/float-gone.js");
const FLOAT_TOGGLE: &str = include_str!("page/float/float-toggle.js");

const READER_JS: &str = include_str!("page/reader.js");
const READER_CSS: &str = include_str!("page/reader.css");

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
    /// The page has been stripped back to its article (reading mode).
    reader: bool,
    /// A small picture of its page, taken as it last left the screen, for
    /// the card on hover (data: address). Kept while it sleeps.
    picture: String,
    /// An icon from another site waiting for its page to load, to be
    /// checked against the page's own links then: (address, icon, page).
    icon_check: Option<(String, Vec<u8>, String)>,
    /// The page has a sign-in Lull has accounts for: their names, for the
    /// sign-in card. Gone with the next document.
    pw_fill: Vec<String>,
    /// The account last filled on this tab and its site: a sign-in in two
    /// steps (the account, then the password) offers it first on the second.
    pw_chosen: Option<(String, String)>,
    /// A password just sent from this tab, waiting on Save, Not now or
    /// Never here: (site, account, password, an update of a kept one).
    /// In memory only.
    pw_offer: Option<(String, String, String, bool)>,
    /// Reading mode was asked for and its script hasn't answered yet.
    reading: bool,
    /// A private tab: the number of its in-memory store, shared with the tabs
    /// and windows it opens. Nothing of it is written down.
    private: Option<u32>,
    /// A private tab's icon, kept in memory as a data: address.
    icon_inline: String,
    /// Pinned: what makes it a pin (pins.json).
    pin: Option<PinDef>,
    /// The tab group it is in.
    group: Option<String>,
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
    /// As session.json keeps it.
    fn saved(&self) -> SavedTab {
        SavedTab {
            pin: self.pin.as_ref().map(|p| p.letter.clone()),
            pin_id: self.pin.as_ref().map(|p| p.id.clone()),
            home: self.pin.as_ref().map(|p| p.home.clone()),
            group_id: self.group.clone(),
            url: self.url.clone(),
            title: self.title.clone(),
            name: self.name.clone(),
            muted: self.muted,
            touched: self.touched,
            icon: self.icon.clone(),
            back: self.trail().back,
            forward: self.trail().fwd,
        }
    }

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
            reader: false,
            picture: String::new(),
            icon_check: None,
            pw_fill: Vec::new(),
            pw_chosen: None,
            pw_offer: None,
            reading: false,
            private: None,
            icon_inline: String::new(),
            pin: None,
            group: None,
        }
    }

    fn blank(&self) -> bool {
        self.url.is_empty() && self.view.is_none() && !self.creating
    }

    fn shown_title(&self) -> String {
        if let Some(n) = &self.name {
            return n.clone();
        }
        // A pin's title is its own, whatever page it shows.
        if let Some(p) = self.pin.as_ref().filter(|p| p.titled == Some(true) && !p.title.is_empty()) {
            return p.name.clone().unwrap_or_else(|| p.title.clone());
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
    /// The tab group it was in: Ctrl+Shift+T puts it back there.
    group: Option<String>,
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
    /// What is hidden on each site (hidden.json).
    curtain: Curtain,
    /// The tab being pointed at with Ctrl+Shift+H.
    picking: Option<ViewId>,
    /// The list of what is hidden on this site is up (Ctrl+Shift+U).
    reviewing: bool,
    /// The last private store handed out.
    last_private: u32,
    /// What private tabs took off their page, for that page only.
    passing: std::collections::BTreeMap<ViewId, Vec<Veil>>,
    /// Every space (spaces.json), and the one on screen.
    spaces: Vec<Space>,
    /// Every profile, and the one on screen (Search's Profiles).
    profiles: Vec<crate::profiles::Profile>,
    profile: String,
    /// The space each profile was last in, to go back to it.
    profile_last: std::collections::HashMap<String, String>,
    space: String,
    /// The rows of the spaces not on screen that have been visited: their
    /// tabs keep their pages until they sleep as any background tab does.
    parked: std::collections::HashMap<String, Parked>,
    /// Every space's pins and pin folders, as pins.json and pin-folders.json
    /// hold them; the space on screen's pins live in its tabs.
    pins: std::collections::BTreeMap<String, Vec<PinDef>>,
    folders: std::collections::BTreeMap<String, Vec<PinFolder>>,
    /// Minutes the sleep sweep has run (it runs once a minute).
    sweeps: u64,
    /// The space on screen's tab groups.
    groups: Vec<TabGroup>,
    /// The space on screen's splits.
    splits: Vec<Split>,
    /// The floating video's window, and the tab it came from.
    floater: Option<crate::floater::Floater>,
    /// Every space's tabs side by side over the page (Search's spread).
    spread: bool,
    /// The profile's bookmarks, and whether their panel is open.
    bookmarks: Vec<crate::bookmarks::Bookmark>,
    bookmarks_open: bool,
    /// A bookmark the panel opens on, to name it or file it.
    bookmark_card: Option<String>,
    /// The folder a new bookmark went into last (Search's lastFolder).
    bookmark_folder: Option<String>,
    /// Windows Hello asked, for Settings: (ticket, site, account, copy).
    hello_waiting: Option<(u64, String, String, bool)>,
    hello_ticket: u64,
    /// Sync: who was seen in the folder at the last pass, when, and why not.
    sync_others: Vec<String>,
    sync_last: f64,
    sync_problem: Option<String>,
    /// Pages that asked which extensions Lull has: the store pages and lull://extensions.
    ext_watchers: Vec<ViewId>,
    /// Extensions: Lull's list, the stores loaded this run (and a page view
    /// in each), icons as data: addresses, and Settings' line about them.
    extensions: Vec<crate::extensions::Ext>,
    ext_stores: std::collections::HashSet<String>,
    ext_views: std::collections::HashMap<String, ViewId>,
    ext_icons: std::collections::HashMap<String, String>,
    ext_busy: bool,
    ext_note: Option<String>,
}

/// Posted when live folders' feeds have been fetched.
pub const WM_FEEDS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 8;
/// An extension package fetched on its thread (EXT_JOBS holds it).
pub const WM_EXT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 11;

type ExtJob = Result<(Vec<u8>, String, Option<String>), String>;
static EXT_JOBS: std::sync::Mutex<Vec<ExtJob>> = std::sync::Mutex::new(Vec::new());

/// An import finished on its thread (IMPORTS holds it).
pub const WM_IMPORT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 10;

pub struct Imported {
    name: String,
    found: crate::import::Found,
    passwords: usize,
}

static IMPORTS: std::sync::Mutex<Vec<Imported>> = std::sync::Mutex::new(Vec::new());

/// Feeds fetched off the window's thread: folder id and its posts.
static FEEDS: std::sync::Mutex<Vec<(String, Vec<(String, String)>)>> = std::sync::Mutex::new(Vec::new());

/// A space's row while another is on screen.
struct Parked {
    tabs: Vec<Tab>,
    active: ViewId,
    mru: Vec<ViewId>,
    groups: Vec<TabGroup>,
    splits: Vec<Split>,
}

impl App {
    pub fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let prefs = Prefs::load();
        crate::shield::configure(prefs.shield, &prefs.shield_paused);
        spaces::sweep(&store::file("WebView2"));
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
            curtain: Curtain::load(),
            picking: None,
            reviewing: false,
            last_private: 0,
            passing: Default::default(),
            spaces: Vec::new(),
            profiles: Vec::new(),
            profile: crate::profiles::PERSONAL_ID.to_string(),
            profile_last: std::collections::HashMap::new(),
            space: spaces::FIRST_ID.to_string(),
            parked: Default::default(),
            pins: pins::read_pins(),
            folders: pins::read_folders(),
            sweeps: 0,
            groups: Vec::new(),
            splits: Vec::new(),
            floater: None,
            spread: false,
            bookmarks: Vec::new(),
            bookmarks_open: false,
            bookmark_card: None,
            bookmark_folder: None,
            hello_waiting: None,
            hello_ticket: 0,
            sync_others: Vec::new(),
            sync_last: 0.0,
            sync_problem: None,
            ext_watchers: Vec::new(),
            extensions: crate::extensions::read(),
            ext_stores: Default::default(),
            ext_views: Default::default(),
            ext_icons: Default::default(),
            ext_busy: false,
            ext_note: None,
        };
        app.restore();
        app.refresh_feeds();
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

    /// A tab of any space: the one on screen first, then the parked ones.
    fn tab(&self, id: ViewId) -> Option<&Tab> {
        self.tabs
            .iter()
            .find(|t| t.id == id)
            .or_else(|| self.parked.values().flat_map(|p| p.tabs.iter()).find(|t| t.id == id))
    }

    fn tab_mut(&mut self, id: ViewId) -> Option<&mut Tab> {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            return Some(&mut self.tabs[i]);
        }
        self.parked.values_mut().flat_map(|p| p.tabs.iter_mut()).find(|t| t.id == id)
    }

    fn active_tab(&self) -> Option<&Tab> {
        self.tab(self.active)
    }

    fn active_view(&self) -> Option<&View> {
        self.active_tab().and_then(|t| t.view.as_ref())
    }

    fn restore(&mut self) {
        self.spaces = spaces::read();
        self.profiles = crate::profiles::read();
        // A space of a profile that has gone is Personal's again.
        let known: Vec<String> = self.profiles.iter().map(|p| p.id.to_ascii_uppercase()).collect();
        for s in &mut self.spaces {
            if !known.contains(&s.profile()) {
                s.rest.remove("profile");
            }
        }
        let session = Session::load().unwrap_or_default();
        if let Some(s) = session.space.as_deref().and_then(|s| self.spaces.iter().find(|x| x.id == s)) {
            self.space = s.id.clone();
            self.profile = s.profile();
            if !crate::profiles::is_personal(&self.profile) {
                self.history = history::History::load_from(&crate::profiles::history_file(&self.profile));
            }
        }
        self.folded = session.folded;
        // Asked to stay out of the way: the column starts folded.
        if self.prefs.sidebar && self.prefs.sidebar_hides {
            self.folded = true;
        }
        let id = self.space.clone();
        let fresh = self.prefs.start_fresh;
        self.load_row(&id, fresh);
        self.bookmarks = crate::bookmarks::read(&self.profile);
        self.sync_soon();
    }

    /// Whether a space is in the profile on screen.
    fn in_profile(&self, s: &Space) -> bool {
        s.profile().eq_ignore_ascii_case(&self.profile)
    }

    fn current_space(&self) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == self.space)
    }

    /// Space `id`'s row, from its file, into self.tabs.
    fn load_row(&mut self, space: &str, fresh: bool) {
        let session = Session::load_space(space).unwrap_or_default();
        let defs = self.pins.get(space).cloned().unwrap_or_default();
        self.groups = session.groups.clone().unwrap_or_default();
        let mut placed: Vec<String> = Vec::new();
        // The id each saved tab got, by its place in the file (0 for none).
        let mut loaded: Vec<ViewId> = vec![0; session.tabs.len()];
        for (i, saved) in session.tabs.iter().enumerate() {
            if saved.url.is_empty() || saved.url == "about:blank" {
                continue;
            }
            let def = saved
                .pin_id
                .as_ref()
                .and_then(|p| defs.iter().find(|d| d.id.eq_ignore_ascii_case(p)))
                .filter(|d| !placed.contains(&d.id));
            if fresh && saved.name.is_none() && def.is_none() && saved.group_id.is_none() {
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
            loaded[i] = id;
            if let Some(d) = def {
                placed.push(d.id.clone());
                t.pin = Some(d.clone());
            } else {
                t.group = saved.group_id.clone().filter(|g| session.groups.iter().flatten().any(|x| x.id == *g));
            }
            self.tabs.push(t);
            if !fresh && i as i64 == session.active {
                self.active = id;
            }
        }
        // Pins with no tab in this file: at their pinned page, not loaded.
        for d in defs.iter().filter(|d| !placed.contains(&d.id)) {
            let id = self.new_id();
            let mut t = Tab::new(id, &d.home);
            t.recorded = d.home.clone();
            t.title = d.name.clone().unwrap_or_else(|| d.title.clone());
            t.pin = Some(d.clone());
            self.tabs.push(t);
        }
        // The pins first, in their order: the squares, then the rows.
        let rank = |t: &Tab| match &t.pin {
            Some(p) => (if p.row() { 1 } else { 0 }, defs.iter().position(|d| d.id == p.id).unwrap_or(0)),
            None => (2, 0),
        };
        self.tabs.sort_by_key(rank);
        // Splits: their pages by place among the tabs that were saved, which
        // are the tabs loaded from the file, in the file's order.
        self.splits = session
            .splits
            .iter()
            .filter_map(|sp| Split::from_saved(sp, &loaded))
            .filter(|sp| sp.tabs.iter().all(|t| self.tabs.iter().any(|x| x.id == *t && x.private.is_none())))
            .collect();
        {
            let mut taken: Vec<ViewId> = Vec::new();
            self.splits.retain(|sp| {
                let free = sp.tabs.iter().all(|t| !taken.contains(t));
                taken.extend(&sp.tabs);
                free
            });
        }
        if fresh || session.active < 0 || self.index(self.active).is_none() {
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

    // ---- floating video (after Search's Float.swift) ----------------------

    /// A page left said whether it had a video to float. Still away from
    /// it, and nothing floating yet: the page into the little window.
    fn float_answer(&mut self, id: ViewId, json: &str) {
        let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        if v["floating"].as_bool() != Some(true) {
            return;
        }
        let back = self.shown_pages().contains(&id) || self.floater.is_some() || self.tab(id).and_then(|t| t.view.as_ref()).is_none();
        if back {
            // Come back already, or another is floating: the page as it was.
            if !self.floater.as_ref().map(|f| f.tab == id).unwrap_or(false) {
                if let Some(view) = self.tab(id).and_then(|t| t.view.as_ref()) {
                    let _ = view.eval(FLOAT_OFF, |_| {});
                }
            }
            return;
        }
        let aspect = v["alone"].as_array().and_then(|a| Some(a.get(2)?.as_f64()? / a.get(3)?.as_f64()?)).unwrap_or(16.0 / 9.0);
        let Ok(f) = crate::floater::Floater::open(self.hwnd, id, aspect) else { return };
        let (w, h) = f.size();
        if let Some(view) = self.tab(id).and_then(|t| t.view.as_ref()) {
            if view.rehost(f.hwnd, Some(&f.visual)).is_err() {
                let _ = view.eval(FLOAT_OFF, |_| {});
                f.close();
                return;
            }
            let _ = view.place_at(0, 0, w, h);
            let _ = view.set_visible(true);
            let _ = view.set_memory_low(false);
        }
        f.commit();
        self.floater = Some(f);
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(self.hwnd), crate::window::TIMER_FLOAT, 1000, None);
        }
    }

    /// The video back in its tab: the page laid out as it was, the little
    /// window gone. `hidden`: left out of sight (closed, or its video gone).
    fn land(&mut self, hidden: bool) {
        let Some(f) = self.floater.take() else { return };
        let card = self.card;
        if let Some(view) = self.tab(f.tab).and_then(|t| t.view.as_ref()) {
            let _ = view.rehost(self.hwnd, None);
            let _ = view.eval(FLOAT_OFF, |_| {});
            let _ = view.place_at(0, 0, card.w, card.h);
            if hidden {
                let _ = view.set_visible(false);
                let _ = view.set_memory_low(true);
            }
        }
        f.close();
        self.place_pages();
        self.comp.commit();
    }

    fn float_act(&mut self, a: crate::floater::FloatAct) {
        use crate::floater::FloatAct;
        let Some(tab) = self.floater.as_ref().map(|f| f.tab) else { return };
        let view = || self.tab(tab).and_then(|t| t.view.as_ref());
        match a {
            FloatAct::Return => {
                self.activate(tab);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(self.hwnd);
                }
            }
            FloatAct::Toggle => {
                if let Some(v) = view() {
                    let _ = v.eval(FLOAT_TOGGLE, |_| {});
                }
            }
            FloatAct::Skip(n) => {
                if let Some(v) = view() {
                    let js = format!("(function(){{var v=document.querySelector('[data-office-float]')||document.querySelector('video');if(!v)return false;v.currentTime=Math.max(0,v.currentTime+({n}));return true}})()");
                    let _ = v.eval(&js, |_| {});
                }
            }
            FloatAct::Close => {
                if let Some(v) = view() {
                    let _ = v.eval("(function(){var v=document.querySelector('[data-office-float]')||document.querySelector('video');if(v)v.pause();return true})()", |_| {});
                }
                self.land(true);
            }
            FloatAct::Resized => {
                if let Some(f) = &self.floater {
                    let (w, h) = f.size();
                    if let Some(v) = view() {
                        let _ = v.place_at(0, 0, w, h);
                    }
                    f.commit();
                }
            }
        }
    }

    /// A picture of the pages on screen in a moment, once they have drawn.
    fn picture_soon(&self) {
        if self.prefs.pins_preview {
            unsafe {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(self.hwnd), crate::window::TIMER_PICTURE, 1200, None);
            }
        }
    }

    /// The pages on screen, pictured for the card on hover (Search keeps a
    /// picture of a page for when it is not drawn): a page out of sight is
    /// not drawn and can't be pictured, so this is done while it is shown.
    /// Never a private page, nor a blank one; only pins unless every tab
    /// has the card.
    pub fn take_pictures(&mut self) {
        let s = self.scale.max(0.01) as f64;
        for id in self.shown_pages() {
            let Some(t) = self.tab(id) else { continue };
            if t.private.is_some() || t.blank() || (t.pin.is_none() && !self.prefs.tabs_preview) {
                continue;
            }
            let Some(v) = t.view.as_ref() else { continue };
            let (w, h) = ((self.card.w as f64 / s) as i32, (self.card.h as f64 / s) as i32);
            let _ = v.picture(w.max(1), h.max(1), 260.0 / w.max(1) as f64, move |data| events::post(AppEvent::Picture(id, data)));
        }
    }

    /// Every second while it floats: whether its video has gone.
    pub fn float_tick(&mut self) -> bool {
        let Some(tab) = self.floater.as_ref().map(|f| f.tab) else { return false };
        if let Some(v) = self.tab(tab).and_then(|t| t.view.as_ref()) {
            let _ = v.eval(FLOAT_GONE, move |json| {
                if json == "true" {
                    events::post(AppEvent::Float(crate::floater::FloatAct::Close));
                }
            });
        }
        true
    }

    // ---- split view (after Search's Split.swift) --------------------------

    fn split_of(&self, id: ViewId) -> Option<&Split> {
        self.splits.iter().find(|s| s.contains(id))
    }

    fn active_split(&self) -> Option<&Split> {
        self.split_of(self.active)
    }

    /// The pages on screen: the split's, or the one tab.
    fn shown_pages(&self) -> Vec<ViewId> {
        self.active_split().map(|s| s.tabs.clone()).unwrap_or_else(|| vec![self.active])
    }

    /// The pages' gap, and the least a page may be, in physical pixels.
    fn gutter(&self) -> f64 {
        (6.0 * self.scale as f64).round()
    }

    fn least(&self) -> f64 {
        (160.0 * self.scale as f64).round()
    }

    /// Where each page of the split on screen goes, inside the card.
    fn page_rects(&self) -> Vec<(ViewId, RECT)> {
        let c = self.card;
        match self.active_split() {
            Some(sp) => {
                let (pages, _) = sp.geometry(c.w as f64, c.h as f64, self.gutter(), self.least());
                sp.tabs
                    .iter()
                    .zip(pages)
                    .map(|(&id, r)| {
                        let (x, y) = (r.x.round() as i32, r.y.round() as i32);
                        (id, RECT { left: x, top: y, right: x + r.w.round() as i32, bottom: y + r.h.round() as i32 })
                    })
                    .collect()
            }
            None => vec![(self.active, RECT { left: 0, top: 0, right: c.w, bottom: c.h })],
        }
    }

    /// Every page on screen where its place is; a page alone fills the card.
    fn place_pages(&self) {
        let c = self.card;
        if self.active_split().is_none() {
            if let Some(v) = self.active_view() {
                let _ = v.place_at(0, 0, c.w, c.h);
            }
        } else {
            for (id, r) in self.page_rects() {
                if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                    let _ = v.place_at(r.left, r.top, r.right - r.left, r.bottom - r.top);
                }
            }
        }
        self.comp.commit();
    }

    fn after_split(&mut self) {
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    /// Ctrl+Alt+N: on a page alone, an empty page beside it, with the
    /// address field; on a split, the split taken apart, every page kept.
    fn split_key(&mut self) {
        let a = self.active;
        if let Some(i) = self.splits.iter().position(|s| s.contains(a)) {
            let gone = self.splits.remove(i);
            for t in gone.tabs.into_iter().filter(|t| *t != a) {
                if let Some(v) = self.tab(t).and_then(|t| t.view.as_ref()) {
                    let _ = v.set_visible(false);
                }
            }
            self.place_pages();
            self.after_split();
            return;
        }
        self.split_add(None, false);
    }

    /// Tab `id` (or a new empty page) beside the page with the keys: a new
    /// split of the two, or a page more in the split on screen, while it
    /// has room. Its tabs sit together in the row.
    fn split_add(&mut self, id: Option<ViewId>, stacked: bool) {
        let a = self.active;
        if self.tab(a).map(|t| t.pin.is_some()).unwrap_or(true) {
            return;
        }
        if self.active_split().map(|s| s.full()).unwrap_or(false) {
            self.notice("Split View holds four pages at most");
            return;
        }
        let other = match id {
            Some(o) if o != a && self.index(o).is_some() => {
                if self.tab(o).map(|t| t.pin.is_some()).unwrap_or(true) {
                    return;
                }
                self.leave_split(o);
                o
            }
            Some(_) => return,
            None => {
                let at = self.index(a).map(|i| i + 1).unwrap_or(self.tabs.len());
                let nid = self.new_id();
                let mut t = Tab::new(nid, "");
                t.private = self.tab(a).and_then(|t| t.private);
                t.group = self.tab(a).and_then(|t| t.group.clone());
                self.tabs.insert(at, t);
                nid
            }
        };
        match self.splits.iter_mut().find(|s| s.contains(a)) {
            Some(sp) => sp.insert(other, a, stacked),
            None => self.splits.push(Split::new(vec![a, other], Some(other))),
        }
        // The split's tabs together in the row, where its first one is.
        if let Some(sp) = self.split_of(a).cloned() {
            let first = sp.tabs.iter().filter_map(|t| self.index(*t)).min().unwrap_or(0);
            let mut taken: Vec<Tab> = Vec::new();
            for t in &sp.tabs {
                if let Some(i) = self.index(*t) {
                    taken.push(self.tabs.remove(i));
                }
            }
            let at = first.min(self.tabs.len());
            for (k, t) in taken.into_iter().enumerate() {
                self.tabs.insert(at + k, t);
            }
        }
        self.activate(other);
        self.after_split();
    }

    /// A page out of its split; a split left with one page is no more.
    fn leave_split(&mut self, id: ViewId) {
        let Some(i) = self.splits.iter().position(|s| s.contains(id)) else { return };
        let keeps = self.splits[i].remove(id);
        if id != self.active {
            if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                let _ = v.set_visible(false);
            }
        }
        if !keeps {
            let gone = self.splits.remove(i);
            for t in gone.tabs.into_iter().filter(|t| *t != self.active) {
                if let Some(v) = self.tab(t).and_then(|t| t.view.as_ref()) {
                    let _ = v.set_visible(false);
                }
            }
        }
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    // ---- tab groups (after Search's TabGroups.swift) ---------------------

    /// Groups with no tab left go.
    fn drop_empty_groups(&mut self) {
        let tabs = &self.tabs;
        self.groups.retain(|g| tabs.iter().any(|t| t.group.as_ref() == Some(&g.id)));
    }

    /// Put tab `id` at the end of group `gid`'s run, joining it.
    fn join_group(&mut self, id: ViewId, gid: &str) {
        let Some(i) = self.index(id) else { return };
        if self.tabs[i].pin.is_some() {
            return;
        }
        let mut t = self.tabs.remove(i);
        t.group = Some(gid.to_string());
        let end = self.tabs.iter().rposition(|x| x.group.as_deref() == Some(gid)).map(|e| e + 1);
        let at = end.unwrap_or(i.min(self.tabs.len())).max(self.pin_count());
        self.tabs.insert(at, t);
    }

    fn group_message(&mut self, kind: &str, v: &Value) {
        let id = v["id"].as_u64().map(|i| i as ViewId);
        let gid = v["group"].as_str().map(str::to_string);
        match kind {
            // A new group holding the tab (and the others asked for).
            "groupNew" => {
                let Some(id) = id else { return };
                let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Group").chars().take(60).collect();
                let g = TabGroup { id: spaces::new_id(), name, collapsed: false, colour: None };
                let gid = g.id.clone();
                self.groups.push(g);
                self.join_group(id, &gid);
            }
            "groupJoin" => {
                if let (Some(id), Some(g)) = (id, gid.filter(|g| self.groups.iter().any(|x| x.id == *g))) {
                    self.join_group(id, &g);
                }
            }
            "groupLeave" => {
                let Some(id) = id else { return };
                let Some(i) = self.index(id) else { return };
                let Some(g) = self.tabs[i].group.take() else { return };
                // Out of the run: just after its group's last tab.
                let t = self.tabs.remove(i);
                let at = self.tabs.iter().rposition(|x| x.group.as_ref() == Some(&g)).map(|e| e + 1).unwrap_or(i);
                self.tabs.insert(at.min(self.tabs.len()), t);
            }
            "groupEdit" => {
                let Some(g) = gid.and_then(|g| self.groups.iter_mut().find(|x| x.id == g)) else { return };
                if let Some(name) = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
                    g.name = name.chars().take(60).collect();
                }
                if let Some(c) = v["collapsed"].as_bool() {
                    g.collapsed = c;
                }
                if v.get("colour").is_some() {
                    g.colour = v["colour"].as_i64().filter(|c| (1..spaces::COLOUR_NAMES.len() as i64).contains(c));
                }
                // Folded with the tab on screen in it: the next tab not in it.
                let (gid, folded) = (g.id.clone(), g.collapsed);
                if folded && self.active_tab().and_then(|t| t.group.clone()).as_deref() == Some(&gid) {
                    if let Some(n) = self.mru.iter().copied().find(|m| self.tabs.iter().any(|t| t.id == *m && t.group.as_deref() != Some(&gid))) {
                        self.activate(n);
                    }
                }
            }
            "groupUngroup" => {
                let Some(g) = gid else { return };
                for t in &mut self.tabs {
                    if t.group.as_ref() == Some(&g) {
                        t.group = None;
                    }
                }
            }
            "groupClose" => {
                let Some(g) = gid else { return };
                let ids: Vec<ViewId> = self.tabs.iter().filter(|t| t.group.as_ref() == Some(&g)).map(|t| t.id).collect();
                self.close_many(ids);
            }
            _ => {}
        }
        self.drop_empty_groups();
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    // ---- pins (after Search's Pins.swift and PinFolders.swift) ------------

    /// The space on screen's pins, from its tabs, kept and written.
    fn save_pins(&mut self) {
        let defs: Vec<PinDef> = self.tabs.iter().filter_map(|t| t.pin.clone()).collect();
        self.pins.insert(self.space.clone(), defs);
        pins::write_pins(&self.pins);
        self.session_dirty = true;
        self.ui_dirty = true;
        self.sync_soon();
    }

    fn space_folders(&mut self) -> &mut Vec<PinFolder> {
        self.folders.entry(self.space.clone()).or_default()
    }

    fn save_folders(&mut self) {
        pins::write_folders(&self.folders);
        self.ui_dirty = true;
        self.sync_soon();
    }

    /// Squares first, then rows; each in the order they were.
    fn arrange_pins(&mut self) {
        self.tabs.sort_by_key(|t| match &t.pin {
            Some(p) if !p.row() => 0,
            Some(_) => 1,
            None => 2,
        });
    }

    fn pin(&mut self, id: ViewId) {
        let Some(i) = self.index(id) else { return };
        let t = &self.tabs[i];
        if t.pin.is_some() || t.url.is_empty() || t.private.is_some() {
            return;
        }
        let host = address::parts(&t.url).map(|p| p.host.trim_start_matches("www.").to_string()).unwrap_or_default();
        let letter = host.chars().next().or_else(|| t.title.chars().next()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "•".into());
        let def = PinDef {
            id: spaces::new_id(),
            letter,
            home: t.url.clone(),
            title: t.title.clone(),
            name: t.name.clone(),
            listed: None,
            folder: None,
            titled: Some(true),
            rest: Default::default(),
        };
        let mut t = self.tabs.remove(i);
        t.pin = Some(def);
        // At the end of the squares.
        let at = self.tabs.iter().take_while(|t| t.pin.as_ref().map(|p| !p.row()).unwrap_or(false)).count();
        self.tabs.insert(at, t);
        self.save_pins();
    }

    fn unpin(&mut self, id: ViewId) {
        let Some(i) = self.index(id) else { return };
        if self.tabs[i].pin.is_none() {
            return;
        }
        let mut t = self.tabs.remove(i);
        t.pin = None;
        let at = self.pin_count();
        self.tabs.insert(at, t);
        self.save_pins();
    }

    /// Ctrl+W on a pin: it keeps its place and its address; what the page
    /// held is let go.
    fn rest_pin(&mut self, id: ViewId) {
        if id == self.active {
            let next = self
                .mru
                .iter()
                .copied()
                .find(|&m| m != id && self.index(m).is_some())
                .or_else(|| self.tabs.iter().find(|t| t.id != id).map(|t| t.id));
            match next {
                Some(n) => self.activate(n),
                None => {
                    let at = self.tabs.len();
                    let nid = self.new_id();
                    self.tabs.insert(at, Tab::new(nid, ""));
                    self.activate(nid);
                }
            }
        }
        self.unload(id);
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    /// Back to the page it was pinned at.
    fn pin_home(&mut self, id: ViewId) {
        let Some(home) = self.tab(id).and_then(|t| t.pin.as_ref()).map(|p| p.home.clone()) else { return };
        self.activate(id);
        self.navigate(id, home);
    }

    /// Edits to a pin from its menu: square or row, the folder it is in,
    /// its pinned page set to where it is now, a place earlier or later.
    fn pin_edit(&mut self, id: ViewId, v: &Value) {
        let Some(i) = self.index(id) else { return };
        let url = self.tabs[i].url.clone();
        let title = self.tabs[i].title.clone();
        let folders: Vec<String> = self.space_folders().iter().filter(|f| f.feed.is_none()).map(|f| f.id.clone()).collect();
        let Some(p) = self.tabs[i].pin.as_mut() else { return };
        if let Some(row) = v["row"].as_bool() {
            p.listed = row.then_some(true);
            if !row {
                p.folder = None;
            }
        }
        if v.get("folder").is_some() {
            p.folder = v["folder"].as_str().filter(|f| folders.iter().any(|x| x == f)).map(str::to_string);
            if p.folder.is_some() {
                p.listed = Some(true);
            }
        }
        if v["here"].as_bool() == Some(true) && !url.is_empty() {
            p.home = url;
            p.title = title;
        }
        if let Some(by) = v["by"].as_i64() {
            let row = p.row();
            let j = i as i64 + by;
            if j >= 0 && (j as usize) < self.tabs.len() && self.tabs[j as usize].pin.as_ref().map(|q| q.row() == row).unwrap_or(false) {
                self.tabs.swap(i, j as usize);
            }
        }
        self.arrange_pins();
        self.save_pins();
    }

    fn folder_new(&mut self, name: &str, parent: Option<String>, feed: Option<String>) {
        let parent = parent.filter(|p| {
            let list = self.folders.get(&self.space).cloned().unwrap_or_default();
            list.iter().any(|f| f.id == *p && f.feed.is_none()) && pins::depth(&list, p) < pins::MAX_DEPTH
        });
        let feed = feed.map(|f| f.trim().to_string()).filter(|f| f.starts_with("https://"));
        let id = spaces::new_id();
        let name = if name.trim().is_empty() { if feed.is_some() { "Live Folder" } else { "Folder" } } else { name.trim() };
        self.space_folders().push(PinFolder { id: id.clone(), name: name.chars().take(60).collect(), parent, collapsed: false, feed: feed.clone(), items: feed.as_ref().map(|_| Vec::new()) });
        self.save_folders();
        if feed.is_some() {
            self.refresh_feeds();
        }
    }

    fn folder_edit(&mut self, id: &str, v: &Value) {
        let Some(f) = self.space_folders().iter_mut().find(|f| f.id == id) else { return };
        if let Some(name) = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
            f.name = name.chars().take(60).collect();
        }
        if let Some(c) = v["collapsed"].as_bool() {
            f.collapsed = c;
        }
        if v.get("parent").is_some() {
            let to = v["parent"].as_str().map(str::to_string);
            let list = self.folders.get(&self.space).cloned().unwrap_or_default();
            // Never into itself or a folder inside it, never too deep.
            let below = pins::within(&list, id);
            let room = |p: &String| pins::depth(&list, p) + subtree_height(&list, id) <= pins::MAX_DEPTH;
            if to.as_ref().map(|p| !below.contains(p) && list.iter().any(|f| f.id == *p && f.feed.is_none()) && room(p)).unwrap_or(true) {
                if let Some(f) = self.space_folders().iter_mut().find(|f| f.id == id) {
                    f.parent = to;
                }
            }
        }
        self.save_folders();
    }

    /// A folder gone: what it held moves up to where it was.
    fn folder_delete(&mut self, id: &str) {
        let list = self.space_folders();
        let Some(gone) = list.iter().position(|f| f.id == id).map(|i| list.remove(i)) else { return };
        for f in list.iter_mut().filter(|f| f.parent.as_deref() == Some(id)) {
            f.parent = gone.parent.clone();
        }
        for t in &mut self.tabs {
            if let Some(p) = t.pin.as_mut().filter(|p| p.folder.as_deref() == Some(id)) {
                p.folder = gone.parent.clone();
            }
        }
        self.save_folders();
        self.save_pins();
    }

    /// Fetch every live folder's feed, off the window's thread.
    pub fn refresh_feeds(&self) {
        let feeds: Vec<(String, String)> = self
            .folders
            .values()
            .flatten()
            .filter_map(|f| f.feed.clone().map(|u| (f.id.clone(), u)))
            .collect();
        if feeds.is_empty() {
            return;
        }
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            for (id, url) in feeds {
                let Ok(bytes) = crate::shield::custom::fetch(&url) else { continue };
                let posts = pins::parse_feed(&String::from_utf8_lossy(&bytes));
                if !posts.is_empty() {
                    FEEDS.lock().unwrap().push((id, posts));
                }
            }
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(HWND(hwnd as *mut _)),
                    WM_FEEDS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    pub fn feeds_done(&mut self) {
        let got: Vec<_> = std::mem::take(&mut *FEEDS.lock().unwrap());
        if got.is_empty() {
            return;
        }
        for (id, posts) in got {
            for f in self.folders.values_mut().flatten().filter(|f| f.id == id) {
                let old = f.items.take().unwrap_or_default();
                f.items = Some(
                    posts
                        .iter()
                        .map(|(title, link)| FeedItem {
                            // A post keeps its id across fetches.
                            id: old.iter().find(|o| o.link == *link).map(|o| o.id.clone()).unwrap_or_else(spaces::new_id),
                            title: title.clone(),
                            link: link.clone(),
                        })
                        .collect(),
                );
            }
        }
        self.save_folders();
    }

    // ---- spaces (after Search's Spaces.swift) -----------------------------

    /// The WebView2 profile of the space on screen, if it keeps its own
    /// cookies and sign-ins.
    fn space_profile(&self) -> Option<Profile> {
        self.current_space().and_then(|s| s.profile_name(&self.profiles)).map(|name| Profile { name, private: false })
    }

    // ---- profiles (after Search's Profiles.swift) --------------------------

    /// Go to a profile: the space it was last in, or its home.
    fn profile_go(&mut self, id: &str) {
        let Some(p) = self.profiles.iter().find(|p| p.id.eq_ignore_ascii_case(id)).cloned() else { return };
        if p.id.eq_ignore_ascii_case(&self.profile) {
            return;
        }
        let mine = |s: &str| self.spaces.iter().any(|x| x.id == s && x.profile().eq_ignore_ascii_case(&p.id));
        let to = self
            .profile_last
            .get(&p.id.to_ascii_uppercase())
            .filter(|s| mine(s))
            .cloned()
            .or_else(|| mine(&p.home).then(|| p.home.clone()))
            .or_else(|| self.spaces.iter().find(|x| x.profile().eq_ignore_ascii_case(&p.id)).map(|x| x.id.clone()));
        if let Some(to) = to {
            self.switch_space(&to);
        }
    }

    /// A new profile and its first space, which shares the profile's own
    /// store: signed out of everything, with nothing in its history.
    fn profile_new(&mut self, name: &str) {
        let name: String = name.trim().chars().take(60).collect();
        if name.is_empty() {
            return;
        }
        let id = spaces::new_id();
        let space = Space {
            id: spaces::new_id(),
            name: name.clone(),
            colour: 0,
            icon: Some("house".into()),
            shares_sign_ins: Some(true),
            rest: [("profile".to_string(), json!(id))].into_iter().collect(),
        };
        self.profiles.push(crate::profiles::Profile { id: id.clone(), name, home: space.id.clone(), rest: Default::default() });
        crate::profiles::write(&self.profiles);
        self.spaces.push(space);
        spaces::write(&self.spaces);
        self.sync_soon();
        self.profile_go(&id);
        self.ui_dirty = true;
    }

    fn profile_rename(&mut self, id: &str, name: &str) {
        let name: String = name.trim().chars().take(60).collect();
        if let (false, Some(p)) = (name.is_empty(), self.profiles.iter_mut().find(|p| p.id.eq_ignore_ascii_case(id))) {
            p.name = name;
            crate::profiles::write(&self.profiles);
            self.ui_dirty = true;
        }
    }

    /// A profile and all it holds, gone: its spaces with their tabs and
    /// pins, its cookies and sign-ins (erased at the next start) and its
    /// history. Personal stays.
    fn profile_delete(&mut self, id: &str) {
        if crate::profiles::is_personal(id) || !self.profiles.iter().any(|p| p.id.eq_ignore_ascii_case(id)) {
            return;
        }
        if self.profile.eq_ignore_ascii_case(id) {
            self.profile_go(crate::profiles::PERSONAL_ID);
        }
        let gone: Vec<Space> = self.spaces.iter().filter(|s| s.profile().eq_ignore_ascii_case(id)).cloned().collect();
        for s in &gone {
            if let Some(row) = self.parked.remove(&s.id) {
                drop(row);
            }
            Session::erase_space(&s.id);
            if s.owns_store_in(&self.profiles) {
                if let Some(name) = s.profile_name(&self.profiles) {
                    spaces::erase_later(&name);
                }
            }
            self.pins.remove(&s.id);
            self.folders.remove(&s.id);
            self.profile_last.remove(&s.id);
        }
        pins::write_pins(&self.pins);
        pins::write_folders(&self.folders);
        self.spaces.retain(|s| !s.profile().eq_ignore_ascii_case(id));
        spaces::write(&self.spaces);
        self.sync_soon();
        if let Some(store) = crate::profiles::store_name(id) {
            spaces::erase_later(&store);
        }
        let _ = std::fs::remove_file(crate::store::file(&crate::profiles::history_file(id)));
        let _ = std::fs::remove_file(crate::store::file(&crate::bookmarks::file_of(id)));
        self.profiles.retain(|p| !p.id.eq_ignore_ascii_case(id));
        crate::profiles::write(&self.profiles);
        self.prefs.spaces_links_rules.retain(|r| gone.iter().all(|s| s.id != r.space));
        self.prefs.save();
        self.session_dirty = true;
        self.ui_dirty = true;
    }

    // ---- passwords (after Search's Vault.swift and Forms.swift) --------------

    /// The page's sign-in script: a sign-in box focused (offer the accounts
    /// kept for the site) or a password sent (offer to keep it). The site is
    /// always the tab's own address, never what the page says.
    fn password_message(&mut self, id: ViewId, url: String, v: &Value) {
        if !self.prefs.passwords_offer {
            return;
        }
        let Some(site) = crate::vault::site_of(&url) else { return };
        let Some(t) = self.tab(id) else { return };
        let private = t.private.is_some();
        if v["t"] == "pwFocus" {
            let mut accounts: Vec<String> = crate::vault::accounts(&site).into_iter().map(|e| e.account).collect();
            if let Some(t) = self.tab_mut(id) {
                // The password step of a two-step sign-in: the account just
                // chosen on the step before comes first.
                if let Some((_, a)) = t.pw_chosen.as_ref().filter(|(s, _)| *s == site) {
                    if let Some(i) = accounts.iter().position(|x| x == a) {
                        let a = accounts.remove(i);
                        accounts.insert(0, a);
                    }
                }
                t.pw_fill = accounts;
            }
        } else {
            let pass = v["pass"].as_str().unwrap_or("");
            let user = v["user"].as_str().unwrap_or("").trim().chars().take(300).collect::<String>();
            if pass.is_empty() || pass.len() > 2000 || private || crate::vault::never().contains(&site) {
                return;
            }
            let kept = crate::vault::get(&site, &user);
            if kept.as_deref() == Some(pass) {
                return;
            }
            let changed = kept.is_some();
            if let Some(t) = self.tab_mut(id) {
                t.pw_offer = Some((site, user, pass.to_string(), changed));
                t.pw_fill.clear();
            }
        }
        self.ui_dirty = true;
    }

    fn password_answer(&mut self, t: &str, v: &Value) {
        let id = self.active;
        match t {
            "pwFillGo" => {
                let account = v["account"].as_str().unwrap_or("").to_string();
                let Some(tab) = self.tab(id) else { return };
                let Some(site) = crate::vault::site_of(&tab.url) else { return };
                if !tab.pw_fill.contains(&account) {
                    return;
                }
                if let Some(pass) = crate::vault::get(&site, &account) {
                    let js = format!(
                        "window.__lullForms && window.__lullForms.fill({}, {})",
                        serde_json::to_string(&account).unwrap_or_default(),
                        serde_json::to_string(&pass).unwrap_or_default()
                    );
                    if let Some(view) = self.page_view(id) {
                        let _ = view.eval(&js, |_| {});
                    }
                    self.focus_page();
                }
                if let Some(tab) = self.tab_mut(id) {
                    tab.pw_fill.clear();
                    tab.pw_chosen = Some((site_of_tab_or_empty(&tab.url), account));
                }
            }
            "pwFillAway" => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.pw_fill.clear();
                }
            }
            _ => {
                let Some(offer) = self.tab_mut(id).and_then(|tab| tab.pw_offer.take()) else { return };
                let (site, user, pass, _) = offer;
                match t {
                    "pwKeep" => {
                        crate::vault::save(&site, &user, &pass);
                    }
                    "pwNever" => {
                        let mut never = crate::vault::never();
                        if !never.contains(&site) {
                            never.push(site);
                            crate::vault::set_never(&never);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.ui_dirty = true;
    }

    /// Settings › Passwords: every kept site and account, never a secret.
    fn push_passwords(&self) {
        if let Some(s) = &self.settings {
            let list = crate::vault::list();
            s.post(&json!({"t": "passwords", "list": list, "never": crate::vault::never()}).to_string());
        }
    }

    /// Settings asked to show or copy a password: Windows Hello first.
    fn password_reveal(&mut self, v: &Value, copy: bool) {
        let site = v["site"].as_str().unwrap_or("").to_string();
        let account = v["account"].as_str().unwrap_or("").to_string();
        let Some(owner) = self.settings.as_ref().map(|s| s.hwnd()) else { return };
        self.hello_ticket += 1;
        let ticket = self.hello_ticket;
        self.hello_waiting = Some((ticket, site, account, copy));
        crate::hello::ask(owner, self.hwnd, "Lull wants to show a saved password", ticket);
    }

    pub fn hello_done(&mut self) {
        let answers: Vec<(u64, bool)> = std::mem::take(&mut *crate::hello::ANSWERS.lock().unwrap());
        for (ticket, ok) in answers {
            let Some((want, site, account, copy)) = self.hello_waiting.clone() else { continue };
            if want != ticket {
                continue;
            }
            self.hello_waiting = None;
            let Some(s) = &self.settings else { continue };
            if !ok {
                s.post(&json!({"t": "passwordShown", "site": site, "account": account, "refused": true}).to_string());
                continue;
            }
            let pass = crate::vault::get(&site, &account).unwrap_or_default();
            if copy {
                crate::clip::set_text(s.hwnd(), &pass);
                s.post(&json!({"t": "passwordShown", "site": site, "account": account, "copied": true}).to_string());
            } else {
                s.post(&json!({"t": "passwordShown", "site": site, "account": account, "password": pass}).to_string());
            }
        }
    }

    // ---- import (after Search's Import.swift) --------------------------------

    fn push_import_sources(&self) {
        if let Some(s) = &self.settings {
            let sources = crate::import::sources();
            s.post(&json!({"t": "importSources", "sources": sources}).to_string());
        }
    }

    /// Reads another browser's things off the window's thread; passwords go
    /// straight into the vault there, bookmarks and history come back to
    /// import_done.
    fn import_start(&mut self, v: &Value) {
        let name = v["source"].as_str().unwrap_or("").to_string();
        let profile = v["profile"].as_str().unwrap_or("").to_string();
        let Some(source) = crate::import::sources().into_iter().find(|s| s.name == name) else { return };
        if !source.profiles.iter().any(|(d, _)| *d == profile) {
            return;
        }
        let want = crate::import::Want {
            bookmarks: v["bookmarks"].as_bool().unwrap_or(false),
            history: v["history"].as_bool().unwrap_or(false),
            passwords: v["passwords"].as_bool().unwrap_or(false),
        };
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut found = crate::import::read(&source, &profile, &want);
            let kept = std::mem::take(&mut found.passwords).into_iter().filter(|(s, u, p)| crate::vault::save(s, u, p)).count();
            IMPORTS.lock().unwrap().push(Imported { name: source.name.clone(), found, passwords: kept });
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), WM_IMPORT, WPARAM(0), LPARAM(0));
            }
        });
    }

    /// A bookmarks .html or a passwords .csv picked in Settings.
    fn import_file(&mut self, kind: &str, v: &Value) {
        let Some(owner) = self.settings.as_ref().map(|s| s.hwnd()) else { return };
        let path = if cfg!(debug_assertions) && v["path"].is_string() {
            v["path"].as_str().map(str::to_string)
        } else if kind == "passwords" {
            crate::window::pick_file(owner, "Choose a passwords file", "Passwords (*.csv)", "*.csv")
        } else {
            crate::window::pick_file(owner, "Choose a bookmarks file", "Bookmarks (*.html; *.htm)", "*.html;*.htm")
        };
        let Some(path) = path else { return };
        let Ok(bytes) = std::fs::read(&path) else { return };
        let text = String::from_utf8_lossy(&bytes);
        let mut found = crate::import::Found::default();
        let mut passwords = 0;
        if kind == "passwords" {
            passwords = crate::import::passwords_csv(&text).into_iter().filter(|(s, u, p)| crate::vault::save(s, u, p)).count();
        } else {
            found.bookmarks = crate::import::bookmarks_html(&text);
        }
        let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
        IMPORTS.lock().unwrap().push(Imported { name: if kind == "passwords" { name } else { "Imported".into() }, found, passwords });
        self.import_done();
    }

    pub fn import_done(&mut self) {
        let got: Vec<Imported> = std::mem::take(&mut *IMPORTS.lock().unwrap());
        for im in got {
            let mut bookmarks = 0;
            if !im.found.bookmarks.is_empty() {
                // Into an empty list as they are; else into a folder named
                // for where they came from, joining what came before.
                if self.bookmarks.is_empty() {
                    bookmarks = crate::bookmarks::sites(&im.found.bookmarks).len();
                    self.bookmarks = im.found.bookmarks;
                } else {
                    bookmarks = crate::bookmarks::merge(&mut self.bookmarks, vec![crate::bookmarks::Bookmark::folder(&im.name, im.found.bookmarks)]);
                }
                self.save_bookmarks();
            }
            let history = if im.found.history.is_empty() { 0 } else { self.history.import(im.found.history) };
            if history > 0 {
                self.history.save();
            }
            if let Some(s) = &self.settings {
                s.post(&json!({"t": "imported", "name": im.name, "bookmarks": bookmarks, "history": history, "passwords": im.passwords, "sealed": im.found.sealed}).to_string());
            }
            self.push_passwords();
        }
    }

    // ---- extensions (Milestone 6; after Search's Extensions.swift) ------------

    /// The store a new page view is in: "" for the main one, else its
    /// WebView2 profile's name. None for a private tab (no extensions there,
    /// as in Chrome) and, with Settings › Extensions everywhere off, for any
    /// store but the main one.
    fn ext_store_of(&self, id: ViewId) -> Option<String> {
        let t = self.tab(id)?;
        if t.private.is_some() {
            return None;
        }
        match self.space_profile() {
            None => Some(String::new()),
            Some(_) if !self.prefs.extensions_everywhere => None,
            Some(p) => Some(p.name),
        }
    }

    /// A page view is ready: the first in its store this run makes the
    /// store's extensions match Lull's list.
    fn ext_view_ready(&mut self, id: ViewId) {
        let Some(store) = self.ext_store_of(id) else { return };
        if !self.ext_stores.insert(store.clone()) {
            return;
        }
        self.ext_views.insert(store.clone(), id);
        if let Some(v) = self.page_view(id) {
            let s = store.clone();
            let _ = v.extensions(move |list| events::post(AppEvent::ExtList(id, s, list)));
        }
    }

    /// What a store has, against what Lull wants: missing ones added, ones
    /// no longer wanted removed, each one on or off as it should be.
    pub fn ext_reconcile(&mut self, view: ViewId, store: String, have: Vec<(String, String, bool)>) {
        let Some(v) = self.page_view(view) else {
            self.ext_stores.remove(&store);
            return;
        };
        let wanted_ids: Vec<String> = self.extensions.iter().map(|e| e.id.clone()).filter(|i| !i.is_empty()).collect();
        for (id, _, _) in have.iter().filter(|(id, ..)| !wanted_ids.contains(id)) {
            let _ = v.extension_set(id, None);
        }
        for e in &self.extensions {
            match have.iter().find(|(id, ..)| *id == e.id && !e.id.is_empty()) {
                Some((id, _, on)) => {
                    if *on != e.enabled {
                        let _ = v.extension_set(id, Some(e.enabled));
                    }
                }
                None => {
                    let (key, s) = (e.key.clone(), store.clone());
                    let folder = e.folder().to_string_lossy().into_owned();
                    let _ = v.add_extension(&folder, move |r| events::post(AppEvent::ExtAdded(view, s, key, r)));
                }
            }
        }
    }

    pub fn ext_added(&mut self, view: ViewId, store: String, key: String, result: Result<String, String>) {
        let Some(i) = self.extensions.iter().position(|e| e.key == key) else { return };
        match result {
            Ok(id) => {
                let enabled = self.extensions[i].enabled;
                if self.extensions[i].id != id {
                    self.extensions[i].id = id.clone();
                    crate::extensions::write(&self.extensions);
                }
                if !enabled {
                    if let Some(v) = self.page_view(view) {
                        let _ = v.extension_set(&id, Some(false));
                    }
                }
            }
            Err(why) => {
                self.ext_note = Some(format!("{} couldn't be loaded{}: {why}", self.extensions[i].name, if store.is_empty() { String::new() } else { " in a space with its own sign-ins".into() }));
            }
        }
        self.ui_dirty = true;
        self.push_extensions();
    }

    /// lull://extensions in a new tab in front.
    fn ext_find(&mut self) {
        let id = self.add_tab("lull://extensions", None, true);
        self.activate(id);
        self.ui_dirty = true;
    }

    /// The same change in every store opened this run.
    fn ext_everywhere(&self, id: &str, enable: Option<bool>) {
        for view in self.ext_views.values() {
            if let Some(v) = self.page_view(*view) {
                let _ = v.extension_set(id, enable);
            }
        }
    }

    /// A newly installed extension, into every store opened this run.
    fn ext_load_everywhere(&mut self, key: &str) {
        let Some(e) = self.extensions.iter().find(|e| e.key == key) else { return };
        let folder = e.folder().to_string_lossy().into_owned();
        let views: Vec<(String, ViewId)> = self.ext_views.iter().map(|(s, v)| (s.clone(), *v)).collect();
        let mut loaded = false;
        for (store, view) in views {
            if let Some(v) = self.page_view(view) {
                let k = key.to_string();
                let s = store.clone();
                loaded |= v.add_extension(&folder, move |r| events::post(AppEvent::ExtAdded(view, s, k, r))).is_ok();
            }
        }
        if !loaded {
            // No page open yet: the next page's store takes it.
            self.ext_stores.clear();
            self.ext_views.clear();
        }
    }

    fn push_extensions(&self) {
        if let Some(s) = &self.settings {
            let list: Vec<Value> = self
                .extensions
                .iter()
                .map(|e| {
                    let mut v = json!(e);
                    v["iconData"] = json!(self.ext_icons.get(&e.key));
                    v
                })
                .collect();
            s.post(&json!({"t": "extensions", "list": list, "busy": self.ext_busy, "note": self.ext_note}).to_string());
        }
    }

    /// Each extension's icon read once, as a data: address.
    fn ext_fill_icons(&mut self) {
        for e in &self.extensions {
            if !self.ext_icons.contains_key(&e.key) {
                let data = crate::extensions::icon_data(e).unwrap_or_default();
                self.ext_icons.insert(e.key.clone(), data);
            }
        }
    }

    /// For the More menu: each enabled extension's name, icon, whether
    /// it is pinned and has a popup.
    fn ext_state(&self) -> Value {
        let out: Vec<Value> = self
            .extensions
            .iter()
            .filter(|e| e.enabled)
            .map(|e| {
                let icon = self.ext_icons.get(&e.key).filter(|d| !d.is_empty());
                json!({"key": e.key, "name": e.name, "icon": icon, "pinned": e.pinned, "popup": e.popup.is_some(), "ready": !e.id.is_empty()})
            })
            .collect();
        Value::Array(out)
    }

    /// An extension's button pressed: its popup in a small window, in the
    /// store of the tab in front.
    fn ext_press(&mut self, key: &str) {
        let Some(e) = self.extensions.iter().find(|e| e.key == key) else { return };
        if e.id.is_empty() {
            self.ext_note = Some(format!("{} is still loading", e.name));
            return;
        }
        let page = e.popup.clone().unwrap_or_else(|| "".into());
        if page.is_empty() {
            return;
        }
        let url = format!("chrome-extension://{}/{}", e.id, page);
        let private = None;
        let (page_id, band_id) = (self.new_id(), self.new_id());
        let Ok(mut p) = Popup::open(self.hwnd, Some((380, 560)), page_id, band_id, None, &url) else { return };
        p.private = private;
        let parent = p.hwnd;
        self.popups.push(p);
        let space = self.space_profile().filter(|_| self.prefs.extensions_everywhere);
        for (id, kind) in [(band_id, ViewKind::Ui), (page_id, ViewKind::Page)] {
            let profile = if kind == ViewKind::Page { space.clone() } else { None };
            let _ = self.engine.create_view_in(profile.as_ref(), parent, id, kind, Host::Window, self.sink.clone(), move |r| {
                events::post(AppEvent::Ready(id, r))
            });
        }
    }

    /// Settings › Extensions asked to add one: a store link (fetched on a
    /// thread), a package file, or an unpacked folder.
    fn ext_install(&mut self, v: &Value) {
        let owner = self.settings.as_ref().map(|s| s.hwnd()).unwrap_or(self.hwnd);
        let hwnd = self.hwnd.0 as isize;
        match v["how"].as_str().unwrap_or("") {
            "link" => {
                let Some(w) = crate::extensions::wanted(v["text"].as_str().unwrap_or("")) else {
                    self.ext_note = Some("That isn't a Chrome Web Store, Edge Add-ons or Firefox Add-ons link".into());
                    self.ext_tell_pages(true);
                    return self.push_extensions();
                };
                self.ext_busy = true;
                self.ext_note = None;
                std::thread::spawn(move || {
                    let firefox = matches!(w, crate::extensions::Wanted::Firefox(_));
                    let from = match &w {
                        crate::extensions::Wanted::Chrome(id) => id.clone(),
                        crate::extensions::Wanted::Firefox(s) => s.clone(),
                    };
                    let job = crate::extensions::fetch(&w).map(|bytes| (bytes, if firefox { "firefox" } else { "chrome" }.to_string(), Some(from)));
                    EXT_JOBS.lock().unwrap().push(job);
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), WM_EXT, WPARAM(0), LPARAM(0));
                    }
                });
            }
            "file" => {
                let path = if cfg!(debug_assertions) && v["path"].is_string() {
                    v["path"].as_str().map(str::to_string)
                } else {
                    crate::window::pick_file(owner, "Choose an extension package", "Extensions (*.crx; *.zip; *.xpi)", "*.crx;*.zip;*.xpi")
                };
                let Some(path) = path else { return };
                let firefox = path.to_ascii_lowercase().ends_with(".xpi");
                let job = std::fs::read(&path).map_err(|e| e.to_string()).map(|b| (b, if firefox { "firefox" } else { "file" }.to_string(), None));
                EXT_JOBS.lock().unwrap().push(job);
                self.ext_jobs_done();
            }
            "folder" => {
                let path = if cfg!(debug_assertions) && v["path"].is_string() {
                    v["path"].as_str().map(str::to_string)
                } else {
                    crate::window::pick_folder(owner, "Choose an unpacked extension's folder (with its manifest.json)")
                };
                let Some(path) = path else { return };
                let folder = std::path::PathBuf::from(&path);
                if !folder.join("manifest.json").exists() {
                    self.ext_note = Some("That folder has no manifest.json".into());
                    return self.push_extensions();
                }
                if let Some(old) = self.extensions.iter().position(|e| e.source == "folder" && e.from.as_deref() == Some(path.as_str())) {
                    let gone = self.extensions.remove(old);
                    self.ext_everywhere(&gone.id, None);
                }
                let report = crate::extensions::check(&folder, false);
                let key = crate::extensions::new_key(folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().as_str());
                if let Some(e) = crate::extensions::describe(&folder, &key, "folder", Some(path.clone()), report) {
                    self.ext_note = Some(format!("Added {}", e.name));
                    self.extensions.push(e);
                    crate::extensions::write(&self.extensions);
                    self.ext_load_everywhere(&key);
                }
                self.ui_dirty = true;
                self.push_extensions();
            }
            _ => {}
        }
        self.push_extensions();
    }

    /// "Add to Lull" from lull://extensions or a store page, or a page
    /// asking which extensions Lull has.
    fn ext_page_message(&mut self, view: ViewId, v: &Value) {
        if !self.ext_watchers.contains(&view) {
            self.ext_watchers.push(view);
        }
        if v["t"] == "extAdd" {
            let link = v["link"].as_str().unwrap_or("").chars().take(300).collect::<String>();
            if crate::extensions::wanted(&link).is_none() {
                return self.ext_tell_pages(true);
            }
            self.notice("Adding the extension…");
            self.ext_install(&json!({"how": "link", "text": link}));
        } else {
            self.ext_tell_pages(false);
        }
    }

    /// The store pages and lull://extensions, told what Lull has now.
    fn ext_tell_pages(&mut self, failed: bool) {
        let ids = |src: &str| -> Vec<String> { self.extensions.iter().filter(|e| e.source == src).filter_map(|e| e.from.clone()).collect() };
        let msg = json!({"t": "extHave", "chrome": ids("chrome"), "firefox": ids("firefox"), "failed": failed}).to_string();
        let mut alive = Vec::new();
        for view in std::mem::take(&mut self.ext_watchers) {
            if let Some(v) = self.page_view(view) {
                let _ = v.post_json(&msg);
                alive.push(view);
            }
        }
        self.ext_watchers = alive;
    }

    /// Packages fetched or read: unpacked, converted, checked and loaded.
    pub fn ext_jobs_done(&mut self) {
        let jobs: Vec<_> = std::mem::take(&mut *EXT_JOBS.lock().unwrap());
        let had = jobs.len();
        let before = self.extensions.len();
        self.ext_jobs_run(jobs);
        if had > 0 {
            if let Some(note) = self.ext_note.clone() {
                self.notice(&note);
            }
            let failed = self.extensions.len() == before && self.ext_note.as_deref().is_some_and(|n| n.starts_with("Not added"));
            self.ext_tell_pages(failed);
        }
    }

    fn ext_jobs_run(&mut self, jobs: Vec<ExtJob>) {
        for job in jobs {
            self.ext_busy = false;
            let (bytes, source, from) = match job {
                Ok(j) => j,
                Err(why) => {
                    self.ext_note = Some(format!("Not added: {why}"));
                    continue;
                }
            };
            let Some(zip) = crate::extensions::zip_of(&bytes) else {
                self.ext_note = Some("Not added: that isn't an extension package".into());
                continue;
            };
            // An update of one already here goes into its folder.
            let existing = from.as_ref().and_then(|f| self.extensions.iter().position(|e| e.from.as_ref() == Some(f) && e.source == source));
            let key = match existing {
                Some(i) => self.extensions[i].key.clone(),
                None => crate::extensions::new_key(from.as_deref().unwrap_or("ext")),
            };
            let folder = crate::extensions::root().join(&key);
            if let Err(why) = crate::extensions::unpack(zip, &folder) {
                self.ext_note = Some(format!("Not added: {why}"));
                continue;
            }
            let firefox = source == "firefox";
            let mut notes = Vec::new();
            if firefox {
                match crate::extensions::firefox_to_chrome(&folder) {
                    Ok(n) => notes = n,
                    Err(why) => {
                        self.ext_note = Some(format!("Not added: {why}"));
                        continue;
                    }
                }
            }
            let mut report = crate::extensions::check(&folder, firefox);
            report.limited.extend(notes);
            let Some(mut e) = crate::extensions::describe(&folder, &key, &source, from, report) else {
                self.ext_note = Some("Not added: its manifest.json doesn't read".into());
                continue;
            };
            self.ext_icons.remove(&key);
            match existing {
                Some(i) => {
                    let old = &self.extensions[i];
                    e.enabled = old.enabled;
                    e.pinned = old.pinned;
                    let was = old.version.clone();
                    let old_id = old.id.clone();
                    self.ext_note = Some(if was == e.version { format!("{} is up to date", e.name) } else { format!("Updated {} to {}", e.name, e.version) });
                    self.extensions[i] = e;
                    // Loaded again from its folder: WebView2 keeps the later one.
                    self.ext_everywhere(&old_id, None);
                }
                None => {
                    self.ext_note = Some(format!("Added {}", e.name));
                    self.extensions.push(e);
                }
            }
            crate::extensions::write(&self.extensions);
            self.ext_load_everywhere(&key);
        }
        self.ui_dirty = true;
        self.push_extensions();
    }

    fn ext_message(&mut self, t: &str, v: &Value) {
        let key = v["key"].as_str().unwrap_or("").to_string();
        let Some(i) = self.extensions.iter().position(|e| e.key == key) else {
            if t == "extInstall" {
                self.ext_install(v);
            }
            return;
        };
        match t {
            "extEnable" => {
                let on = v["on"].as_bool().unwrap_or(true);
                self.extensions[i].enabled = on;
                let id = self.extensions[i].id.clone();
                self.ext_everywhere(&id, Some(on));
            }
            "extPin" => self.extensions[i].pinned = v["on"].as_bool().unwrap_or(!self.extensions[i].pinned),
            "extRemove" => {
                let e = self.extensions.remove(i);
                self.ext_everywhere(&e.id, None);
                if e.source != "folder" {
                    let _ = std::fs::remove_dir_all(e.folder());
                }
                self.ext_icons.remove(&e.key);
                self.ext_note = Some(format!("Removed {}", e.name));
            }
            "extUpdate" => {
                let e = &self.extensions[i];
                match (e.source.as_str(), e.from.clone()) {
                    ("chrome", Some(id)) => return self.ext_install(&json!({"how": "link", "text": id})),
                    ("firefox", Some(slug)) => return self.ext_install(&json!({"how": "link", "text": format!("https://addons.mozilla.org/firefox/addon/{slug}/")})),
                    ("folder", Some(_)) => {
                        let id = e.id.clone();
                        let key = e.key.clone();
                        self.ext_everywhere(&id, None);
                        self.ext_load_everywhere(&key);
                        self.ext_note = Some(format!("Reloaded {}", self.extensions[i].name));
                    }
                    _ => self.ext_note = Some("Added from a file: add the newer file to update it".into()),
                }
            }
            "extOptions" => {
                let e = &self.extensions[i];
                let m = crate::extensions::read_manifest(&e.folder()).unwrap_or(Value::Null);
                let page = m["options_ui"]["page"].as_str().or(m["options_page"].as_str()).map(|p| p.trim_start_matches('/').to_string());
                if let (Some(page), false) = (page, e.id.is_empty()) {
                    let url = format!("chrome-extension://{}/{}", e.id, page);
                    let id = self.add_tab(&url, None, true);
                    self.activate(id);
                }
            }
            _ => {}
        }
        crate::extensions::write(&self.extensions);
        self.ui_dirty = true;
        self.push_extensions();
    }

    // ---- sync (after Search's Sync.swift) --------------------------------------

    /// A pass a moment from now; anything else that changes meanwhile joins it.
    fn sync_soon(&self) {
        if !self.prefs.sync_folder.is_empty() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(self.hwnd), crate::window::TIMER_SYNC, 2000, None);
            }
        }
    }

    /// This device's id in the folder: made once, kept beside the settings.
    fn sync_device() -> String {
        let file = crate::store::file("sync-device.json");
        let kept: Option<Value> = crate::store::read_json(&file);
        if let Some(d) = kept.as_ref().and_then(|v| v["device"].as_str()).filter(|d| !d.is_empty()) {
            return d.to_string();
        }
        let made = spaces::new_id();
        crate::store::write_json(&file, &json!({"device": made}));
        made
    }

    /// ("profile-<id>", id) for every profile, Personal always.
    fn sync_scopes(&self) -> Vec<(String, String)> {
        let mut ids: Vec<String> = self.profiles.iter().map(|p| p.id.to_ascii_uppercase()).collect();
        if !ids.iter().any(|i| crate::profiles::is_personal(i)) {
            ids.insert(0, crate::profiles::PERSONAL_ID.to_string());
        }
        ids.into_iter().map(|id| (format!("profile-{id}"), id)).collect()
    }

    /// Turned on (or to another folder): always as a device joining, what it
    /// agreed before forgotten. Off: this device's files leave the folder;
    /// what is in Lull stays as it is.
    fn sync_turned(&mut self, on: bool) {
        let mut scopes: Vec<String> = vec!["app".into()];
        scopes.extend(self.sync_scopes().into_iter().map(|s| s.0));
        if !on && !self.prefs.sync_folder.is_empty() {
            let root = std::path::Path::new(&self.prefs.sync_folder).join(crate::sync::INSIDE);
            let device = Self::sync_device();
            for s in &scopes {
                let _ = std::fs::remove_file(root.join(s).join(format!("{device}.json")));
            }
            self.prefs.sync_folder.clear();
            self.prefs.save();
        }
        for s in &scopes {
            let _ = std::fs::remove_file(crate::sync::state_file(s));
        }
        self.sync_others.clear();
        self.sync_last = 0.0;
        self.sync_problem = None;
        if on {
            self.sync_pass();
        }
    }

    pub fn sync_pass(&mut self) {
        if self.prefs.sync_folder.is_empty() {
            return;
        }
        let folder = std::path::PathBuf::from(&self.prefs.sync_folder);
        // A folder not there (a drive not plugged in, OneDrive not running)
        // is no reason to think everything was deleted: nothing happens.
        if !folder.is_dir() {
            self.sync_problem = Some("The folder isn't there".into());
            return;
        }
        let root = folder.join(crate::sync::INSIDE);
        let device = Self::sync_device();
        let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into());
        let mut seen: Vec<String> = Vec::new();
        let mut failed = false;

        // Settings.
        let prefs = serde_json::to_value(&self.prefs).unwrap_or(Value::Null);
        let current: crate::sync::Live = crate::sync::SETTINGS
            .iter()
            .filter_map(|k| prefs.get(*k).map(|v| (format!("set:{k}"), crate::sync::text(v))))
            .collect();
        match crate::sync::run(&root, "app", &device, &name, &current) {
            Some((live, names)) => {
                seen.extend(names);
                let mut changed = false;
                for k in crate::sync::SETTINGS {
                    if let Some(v) = live.get(&format!("set:{k}")).and_then(|t| crate::sync::value(t)) {
                        if prefs.get(*k) != Some(&v) && self.prefs.set(k, v) {
                            changed = true;
                        }
                    }
                }
                if changed {
                    self.prefs.save();
                    self.shield_changed();
                    self.push_prefs_to_settings();
                    self.ui_dirty = true;
                }
            }
            None => failed = true,
        }

        // Each profile's spaces, pins and bookmarks.
        for (scope, pid) in self.sync_scopes() {
            let mine: Vec<Space> = self.spaces.iter().filter(|s| s.profile().eq_ignore_ascii_case(&pid)).cloned().collect();
            let ids: Vec<String> = mine.iter().map(|s| s.id.clone()).collect();
            let base = crate::sync::read_base(&scope).map(|b| crate::sync::live(&b)).unwrap_or_default();
            let mut current = crate::sync::Live::new();
            crate::sync::space_items(&mine, &base, &mut current);
            let pins_here: std::collections::BTreeMap<String, Vec<PinDef>> =
                self.pins.iter().filter(|(k, _)| ids.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
            crate::sync::pin_items(&pins_here, &base, &mut current);
            let folders_here: std::collections::BTreeMap<String, Vec<PinFolder>> =
                self.folders.iter().filter(|(k, _)| ids.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
            crate::sync::folder_items(&folders_here, &mut current);
            let marks = if pid.eq_ignore_ascii_case(&self.profile) { self.bookmarks.clone() } else { crate::bookmarks::read(&pid) };
            crate::sync::bookmark_items(&marks, &mut current);
            let Some((live, names)) = crate::sync::run(&root, &scope, &device, &name, &current) else {
                failed = true;
                continue;
            };
            seen.extend(names);
            self.sync_apply(&pid, &live, &mine, &marks);
        }
        seen.sort();
        seen.dedup();
        self.sync_others = seen;
        self.sync_problem = failed.then(|| "Lull couldn't write to the folder".to_string());
        self.sync_last = crate::sync::now();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(self.hwnd), crate::window::TIMER_SYNC, 30_000, None);
        }
    }

    /// What the merged items say, made true here for one profile.
    fn sync_apply(&mut self, pid: &str, live: &crate::sync::Live, mine: &[Space], marks: &[crate::bookmarks::Bookmark]) {
        // Bookmarks.
        let new_marks = crate::sync::apply_bookmarks(live);
        if new_marks != marks {
            if pid.eq_ignore_ascii_case(&self.profile) {
                self.bookmarks = new_marks.clone();
                self.ui_dirty = true;
            }
            crate::bookmarks::write(pid, &new_marks);
        }
        // Spaces: their looks and order; new ones made, gone ones deleted
        // (never the one on screen, nor the profile's home).
        let home = self.profiles.iter().find(|p| p.id.eq_ignore_ascii_case(pid)).map(|p| p.home.clone()).unwrap_or_else(|| spaces::FIRST_ID.to_string());
        let mut next = crate::sync::apply_spaces(live, mine, pid, &home);
        let gone: Vec<String> = mine
            .iter()
            .filter(|s| !next.iter().any(|n| n.id.eq_ignore_ascii_case(&s.id)))
            .filter(|s| s.id != self.space && !s.id.eq_ignore_ascii_case(&home))
            .map(|s| s.id.clone())
            .collect();
        for id in &gone {
            self.delete_space(id);
        }
        // The one on screen stays even if deleted elsewhere: it goes when left.
        if !next.iter().any(|n| n.id == self.space) {
            if let Some(cur) = mine.iter().find(|s| s.id == self.space) {
                next.push(cur.clone());
            }
        }
        // Ids as this device spells them.
        for n in next.iter_mut() {
            if let Some(m) = mine.iter().find(|m| m.id.eq_ignore_ascii_case(&n.id)) {
                n.id = m.id.clone();
            }
        }
        let now_mine: Vec<Space> = self.spaces.iter().filter(|s| s.profile().eq_ignore_ascii_case(pid)).cloned().collect();
        if next != now_mine {
            // The profile's spaces in the merged order, where its first one was.
            let at = self.spaces.iter().position(|s| s.profile().eq_ignore_ascii_case(pid)).unwrap_or(self.spaces.len());
            self.spaces.retain(|s| !s.profile().eq_ignore_ascii_case(pid));
            let at = at.min(self.spaces.len());
            for (k, s) in next.into_iter().enumerate() {
                self.spaces.insert(at + k, s);
            }
            spaces::write(&self.spaces);
            self.ui_dirty = true;
        }
        // Pins and pin folders, each space's.
        let ids: Vec<String> = self.spaces.iter().filter(|s| s.profile().eq_ignore_ascii_case(pid)).map(|s| s.id.clone()).collect();
        let known: Vec<PinDef> = self.pins.values().flatten().cloned().collect();
        let mut pins_changed = false;
        let mut folders_changed = false;
        for id in &ids {
            let local = self.pins.get(id).cloned().unwrap_or_default();
            let mut defs = crate::sync::apply_pins(live, id, &local, &known);
            for d in defs.iter_mut() {
                if let Some(m) = known.iter().find(|m| m.id.eq_ignore_ascii_case(&d.id)) {
                    d.id = m.id.clone();
                }
            }
            if defs != local {
                pins_changed = true;
                if defs.is_empty() {
                    self.pins.remove(id);
                } else {
                    self.pins.insert(id.clone(), defs.clone());
                }
                if *id == self.space {
                    self.sync_screen_pins(&defs);
                }
            }
            let local_f = self.folders.get(id).cloned().unwrap_or_default();
            let mut fs = crate::sync::apply_folders(live, id, &local_f);
            for f in fs.iter_mut() {
                if let Some(m) = local_f.iter().find(|m| m.id.eq_ignore_ascii_case(&f.id)) {
                    f.id = m.id.clone();
                }
            }
            if fs != local_f {
                folders_changed = true;
                if fs.is_empty() {
                    self.folders.remove(id);
                } else {
                    self.folders.insert(id.clone(), fs);
                }
            }
        }
        if pins_changed {
            pins::write_pins(&self.pins);
            self.session_dirty = true;
            self.ui_dirty = true;
        }
        if folders_changed {
            pins::write_folders(&self.folders);
            self.ui_dirty = true;
        }
    }

    /// The space on screen's pinned tabs made to match synced pins: a pin
    /// changed elsewhere changes here, a new one comes as a tab not yet
    /// loaded, and one unpinned elsewhere stays here as an ordinary tab.
    fn sync_screen_pins(&mut self, defs: &[PinDef]) {
        for t in self.tabs.iter_mut() {
            let Some(p) = t.pin.as_ref() else { continue };
            t.pin = defs.iter().find(|d| d.id.eq_ignore_ascii_case(&p.id)).cloned();
        }
        for d in defs {
            if self.tabs.iter().any(|t| t.pin.as_ref().is_some_and(|p| p.id.eq_ignore_ascii_case(&d.id))) {
                continue;
            }
            let id = self.new_id();
            let mut t = Tab::new(id, &d.home);
            t.recorded = d.home.clone();
            t.title = d.name.clone().unwrap_or_else(|| d.title.clone());
            t.pin = Some(d.clone());
            self.tabs.push(t);
        }
        let rank = |t: &Tab| match &t.pin {
            Some(p) => (if p.row() { 1 } else { 0 }, defs.iter().position(|d| d.id.eq_ignore_ascii_case(&p.id)).unwrap_or(0)),
            None => (2, 0),
        };
        // A stable sort: the other tabs keep their order after the pins.
        self.tabs.sort_by_key(rank);
    }

    // ---- bookmarks (after Search's Bookmarks.swift) ------------------------

    fn save_bookmarks(&mut self) {
        crate::bookmarks::write(&self.profile, &self.bookmarks);
        self.ui_dirty = true;
        self.sync_soon();
    }

    /// Search's Add This Page: kept at once with the page's title, into the
    /// folder used last; the panel then opens on it to rename or file it.
    /// A page kept already opens its bookmark. Never a private tab's.
    fn bookmark_tab(&mut self, id: ViewId) {
        let Some(t) = self.tab(id) else { return };
        if t.private.is_some() || t.blank() || !(t.url.starts_with("http") || t.url.starts_with("file:")) {
            return;
        }
        let (url, title) = (t.url.clone(), t.shown_title());
        let kept = crate::bookmarks::for_url(&self.bookmarks, &url).map(|b| b.id.clone());
        let bid = match kept {
            Some(k) => k,
            None => {
                let b = crate::bookmarks::Bookmark::site(&title, &url);
                let bid = b.id.clone();
                self.bookmarks.push(b);
                if let Some(f) = self.bookmark_folder.clone() {
                    crate::bookmarks::move_to(&mut self.bookmarks, &bid, Some(&f), None);
                }
                self.save_bookmarks();
                bid
            }
        };
        self.bookmark_card = Some(bid);
        self.bookmarks_open = true;
        self.ui_dirty = true;
    }

    fn bookmark_message(&mut self, t: &str, v: &Value) {
        use crate::bookmarks as bm;
        let id = v["id"].as_str().unwrap_or("").to_string();
        match t {
            "bookmarks" => {
                self.bookmarks_open = v["on"].as_bool().unwrap_or(!self.bookmarks_open);
                if !self.bookmarks_open {
                    self.bookmark_card = None;
                }
            }
            "bmOpen" => {
                if let Some(url) = bm::find(&self.bookmarks, &id).and_then(|b| b.url.clone()) {
                    let how = v["how"].as_str().unwrap_or("here").to_string();
                    self.bookmarks_open = false;
                    self.bookmark_card = None;
                    self.open(&url, &how, false);
                }
            }
            "bmOpenAll" => {
                let urls: Vec<String> = bm::find(&self.bookmarks, &id).and_then(|b| b.children.as_deref()).map(|k| bm::sites(k).iter().filter_map(|b| b.url.clone()).collect()).unwrap_or_default();
                self.bookmarks_open = false;
                for u in urls {
                    let nid = self.add_tab(&u, None, false);
                    let _ = nid;
                }
            }
            "bmTab" => {
                if let Some(tab) = v["tab"].as_u64() {
                    self.bookmark_tab(tab as ViewId);
                }
            }
            "bmAdd" => {
                // From the panel: an address typed in, before visiting it.
                let url = v["url"].as_str().unwrap_or("").trim().to_string();
                let Some(url) = address::url_from(&url) else { return };
                if bm::for_url(&self.bookmarks, &url).is_none() {
                    let b = bm::Bookmark::site(v["title"].as_str().unwrap_or(""), &url);
                    let bid = b.id.clone();
                    self.bookmarks.push(b);
                    if let Some(f) = v["into"].as_str() {
                        bm::move_to(&mut self.bookmarks, &bid, Some(f), None);
                    }
                    self.save_bookmarks();
                }
            }
            "bmEdit" => {
                if let Some(b) = bm::find_mut(&mut self.bookmarks, &id) {
                    if let Some(title) = v["title"].as_str() {
                        // A site's name may be emptied (shown by its address); a folder keeps one.
                        if !(b.is_folder() && title.trim().is_empty()) {
                            b.title = title.trim().chars().take(300).collect();
                        }
                    }
                    if let Some(url) = v["url"].as_str().and_then(address::url_from) {
                        if !b.is_folder() {
                            b.url = Some(url);
                        }
                    }
                }
                if let Some(into) = v.get("into") {
                    let into = into.as_str().map(str::to_string);
                    if bm::move_to(&mut self.bookmarks, &id, into.as_deref(), None) {
                        self.bookmark_folder = into;
                    }
                }
                self.save_bookmarks();
            }
            "bmMove" => {
                let into = v["into"].as_str().map(str::to_string);
                let index = v["index"].as_u64().map(|i| i as usize);
                if bm::move_to(&mut self.bookmarks, &id, into.as_deref(), index) {
                    self.save_bookmarks();
                }
            }
            "bmDelete" => {
                if bm::detach(&mut self.bookmarks, &id).is_some() {
                    if self.bookmark_card.as_deref() == Some(id.as_str()) {
                        self.bookmark_card = None;
                    }
                    if self.bookmark_folder.as_deref() == Some(id.as_str()) {
                        self.bookmark_folder = None;
                    }
                    self.save_bookmarks();
                }
            }
            "bmFolder" => {
                let name = v["name"].as_str().unwrap_or("").trim().chars().take(120).collect::<String>();
                if name.is_empty() {
                    return;
                }
                let f = bm::Bookmark::folder(&name, Vec::new());
                let fid = f.id.clone();
                self.bookmarks.push(f);
                if let Some(into) = v["into"].as_str() {
                    bm::move_to(&mut self.bookmarks, &fid, Some(into), None);
                }
                // A bookmark being filed goes straight into the folder made for it.
                if let Some(card) = v["card"].as_str() {
                    if bm::move_to(&mut self.bookmarks, card, Some(&fid), None) {
                        self.bookmark_folder = Some(fid.clone());
                    }
                }
                self.save_bookmarks();
            }
            _ => {}
        }
        self.ui_dirty = true;
    }

    /// The space a tab is in: the one on screen, or the parked row holding it.
    fn space_of_tab(&self, id: ViewId) -> Option<String> {
        if self.tabs.iter().any(|t| t.id == id) {
            return Some(self.space.clone());
        }
        self.parked.iter().find(|(_, p)| p.tabs.iter().any(|t| t.id == id)).map(|(k, _)| k.clone())
    }

    /// A space's row read from its file and parked, as if it had been
    /// visited: for the spread, which shows every space's tabs.
    fn ensure_parked(&mut self, space: &str) {
        if space == self.space || self.parked.contains_key(space) || !self.spaces.iter().any(|s| s.id == space) {
            return;
        }
        let here = Parked {
            tabs: std::mem::take(&mut self.tabs),
            active: self.active,
            mru: std::mem::take(&mut self.mru),
            groups: std::mem::take(&mut self.groups),
            splits: std::mem::take(&mut self.splits),
        };
        self.load_row(space, false);
        let row = Parked {
            tabs: std::mem::replace(&mut self.tabs, here.tabs),
            active: std::mem::replace(&mut self.active, here.active),
            mru: std::mem::replace(&mut self.mru, here.mru),
            groups: std::mem::replace(&mut self.groups, here.groups),
            splits: std::mem::replace(&mut self.splits, here.splits),
        };
        self.parked.insert(space.to_string(), row);
    }

    /// Whether two spaces' pages share cookies and sign-ins: a page moved
    /// between two that don't must load again in its new store.
    fn same_store(&self, a: &str, b: &str) -> bool {
        let name = |id: &str| self.spaces.iter().find(|s| s.id == id).and_then(|s| s.profile_name(&self.profiles));
        name(a) == name(b)
    }

    /// Search's Move to Space: a tab out of its space into another, at the
    /// end of that space's tabs. Pins stay: they are their space's own.
    fn move_to_space(&mut self, id: ViewId, to: &str) {
        let Some(from) = self.space_of_tab(id) else { return };
        if from == to || !self.spaces.iter().any(|s| s.id == to) || self.tab(id).map(|t| t.pin.is_some() || t.private.is_some()).unwrap_or(true) {
            return;
        }
        self.ensure_parked(to);
        if self.floater.as_ref().map(|f| f.tab == id).unwrap_or(false) {
            self.land(true);
        }
        let mut tab = if from == self.space {
            self.leave_split(id);
            if self.active == id {
                // Its place in front goes to the tab used before it.
                let next = self.mru.iter().copied().find(|t| *t != id && self.index(*t).is_some());
                let next = next.unwrap_or_else(|| {
                    let nid = self.new_id();
                    self.tabs.push(Tab::new(nid, ""));
                    nid
                });
                self.activate(next);
            }
            let Some(i) = self.index(id) else { return };
            self.mru.retain(|t| *t != id);
            let t = self.tabs.remove(i);
            if let Some(v) = &t.view {
                let _ = v.set_visible(false);
            }
            t
        } else {
            let Some(row) = self.parked.get_mut(&from) else { return };
            let Some(i) = row.tabs.iter().position(|t| t.id == id) else { return };
            row.splits.retain(|s| !s.contains(id));
            row.mru.retain(|t| *t != id);
            let t = row.tabs.remove(i);
            if row.active == id {
                row.active = row.mru.first().copied().or_else(|| row.tabs.first().map(|t| t.id)).unwrap_or(0);
            }
            t
        };
        tab.group = None;
        let reload = !self.same_store(&from, to);
        if to == self.space {
            self.tabs.push(tab);
            self.mru.push(id);
        } else if let Some(row) = self.parked.get_mut(to) {
            row.tabs.push(tab);
            row.mru.push(id);
        }
        if reload {
            // Its page belongs to the store it left: it loads again here.
            self.unload(id);
        }
        self.drop_empty_groups();
        self.layout();
        self.session_dirty = true;
        self.ui_dirty = true;
    }

    /// Every space's tabs side by side, for the spread.
    fn spread_state(&self) -> Value {
        let row = |t: &Tab| json!({
            "id": t.id, "title": t.shown_title(), "url": t.url, "letter": t.letter(),
            "icon": if !t.icon_inline.is_empty() { t.icon_inline.clone() } else if t.icon.is_empty() { String::new() } else { format!("https://{ICON_HOST}/{}?v={}", t.icon, t.icon_ver) },
            "pin": t.pin.is_some(), "private": t.private.is_some(), "blank": t.blank(),
        });
        let list: Vec<Value> = self
            .spaces
            .iter()
            .filter(|s| self.in_profile(s))
            .map(|s| {
                let (tabs, active): (Vec<Value>, ViewId) = if s.id == self.space {
                    (self.tabs.iter().filter(|t| !t.blank() || t.id == self.active).map(row).collect(), self.active)
                } else if let Some(p) = self.parked.get(&s.id) {
                    (p.tabs.iter().filter(|t| !t.blank()).map(row).collect(), p.active)
                } else {
                    (vec![], 0)
                };
                json!({"space": s.id, "tabs": tabs, "active": active})
            })
            .collect();
        json!(list)
    }

    /// Alt+1–9 and the dots at the foot of the column: the space's row in
    /// place of this one. The row left keeps its pages, out of sight, and
    /// sleeps as any background tab does.

    fn switch_space(&mut self, id: &String) {
        let Some(to_profile) = self.spaces.iter().find(|s| s.id == *id).map(|s| s.profile()) else { return };
        if *id == self.space {
            return;
        }
        if self.picking.is_some() {
            self.stop_hiding();
        }
        self.close_field_if_open();
        if let Some(v) = self.active_view() {
            let _ = v.set_visible(false);
            let _ = v.set_memory_low(true);
        }
        let now = Instant::now();
        for t in &mut self.tabs {
            if t.id == self.active {
                t.left = now;
            }
        }
        self.save_session();
        let row = Parked {
            tabs: std::mem::take(&mut self.tabs),
            active: self.active,
            mru: std::mem::take(&mut self.mru),
            groups: std::mem::take(&mut self.groups),
            splits: std::mem::take(&mut self.splits),
        };
        let left = std::mem::replace(&mut self.space, id.clone());
        if !to_profile.eq_ignore_ascii_case(&self.profile) {
            // Into another profile: its history in place of this one's.
            self.history.save();
            self.history = history::History::load_from(&crate::profiles::history_file(&to_profile));
            self.profile_last.insert(self.profile.to_ascii_uppercase(), left.clone());
            self.profile = to_profile;
            self.bookmarks = crate::bookmarks::read(&self.profile);
            self.bookmark_folder = None;
            self.bookmark_card = None;
        }
        self.parked.insert(left, row);
        if let Some(p) = self.parked.remove(id) {
            self.tabs = p.tabs;
            self.mru = p.mru;
            self.groups = p.groups;
            self.splits = p.splits;
            self.active = p.active;
            if self.tabs.is_empty() {
                let nid = self.new_id();
                self.tabs.push(Tab::new(nid, ""));
                self.active = nid;
            }
            if self.index(self.active).is_none() {
                self.active = self.tabs[0].id;
            }
            self.touch(self.active);
        } else {
            // Its first visit since Lull started: its row from its file,
            // without the start-afresh setting (that is for the start).
            let id = id.clone();
            self.load_row(&id, false);
        }
        self.layout();
        let a = self.active;
        self.activate(a);
        self.session_dirty = true;
        self.ui_dirty = true;
    }

    fn close_field_if_open(&mut self) {
        self.field_open = false;
    }

    fn add_space(&mut self, name: String, shares: bool) {
        let icon = spaces::free_icon(&self.spaces);
        let made = Space {
            id: spaces::new_id(),
            name,
            colour: 0,
            icon: Some(icon),
            shares_sign_ins: Some(shares),
            rest: Default::default(),
        };
        let id = made.id.clone();
        let mut made = made;
        if !crate::profiles::is_personal(&self.profile) {
            made.rest.insert("profile".into(), json!(self.profile));
        }
        self.spaces.push(made);
        spaces::write(&self.spaces);
        self.sync_soon();
        self.switch_space(&id);
    }

    /// Rename, a new icon or colour, or a new place among the dots.
    fn edit_space(&mut self, id: &str, v: &Value) {
        let Some(i) = self.spaces.iter().position(|s| s.id == id) else { return };
        if let Some(name) = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
            self.spaces[i].name = name.chars().take(60).collect();
        }
        if let Some(icon) = v["icon"].as_str().filter(|i| spaces::ICONS.iter().any(|(n, ..)| n == i)) {
            self.spaces[i].icon = Some(icon.to_string());
        }
        if let Some(c) = v["colour"].as_i64().filter(|c| (0..spaces::COLOUR_NAMES.len() as i64).contains(c)) {
            self.spaces[i].colour = c;
        }
        // Two or three colours in place of the one, and how strongly the
        // chrome wears them, as Search keeps them in spaces.json.
        if let Some(g) = v.get("gradient") {
            let hex = |c: &&Value| c.as_str().map(|h| h.len() == 7 && h.starts_with('#') && h[1..].chars().all(|c| c.is_ascii_hexdigit())).unwrap_or(false);
            let colours: Vec<Value> = g["colours"].as_array().map(|a| a.iter().filter(hex).take(3).cloned().collect()).unwrap_or_default();
            if colours.len() >= 2 {
                let angle = g["angle"].as_f64().filter(|a| a.is_finite()).unwrap_or(135.0).rem_euclid(360.0);
                self.spaces[i].rest.insert("gradient".into(), json!({"colours": colours, "angle": angle, "grain": g["grain"].as_bool().unwrap_or(false)}));
            } else {
                self.spaces[i].rest.remove("gradient");
            }
        }
        if let Some(st) = v.get("strength") {
            match st.as_str().filter(|s| ["rich", "vivid", "bold"].contains(s)) {
                Some(s) => {
                    self.spaces[i].rest.insert("strength".into(), json!(s));
                }
                None => {
                    self.spaces[i].rest.remove("strength");
                }
            }
        }
        if let Some(to) = v["to"].as_u64() {
            // `to` counts the profile's own spaces: the place of the one there.
            let mine: Vec<usize> = (0..self.spaces.len()).filter(|&k| self.in_profile(&self.spaces[k])).collect();
            if let Some(&at) = mine.get(to as usize) {
                let s = self.spaces.remove(i);
                self.spaces.insert(at.min(self.spaces.len()), s);
            }
        }
        spaces::write(&self.spaces);
        self.sync_soon();
        self.ui_dirty = true;
    }

    /// A space, its tabs, and its own cookies and sign-ins, gone. The
    /// window keeps at least one. The first space's file is emptied rather
    /// than removed: it is the session there was before spaces.
    fn delete_space(&mut self, id: &String) {
        let shown = self.spaces.iter().filter(|s| self.in_profile(s)).count();
        let Some(space) = self.spaces.iter().find(|s| s.id == *id).cloned() else { return };
        if shown <= 1 {
            return;
        }
        if self.space == *id {
            let next = self.spaces.iter().find(|s| s.id != *id && self.in_profile(s)).map(|s| s.id.clone());
            if let Some(next) = next {
                self.switch_space(&next);
            }
        }
        if let Some(p) = self.parked.remove(id) {
            drop(p);
        }
        self.spaces.retain(|s| s.id != *id);
        spaces::write(&self.spaces);
        self.sync_soon();
        if self.pins.remove(id).is_some() {
            pins::write_pins(&self.pins);
        }
        if self.folders.remove(id).is_some() {
            pins::write_folders(&self.folders);
        }
        if space.is_first() {
            Session::default().save_space(id);
        } else {
            Session::erase_space(id);
        }
        if space.owns_store_in(&self.profiles) {
            if let Some(profile) = space.profile_name(&self.profiles) {
                spaces::erase_later(&profile);
            }
        }
        // The profile's home gone: the next of its spaces is the home.
        let p = space.profile();
        let next = self.spaces.iter().find(|s| s.profile() == p).map(|s| s.id.clone());
        if let (Some(next), Some(pr)) = (next, self.profiles.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&p) && x.home == *id)) {
            pr.home = next;
            crate::profiles::write(&self.profiles);
        }
        self.session_dirty = true;
        self.ui_dirty = true;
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
        let private = t.private;
        let profile = private_profile(private).or_else(|| self.space_profile());
        let made = self.comp.child(&self.page_layer).and_then(|visual| {
            self.engine.create_view_in(
                profile.as_ref(),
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
        // Its store lives only as long as its pages: asleep, it would wake
        // signed out of everything.
        if t.private.is_some() {
            return Some("private");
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
        // Live folders: their feeds again every hour.
        self.sweeps += 1;
        if self.sweeps % 60 == 0 {
            self.refresh_feeds();
        }
        let minutes = self.prefs.tabs_sleep_minutes;
        if minutes == 0 {
            return;
        }
        let wait = sleep_wait(minutes);
        let due: Vec<ViewId> = self
            .tabs
            .iter()
            .chain(self.parked.values().flat_map(|p| p.tabs.iter()))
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
        t.reader = false;
        t.reading = false;
        t.view = None;
        t.loading = false;
        t.audible = false;
        t.pending = Pending::Navigate(t.url.clone());
    }

    fn activate(&mut self, id: ViewId) {
        if self.tab(id).is_none() {
            return;
        }
        if self.floater.as_ref().map(|f| f.tab == id).unwrap_or(false) {
            self.land(false);
        }
        self.picture_soon();
        let was_shown = self.shown_pages();
        if id != self.active {
            if self.picking.is_some() {
                self.stop_hiding();
            }
            let still = self.split_of(id).map(|s| s.tabs.clone()).unwrap_or_else(|| vec![id]);
            for gone in was_shown.iter().filter(|g| !still.contains(g)) {
                if let Some(v) = self.tab(*gone).and_then(|t| t.view.as_ref()) {
                    // A video you were watching does not stop because you
                    // went to look something up: it may float.
                    if self.prefs.float_leave && self.floater.is_none() {
                        let g = *gone;
                        let _ = v.eval(&format!("{FLOAT_REAL}\n{FLOAT_ON}"), move |json| events::post(AppEvent::FloatAnswer(g, json)));
                    }
                    let _ = v.set_visible(false);
                    let _ = v.set_memory_low(true);
                }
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
        // The split's other pages, on screen beside it.
        if let Some(i) = self.splits.iter().position(|s| s.contains(id)) {
            self.splits[i].focused = Some(id);
            for other in self.splits[i].tabs.clone() {
                if other == id {
                    continue;
                }
                let (has_url, has_view) = self.tab(other).map(|t| (!t.url.is_empty(), t.view.is_some())).unwrap_or((false, false));
                if has_url && !has_view {
                    self.ensure_view(other);
                }
                if let Some(v) = self.tab(other).and_then(|t| t.view.as_ref()) {
                    let _ = v.set_visible(true);
                    let _ = v.set_memory_low(false);
                }
                if let Some(t) = self.tab_mut(other) {
                    t.slept = false;
                }
            }
        }
        self.place_pages();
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
        self.insert_at_any(opener).max(self.pin_count())
    }

    /// How many tabs at the head of the row are pins.
    fn pin_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pin.is_some()).count()
    }

    fn insert_at_any(&self, opener: Option<ViewId>) -> usize {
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
        // From a private tab, Ctrl+T is private too.
        if self.active_tab().map(|t| t.private.is_some()).unwrap_or(false) {
            self.new_private_tab();
            return;
        }
        if !self.prefs.tabs_new_every_time {
            if let Some(id) = self.tabs.iter().find(|t| t.blank() && !t.draft && t.private.is_none()).map(|t| t.id) {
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

    /// Ctrl+Shift+N: a tab with a cookie jar of its own, in memory only,
    /// that leaves nothing behind. Only one empty one at a time.
    fn new_private_tab(&mut self) {
        if let Some(id) = self.tabs.iter().find(|t| t.blank() && t.private.is_some()).map(|t| t.id) {
            self.activate(id);
            self.open_field("blank");
            return;
        }
        self.last_private += 1;
        let at = self.insert_at(None);
        let id = self.new_id();
        let mut t = Tab::new(id, "");
        t.private = Some(self.last_private);
        self.tabs.insert(at, t);
        self.activate(id);
    }

    fn add_tab(&mut self, url: &str, opener: Option<ViewId>, front: bool) -> ViewId {
        let at = self.insert_at(opener);
        let id = self.new_id();
        let mut t = Tab::new(id, url);
        t.opener = opener;
        // What a private tab opens shares its store.
        t.private = opener.and_then(|o| self.tab(o)).and_then(|o| o.private);
        // Opened next to its opener, inside the opener's group.
        if self.prefs.tabs_new_place == "next" {
            t.group = opener.and_then(|o| self.tab(o)).and_then(|o| o.group.clone());
        }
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
        if self.tabs[idx].pin.is_some() {
            self.rest_pin(id);
            return;
        }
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
        self.leave_split(id);
        if self.floater.as_ref().map(|f| f.tab == id).unwrap_or(false) {
            if let Some(f) = self.floater.take() {
                f.close();
            }
        }
        let tab = self.tabs.remove(idx);
        self.mru.retain(|&x| x != id);
        self.passing.remove(&id);
        if was_page && tab.private.is_none() {
            self.closed.push(Closed {
                index: idx,
                url: tab.url.clone(),
                title: tab.title.clone(),
                name: tab.name.clone(),
                icon: tab.icon.clone(),
                trail: tab.trail(),
                group: tab.group.clone(),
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
        // Back into its group, if the group is still there; a group's tabs
        // stay side by side, so it joins the group's run when its old place
        // is no longer next to it.
        let group = c.group.filter(|g| self.groups.iter().any(|x| x.id == *g));
        let at = c.index.min(self.tabs.len());
        self.tabs.insert(at, t);
        if let Some(g) = group {
            let beside = |i: Option<usize>| i.and_then(|i| self.tabs.get(i)).is_some_and(|x| x.group.as_deref() == Some(g.as_str()));
            let others = self.tabs.iter().any(|x| x.id != id && x.group.as_deref() == Some(g.as_str()));
            if !others || beside(at.checked_sub(1)) || beside(Some(at + 1)) {
                self.tabs[at].group = Some(g);
            } else {
                self.join_group(id, &g);
            }
        }
        self.activate(id);
    }

    fn duplicate(&mut self, id: ViewId) {
        let Some(t) = self.tab(id) else { return };
        if t.url.is_empty() {
            return;
        }
        let (url, title, icon, trail, private) = (t.url.clone(), t.title.clone(), t.icon.clone(), t.trail(), t.private);
        let at = self.index(id).unwrap() + 1;
        let nid = self.new_id();
        let mut n = Tab::new(nid, &url);
        n.private = private;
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

    /// A tab carried by hand and let go before tab `before` (at the end
    /// without one): never among the pins, and in a group when it lands
    /// inside one, out of its own when it lands outside it.
    fn move_before(&mut self, id: ViewId, before: Option<ViewId>) {
        let Some(i) = self.index(id) else { return };
        if self.tabs[i].pin.is_some() {
            return;
        }
        let t = self.tabs.remove(i);
        let to = before.and_then(|b| self.index(b)).unwrap_or(self.tabs.len()).max(self.pin_count());
        self.tabs.insert(to, t);
        let prev = to.checked_sub(1).and_then(|p| self.tabs.get(p)).and_then(|t| t.group.clone());
        let next = self.tabs.get(to + 1).and_then(|t| t.group.clone());
        let own = self.tabs[to].group.clone();
        self.tabs[to].group = if prev.is_some() && prev == next {
            prev
        } else if own.is_some() && (own == prev || own == next) {
            own
        } else {
            // Next to a group's run but not inside it: on its edge, its own
            // group's edge keeps it.
            None
        };
        self.drop_empty_groups();
        self.ui_dirty = true;
        self.session_dirty = true;
    }

    // ---- field, focus, layout --------------------------------------------

    fn open_field(&mut self, mode: &str) {
        self.field_open = mode == "page" || mode == "tabs";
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
        if let Target::Page(id) = t {
            if id != self.active && self.active_split().map(|s| s.contains(id)).unwrap_or(false) {
                self.activate(id);
            }
        }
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
        if self.card.contains(p) {
            if self.active_split().is_some() {
                let at = (p.x - self.card.x, p.y - self.card.y);
                for (id, r) in self.page_rects() {
                    if at.0 >= r.left && at.0 < r.right && at.1 >= r.top && at.1 < r.bottom && self.tab(id).map(|t| t.view.is_some()).unwrap_or(false) {
                        return Target::Page(id);
                    }
                }
                return Target::Ui;
            }
            if self.active_view().is_some() {
                return Target::Page(self.active);
            }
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
            Target::Page(id) => {
                let off = self.page_rects().into_iter().find(|(i, _)| *i == id).map(|(_, r)| (r.left, r.top)).unwrap_or((0, 0));
                POINT { x: p.x - self.card.x - off.0, y: p.y - self.card.y - off.1 }
            }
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
        for t in self.tabs.iter().chain(self.parked.values().flat_map(|p| p.tabs.iter())) {
            if let Some(v) = &t.view {
                let _ = v.place_at(0, 0, bounds.right, bounds.bottom);
            }
        }
        self.place_pages();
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
        for t in self.tabs.iter().chain(self.parked.values().flat_map(|p| p.tabs.iter())) {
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
            AppEvent::ExtList(view, store, list) => self.ext_reconcile(view, store, list),
            AppEvent::ExtAdded(view, store, key, r) => self.ext_added(view, store, key, r),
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
            AppEvent::ReaderAnswered(id, json) => self.reader_answer(id, &json),
            AppEvent::VeilShown(id, host, selector, json) => self.veil_shown(id, &host, &selector, &json),
            AppEvent::Float(a) => self.float_act(a),
            AppEvent::FloatAnswer(id, json) => self.float_answer(id, &json),
            AppEvent::Picture(id, data) => {
                if let Some(t) = self.tab_mut(id) {
                    t.picture = format!("data:image/jpeg;base64,{data}");
                }
            }
            AppEvent::IconLinks(id, uri, png, page, links) => {
                let listed: Vec<String> = serde_json::from_str(&links).unwrap_or_default();
                if listed.is_empty() && self.tab(id).map(|t| t.loading).unwrap_or(false) {
                    // Asked before the page's head was read: again once it has loaded.
                    if let Some(t) = self.tab_mut(id) {
                        t.icon_check = Some((uri, png, page));
                    }
                    return;
                }
                // Its own link, or (a page swapping its icon for the dark
                // one as it starts) an icon from the same host.
                let host = |u: &str| address::parts(u).map(|p| p.host.to_ascii_lowercase());
                if listed.iter().any(|l| *l == uri || (host(l).is_some() && host(l) == host(&uri))) {
                    self.on_favicon_checked(id, &uri, Some(png), &page);
                } else if let Some(t) = self.tab_mut(id) {
                    dlog!("favicon {} refused for {}: the page links {}", uri, page, links);
                    t.icon.clear();
                    t.icon_inline.clear();
                }
                self.ui_dirty = true;
            }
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
            // Downloads land in the space on screen's own folder, if it has one.
            let folder = self.spaces.iter().find(|s| s.id == self.space).and_then(|s| s.rest.get("downloads")).and_then(Value::as_str).map(std::path::PathBuf::from);
            crate::engine::set_downloads_folder(folder);
            self.ext_fill_icons();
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
                let page_script = self.page_script();
                let shown = self.shown_pages();
                let ext_store = self.ext_store_of(id);
                let Some(t) = self.tab_mut(id) else { return };
                t.creating = false;
                let _ = view.set_bounds(RECT { left: 0, top: 0, right: card.w, bottom: card.h });
                if t.muted {
                    let _ = view.set_muted(true);
                }
                view.set_page_script(&page_script);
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
                if shown.contains(&id) {
                    let _ = view.set_visible(true);
                } else {
                    let _ = view.set_memory_low(true);
                }
                t.view = Some(view);
                if shown.len() > 1 {
                    self.place_pages();
                }
                if id == active && !field_open {
                    self.focus_page();
                }
                self.comp.commit();
                self.ui_dirty = true;
                if ext_store.is_some() {
                    self.ext_view_ready(id);
                }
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
                        if (v["t"] == "extAdd" || v["t"] == "extHave") && ext_page(url) {
                            self.ext_page_message(id, &v);
                        } else if v["t"] == "pwFocus" || v["t"] == "pwSubmit" {
                            self.password_message(id, url.clone(), &v);
                        } else if v["t"] == "pressed" {
                            if let Some(h) = v["h"].as_str().filter(|h| h.len() < 8192) {
                                self.pressed_link = Some((id, h.to_string()));
                            }
                        } else if v["t"] == "veil" {
                            if self.picking == Some(id) {
                                self.veil_message(id, url, &v);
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
                    if let Some(t) = self.tab_mut(id) {
                        if !t.pw_fill.is_empty() {
                            t.pw_fill.clear();
                            self.ui_dirty = true;
                        }
                    }
                    // A new document ends the pointing begun on the last one.
                    if self.picking == Some(id) {
                        self.picking = None;
                        events::set_picking(None);
                        self.ui_dirty = true;
                    }
                    // A new document is the page itself, never its article.
                    if let Some(t) = self.tab_mut(id) {
                        if t.reader {
                            t.reader = false;
                            self.ui_dirty = true;
                        }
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
                if t.private.is_none() {
                    self.history.title(&url, &title);
                }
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
                let host = |u: &str| address::parts(u).map(|p| p.host.to_ascii_lowercase());
                if host(&t.url) != host(&url) {
                    // Another site: the last one's icon is not its own, and
                    // a site with none sends no word to clear it.
                    t.icon.clear();
                    t.icon_inline.clear();
                }
                t.url = url.clone();
                if changed {
                    t.recorded = url.clone();
                }
                let title = t.title.clone();
                if changed && t.private.is_none() {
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
                if !on && self.shown_pages().contains(&id) {
                    self.picture_soon();
                }
                if !on {
                    if let Some((uri, png, page)) = self.tab_mut(id).and_then(|t| t.icon_check.take()) {
                        if let Some(view) = self.tab(id).and_then(|t| t.view.as_ref()) {
                            let _ = view.eval(ICON_LINKS_JS, move |json| {
                                let links = serde_json::from_str::<String>(&json).unwrap_or_default();
                                events::post(AppEvent::IconLinks(id, uri, png, page, links));
                            });
                        }
                    }
                }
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
                    if t.private.is_none() {
                        self.history.title(&url, &title);
                    }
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
            ViewEvent::Favicon { uri, png, page } => self.on_favicon(id, &uri, png, &page),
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
        self.rescript();
    }

    /// What every new document runs first: the blocker's sheet and scripts,
    /// then the pointing mode and the site's hidden things.
    fn page_script(&self) -> String {
        format!("{}\n{}\n{}\n{}", crate::shield::page_script(), self.curtain.page_script(&Default::default()), FLOAT_WATCH, if self.prefs.passwords_offer { FORMS } else { "" }) + "\n" + STORE
    }

    /// The page script again, into every page, for their next documents.
    fn rescript(&self) {
        let script = self.page_script();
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
        if path == "extensions" || path.starts_with("extensions?") {
            self.engine.answer(req, move |_| ADDONS.to_string());
        } else if path == "memory" {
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

    fn on_favicon(&mut self, id: ViewId, uri: &str, png: Option<Vec<u8>>, page: &str) {
        let Some(t) = self.tab_mut(id) else { return };
        let host = |u: &str| address::parts(u).map(|p| p.host.to_ascii_lowercase());
        // Only for the site the tab is on: an icon that took its time
        // arriving after the tab moved on is the last site's.
        if page.is_empty() || host(page) != host(&t.url) {
            return;
        }
        // No icon, or one that says so ("data:,", as example.com has):
        // WebView2 answers that with whatever icon it last had to hand.
        let empty_data = uri.starts_with("data:") && uri.split_once(',').map(|(_, d)| d.trim().is_empty()).unwrap_or(true);
        if uri.is_empty() || empty_data {
            t.icon.clear();
            t.icon_inline.clear();
            return;
        }
        // An icon from another site than the page's: WebView2 has been seen
        // to give one site's icon to another that names none of its own
        // (example.com got w3schools'). Kept only if the page links to it.
        let site = |u: &str| {
            let h = host(u).unwrap_or_default();
            let parts: Vec<&str> = h.rsplit('.').take(2).collect();
            parts.into_iter().rev().collect::<Vec<_>>().join(".")
        };
        if uri.starts_with("http") && site(uri) != site(page) {
            let Some(png) = png else { return };
            if let Some(view) = t.view.as_ref() {
                let (uri, page) = (uri.to_string(), page.to_string());
                let _ = view.eval(ICON_LINKS_JS, move |json| {
                    let links = serde_json::from_str::<String>(&json).unwrap_or_default();
                    events::post(AppEvent::IconLinks(id, uri, png, page, links));
                });
            }
            return;
        }
        self.on_favicon_checked(id, uri, png, page);
    }

    /// The icon, believed: kept with the tab (private) or written down.
    fn on_favicon_checked(&mut self, id: ViewId, _uri: &str, png: Option<Vec<u8>>, page: &str) {
        let Some(t) = self.tab_mut(id) else { return };
        if address::parts(page).map(|p| p.host) != address::parts(&t.url).map(|p| p.host) {
            return;
        }
        let Some(png) = png else { return };
        if t.private.is_some() {
            // Never written down: kept with the tab, gone with it.
            t.icon_inline = format!("data:image/png;base64,{}", base64(&png));
            t.icon_ver += 1;
            return;
        }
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
            let private = self.tab(id).and_then(|t| t.private);
            self.open_popup(req, private);
            return;
        }
        // A rule sends the link to another space: it opens there, in front.
        if self.prefs.spaces_links && self.tab(id).map(|t| t.private.is_none()).unwrap_or(false) {
            let to = crate::routes::matching(&req.uri, &self.prefs.spaces_links_rules).map(|r| r.space.clone());
            let here = self.space_of_tab(id);
            if let Some(to) = to.filter(|to| Some(to) != here.as_ref() && self.spaces.iter().any(|s| &s.id == to)) {
                let uri = req.uri.clone();
                drop(req); // the page's own window is not made
                self.switch_space(&to);
                if self.space == to {
                    let nid = self.add_tab(&uri, None, false);
                    self.activate(nid);
                }
                return;
            }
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

    fn open_popup(&mut self, req: NewWindowRequest, private: Option<u32>) {
        let (page_id, band_id) = (self.new_id(), self.new_id());
        let size = req.size;
        let Ok(mut p) = Popup::open(self.hwnd, size, page_id, band_id, Some(req), "") else { return };
        p.private = private;
        let parent = p.hwnd;
        self.popups.push(p);
        let space = self.space_profile();
        for (id, kind) in [(band_id, ViewKind::Ui), (page_id, ViewKind::Page)] {
            let profile = if kind == ViewKind::Page { private_profile(private).or_else(|| space.clone()) } else { None };
            let _ = self.engine.create_view_in(profile.as_ref(), parent, id, kind, Host::Window, self.sink.clone(), move |r| {
                events::post(AppEvent::Ready(id, r))
            });
        }
    }

    fn popup_ready(&mut self, id: ViewId, view: View) {
        let Some(i) = self.popup_of(id) else { return };
        let ui_dir = self.ui_dir.clone();
        let page_script = self.page_script();
        let p = &mut self.popups[i];
        if id == p.band_id {
            let _ = view.map_folder(UI_HOST, &ui_dir);
            let _ = view.set_visible(true);
            let _ = view.navigate(&format!("https://{UI_HOST}/popup.html"));
            p.band = Some(view);
        } else {
            view.set_page_script(&page_script);
            if let Some(req) = p.request.take() {
                let _ = req.fulfill(&view);
            } else if !p.url.is_empty() {
                let _ = view.navigate(&p.url);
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
                if self.popups[i].private.is_none() {
                    self.history.title(&self.popups[i].url, &title);
                }
                self.popups[i].title = title;
                self.popups[i].push();
            }
            ViewEvent::SourceChanged(url) if !url.is_empty() && url != "about:blank" => {
                if history::key_of(&self.popups[i].url) != history::key_of(&url) && self.popups[i].private.is_none() {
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
            Command::Reader => self.toggle_reader(active),
            // The UI decides: raise the switcher, step down it while Ctrl is
            // still held from the press that raised it, or put it away.
            Command::SearchTabs => self.open_field("tabs"),
            Command::Hide => self.toggle_hiding(),
            Command::Hidden => {
                self.reviewing = !self.reviewing;
                if self.reviewing && self.picking.is_some() {
                    self.stop_hiding();
                }
                if !self.reviewing {
                    self.unpeek();
                }
            }
            Command::UndoHide => self.undo_hiding(),
            Command::NewPrivateTab => self.new_private_tab(),
            Command::Bookmark => {
                if let Some(id) = self.active_tab().map(|t| t.id) {
                    self.bookmark_tab(id);
                }
            }
            Command::Bookmarks => {
                self.bookmarks_open = !self.bookmarks_open;
                self.bookmark_card = None;
            }
            Command::SplitView => self.split_key(),
            Command::Space(n) => {
                let shown: Vec<String> = self.spaces.iter().filter(|s| self.in_profile(s)).map(|s| s.id.clone()).collect();
                if let Some(id) = shown.get(n) {
                    self.switch_space(id);
                }
            }
        }
        self.ui_dirty = true;
    }

    // ---- Ctrl+K: switch to an open tab (Search's summon) -------------------

    /// The open tabs that answer to what is typed, newest first, not the one
    /// in front nor blank ones; and, with words typed, where Return takes
    /// them when no tab does: a new tab, or this one when it is blank.
    fn suggest_tabs(&self, text: &str, seq: &Value) {
        let pretty: Vec<String> = self.tabs.iter().map(|t| address::pretty(&t.url)).collect();
        let titles: Vec<String> = self.tabs.iter().map(|t| t.shown_title()).collect();
        let pages: Vec<switcher::Page> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.id != self.active && !t.url.is_empty())
            .map(|(i, t)| switcher::Page {
                id: t.id,
                label: &titles[i],
                raw: if t.name.is_some() { &t.title } else { "" },
                pretty: &pretty[i],
                touched: t.touched,
            })
            .collect();
        let items: Vec<Value> = switcher::open_pages(&pages, text)
            .into_iter()
            .filter_map(|id| {
                let i = self.index(id)?;
                let t = &self.tabs[i];
                Some(json!({
                    "id": id,
                    "title": titles[i],
                    "pretty": pretty[i],
                    "icon": if t.icon.is_empty() { String::new() } else { format!("https://{ICON_HOST}/{}?v={}", t.icon, t.icon_ver) },
                    "letter": t.letter(),
                }))
            })
            .collect();
        let words = text.trim();
        let here = self.active_tab().map(|t| t.blank()).unwrap_or(true);
        let fallback = if words.is_empty() || address::resolve(words, self.prefs.template()).is_none() {
            Value::Null
        } else {
            let is_address = address::url_from(words).is_some() || address::file_url(words).is_some();
            let title = match (is_address, here) {
                (true, true) => "Open in this tab",
                (true, false) => "Open in a new tab",
                (false, true) => "Search in this tab",
                (false, false) => "Search in a new tab",
            };
            json!({"title": title, "how": if here { "here" } else { "new" }})
        };
        self.post_ui(json!({"t": "suggest", "seq": seq, "tabs": items, "fallback": fallback}));
    }

    // ---- hiding page elements (Search's Curtain) ---------------------------

    /// The site of the page in front, as hidden things are kept by.
    fn here_host(&self) -> Option<String> {
        self.active_tab().and_then(|t| curtain::host_of(&t.url))
    }

    /// Ctrl+Shift+H: point at things to hide them, or stop pointing.
    fn toggle_hiding(&mut self) {
        if self.picking.is_some() {
            self.stop_hiding();
            return;
        }
        let shapes = self.prefs.hiding_shapes;
        let id = self.active;
        let Some(t) = self.tab(id) else { return };
        let (Some(view), Some(_)) = (&t.view, curtain::host_of(&t.url)) else { return };
        let _ = view.eval(&format!("window.__officeVeil && window.__officeVeil.on({shapes})"), |_| {});
        self.reviewing = false;
        self.picking = Some(id);
        events::set_picking(Some(id));
        // The keys to the page, for the arrows that widen and narrow.
        if self.field_open {
            self.post_ui(json!({"t": "closeField"}));
            self.field_open = false;
        }
        self.focus_page();
        self.ui_dirty = true;
    }

    fn stop_hiding(&mut self) {
        if let Some(id) = self.picking.take() {
            if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                let _ = v.eval("window.__officeVeil && window.__officeVeil.off()", |_| {});
            }
        }
        events::set_picking(None);
        self.ui_dirty = true;
    }

    /// A message from the pointing mode in the page.
    fn veil_message(&mut self, id: ViewId, url: &str, v: &Value) {
        if let Some(trouble) = v["trouble"].as_str() {
            self.notice(&format!("Couldn't hide that — {}", trouble.chars().take(120).collect::<String>()));
            return;
        }
        if v["off"].as_bool() == Some(true) {
            self.picking = None;
            events::set_picking(None);
            self.ui_dirty = true;
            return;
        }
        let Some(host) = curtain::host_of(url) else { return };
        let s = |k: &str| v[k].as_str().filter(|x| !x.is_empty()).map(|x| x.chars().take(4000).collect::<String>());
        let Some(selector) = s("selector") else { return };
        let shape = v["shape"].as_object().map(|o| curtain::Shape {
            width: o.get("width").and_then(Value::as_f64),
            height: o.get("height").and_then(Value::as_f64),
            dx: o.get("dx").and_then(Value::as_f64),
            dy: o.get("dy").and_then(Value::as_f64),
        });
        let veil = Veil {
            label: s("label").unwrap_or_else(|| selector.clone()),
            selector,
            note: Some(s("note").unwrap_or_default()),
            date: curtain::now_2001(),
            print: s("print"),
            family: s("family"),
            shape,
        };
        // A private tab writes nothing down, hidden.json included: taken off
        // (or moved) on this page only.
        if self.tab(id).map(|t| t.private.is_some()).unwrap_or(false) {
            let (selector, target) = (veil.selector.clone(), veil.target());
            let mut kept = Curtain::default();
            for v in self.passing.get(&id).into_iter().flatten() {
                kept.by_host.entry(host.clone()).or_default().push(v.clone());
            }
            let ok = if shape.is_some() { kept.shape(veil, &host) } else { kept.hide(veil, &host); true };
            if !ok {
                return;
            }
            self.passing.insert(id, kept.by_host.remove(&host).unwrap_or_default());
            let css = self.private_css(id, &host);
            if let Some(view) = self.tab(id).and_then(|t| t.view.as_ref()) {
                let h = host.clone();
                let check = if shape.is_some() { None } else { Some(target.as_str()) };
                let _ = view.eval(&curtain::apply_js(&css, check), move |json| {
                    events::post(AppEvent::VeilShown(id, h, selector, json))
                });
            }
            return;
        }
        if let Some(shape) = shape {
            if self.curtain.shape(veil, &host) {
                self.reveil(&host);
                let done = if shape.resized() { "Resized" } else { "Moved" };
                self.notice(&format!("{done} — Ctrl+Z puts it back"));
            }
            return;
        }
        let (selector, target) = (veil.selector.clone(), veil.target());
        self.curtain.hide(veil, &host);
        self.reveil(&host);
        // Said once the page shows it gone: one the page keeps on screen is
        // neither kept nor listed.
        let css = self.curtain.css(&host, None);
        if let Some(view) = self.tab(id).and_then(|t| t.view.as_ref()) {
            let h = host.clone();
            let _ = view.eval(&curtain::apply_js(&css, Some(&target)), move |json| {
                events::post(AppEvent::VeilShown(id, h, selector, json))
            });
        }
    }

    /// The site's stylesheet and what this private tab took off itself.
    fn private_css(&self, id: ViewId, host: &str) -> String {
        let mut css = self.curtain.css(host, None);
        for v in self.passing.get(&id).into_iter().flatten() {
            css.push('\n');
            css.push_str(&v.rule());
        }
        css
    }

    fn veil_shown(&mut self, id: ViewId, host: &str, selector: &str, json: &str) {
        if self.tab(id).map(|t| t.private.is_some()).unwrap_or(false) {
            match json {
                "true" => {
                    if let Some(list) = self.passing.get_mut(&id) {
                        list.retain(|v| v.selector != selector);
                    }
                    let css = self.private_css(id, host);
                    if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                        let _ = v.eval(&curtain::apply_js(&css, None), |_| {});
                    }
                    self.notice("The page keeps that on screen — try ↑ for what's around it");
                }
                "null" => self.notice("Changed on this page — Ctrl+Z puts it back"),
                _ => self.notice("Hidden on this page — Ctrl+Z puts it back"),
            }
            return;
        }
        if json != "true" {
            self.notice("Hidden — Ctrl+Z puts it back");
            return;
        }
        self.curtain.restore(selector, host);
        self.reveil(host);
        self.notice("The page keeps that on screen — try ↑ for what's around it");
    }

    fn undo_hiding(&mut self) {
        let Some(host) = self.here_host() else { return };
        let id = self.active;
        if self.active_tab().map(|t| t.private.is_some()).unwrap_or(false) {
            if self.passing.get_mut(&id).and_then(|l| l.pop()).is_some() {
                let css = self.private_css(id, &host);
                if let Some(v) = self.active_view() {
                    let _ = v.eval(&curtain::apply_js(&css, None), |_| {});
                }
                self.notice("It's back");
            }
            return;
        }
        if let Some(back) = self.curtain.undo(&host) {
            self.reveil(&host);
            self.notice(&format!("{} is back", back.label));
        }
    }

    /// A site's hidden things as they now stand: saved, into every open page
    /// of it, and into the next page every tab loads.
    fn reveil(&mut self, host: &str) {
        self.curtain.save();
        self.rescript();
        let js = curtain::apply_js(&self.curtain.css(host, None), None);
        for t in &self.tabs {
            if curtain::host_of(&t.url).as_deref() == Some(host) {
                if let Some(v) = &t.view {
                    if t.private.is_some() {
                        let _ = v.eval(&curtain::apply_js(&self.private_css(t.id, host), None), |_| {});
                    } else {
                        let _ = v.eval(&js, |_| {});
                    }
                }
            }
        }
        for p in &self.popups {
            if curtain::host_of(&p.url).as_deref() == Some(host) {
                if let Some(v) = &p.page {
                    let _ = v.eval(&js, |_| {});
                }
            }
        }
        self.ui_dirty = true;
    }

    /// A row of the list under the pointer: that one thing back, outlined.
    fn peek(&self, selector: &str) {
        let Some(host) = self.here_host() else { return };
        let Some(veil) = self.curtain.veils(&host).iter().find(|v| v.selector == selector) else { return };
        let css = serde_json::to_string(&self.curtain.css(&host, Some(selector))).unwrap_or_default();
        let target = serde_json::to_string(&veil.target()).unwrap_or_default();
        if let Some(v) = self.active_view() {
            let _ = v.eval(&format!("window.__officeVeil && window.__officeVeil.peek({css}, {target})"), |_| {});
        }
    }

    fn unpeek(&self) {
        let Some(host) = self.here_host() else { return };
        let css = serde_json::to_string(&self.curtain.css(&host, None)).unwrap_or_default();
        if let Some(v) = self.active_view() {
            let _ = v.eval(&format!("window.__officeVeil && window.__officeVeil.unpeek({css})"), |_| {});
        }
    }

    /// The list of what is hidden here, while it is up.
    fn review_state(&self) -> Value {
        if !self.reviewing {
            return Value::Null;
        }
        let host = self.here_host();
        let veils = host.as_deref().map(|h| self.curtain.veils(h)).unwrap_or(&[]);
        let side = |s: &str| veils.iter().filter(|v| v.note.as_deref().unwrap_or("").ends_with(s)).count();
        json!({
            "host": host.clone().unwrap_or_else(|| "This page".into()),
            "veils": veils.iter().map(|v| json!({"selector": v.selector, "label": v.label, "note": v.note})).collect::<Vec<_>>(),
            // Most of them sat on the right: the panel goes left, off them.
            "left": side("right") > side("left"),
        })
    }

    // ---- reading mode (Search's Reader) ------------------------------------

    /// The look an article wears: light unless reading mode follows the
    /// window, as Search's `Reader.look`.
    fn reader_look(&self) -> &str {
        if self.prefs.reader_follows { &self.prefs.reader_look } else { "light" }
    }

    /// Strip the page back to its article, or, already reading, put the page
    /// back. Leaving reloads it: putting the old markup back would give a
    /// page that looks right and does nothing, its listeners gone.
    fn toggle_reader(&mut self, id: ViewId) {
        let look = self.reader_look().to_string();
        let Some(t) = self.tab_mut(id) else { return };
        let Some(view) = &t.view else {
            if !t.url.is_empty() {
                self.notice("Nothing to read on this page");
            }
            return;
        };
        if t.reader {
            t.reader = false;
            let _ = view.reload();
            return;
        }
        if t.reading {
            return;
        }
        let js = format!(
            "(function (sheet, readerLook) {{
{}
}})({}, {})",
            READER_JS,
            Value::from(READER_CSS),
            Value::from(look)
        );
        let asked = view.eval(&js, move |json| events::post(AppEvent::ReaderAnswered(id, json)));
        t.reading = asked.is_ok();
    }

    fn reader_answer(&mut self, id: ViewId, json: &str) {
        let Some(t) = self.tab_mut(id) else { return };
        if !t.reading {
            return;
        }
        t.reading = false;
        if json == "\"read\"" {
            t.reader = true;
            self.ui_dirty = true;
        } else if id == self.active {
            self.notice("Nothing to read on this page");
        }
    }

    /// The article's light, dark or system, chosen in its corner: kept for
    /// the next one, and put on every article open now.
    fn set_reader_look(&mut self, look: &str) {
        if !matches!(look, "system" | "light" | "dark") {
            return;
        }
        self.prefs.reader_look = look.to_string();
        self.prefs.save();
        let js = if look == "system" {
            "document.documentElement.removeAttribute('data-office-look');".to_string()
        } else {
            format!("document.documentElement.setAttribute('data-office-look','{look}');")
        };
        for t in self.tabs.iter().filter(|t| t.reader) {
            if let Some(v) = &t.view {
                let _ = v.eval(&js, |_| {});
            }
        }
        self.ui_dirty = true;
    }

    /// A line at the bottom of the page that says one thing and goes
    /// (Search's announcement).
    fn notice(&self, text: &str) {
        self.post_ui(json!({"t": "notice", "text": text}));
    }

    /// A look for an update: by the hour when updates are automatic, or
    /// asked for in Settings.
    pub fn update_check(&mut self, asked: bool) {
        if asked || self.prefs.updates_auto {
            crate::updater::check(self.hwnd.0 as isize);
            self.push_prefs_to_settings();
        }
    }

    /// Addresses (or files) handed to lull.exe by Windows: each in a new
    /// tab in front. With none, the window just comes forward.
    pub fn open_external(&mut self, links: &[String]) {
        for l in links.iter().take(20) {
            let l = l.trim().trim_matches('"');
            let url = if std::path::Path::new(l).is_absolute() && std::path::Path::new(l).exists() {
                address::file_url(l)
            } else {
                address::url_from(l)
            };
            if let Some(url) = url {
                let id = self.add_tab(&url, None, true);
                self.activate(id);
            }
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
                "passwords" => self.push_passwords(),
                "passwordShow" => self.password_reveal(&v, false),
                "passwordCopy" => self.password_reveal(&v, true),
                "passwordDelete" => {
                    crate::vault::delete(v["site"].as_str().unwrap_or(""), v["account"].as_str().unwrap_or(""));
                    self.push_passwords();
                }
                "passwordAdd" => {
                    let site = v["site"].as_str().and_then(|s| address::url_from(s)).and_then(|u| crate::vault::site_of(&u));
                    if let (Some(site), Some(pass)) = (site, v["password"].as_str()) {
                        crate::vault::save(&site, v["account"].as_str().unwrap_or("").trim(), pass);
                    }
                    self.push_passwords();
                }
                "neverRemove" => {
                    let site = v["site"].as_str().unwrap_or("");
                    let never: Vec<String> = crate::vault::never().into_iter().filter(|s| s != site).collect();
                    crate::vault::set_never(&never);
                    self.push_passwords();
                }
                "importSources" => self.push_import_sources(),
                "extensions" => self.push_extensions(),
                "updateCheck" => self.update_check(true),
                "extFind" => self.ext_find(),
                "defaultBrowser" => {
                    // Windows lets only the person choose: its Default apps page, on Lull.
                    let _ = std::process::Command::new("explorer.exe").arg("ms-settings:defaultapps?registeredAppUser=Lull").spawn();
                }
                "extInstall" | "extEnable" | "extPin" | "extRemove" | "extUpdate" | "extOptions" => self.ext_message(t, &v),
                "syncOn" => {
                    let owner = self.settings.as_ref().map(|s| s.hwnd()).unwrap_or(self.hwnd);
                    let path = if cfg!(debug_assertions) && v["path"].is_string() {
                        v["path"].as_str().map(str::to_string)
                    } else {
                        crate::window::pick_folder(owner, "Choose a folder your computers share, in OneDrive or Dropbox for example")
                    };
                    if let Some(path) = path {
                        if !self.prefs.sync_folder.is_empty() {
                            self.sync_turned(false);
                        }
                        self.prefs.sync_folder = path;
                        self.prefs.save();
                        self.sync_turned(true);
                    }
                    self.push_prefs_to_settings();
                }
                "syncOff" => {
                    self.sync_turned(false);
                    self.push_prefs_to_settings();
                }
                "syncNow" => {
                    self.sync_pass();
                    self.push_prefs_to_settings();
                }
                "import" => self.import_start(&v),
                "importFile" => {
                    let kind = v["kind"].as_str().unwrap_or("bookmarks").to_string();
                    self.import_file(&kind, &v);
                }
                "profileNew" | "profileRename" | "profileDelete" => {
                    let id = v["id"].as_str().unwrap_or("").to_string();
                    let name = v["name"].as_str().unwrap_or("").to_string();
                    match t {
                        "profileNew" => self.profile_new(&name),
                        "profileRename" => self.profile_rename(&id, &name),
                        _ => self.profile_delete(&id),
                    }
                    self.push_prefs_to_settings();
                }
                "set" => {
                    let key = v["key"].as_str().unwrap_or("");
                    let lists_before = self.prefs.shield_lists.clone();
                    if self.prefs.set(key, v["value"].clone()) {
                        for gone in lists_before.iter().filter(|l| !self.prefs.shield_lists.contains(l)) {
                            crate::shield::custom::forget(gone);
                        }
                        if key == "passwords.offer" {
                            self.rescript();
                        }
                        if crate::sync::SETTINGS.contains(&key) {
                            self.sync_soon();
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
            "readerLook" => self.set_reader_look(v["look"].as_str().unwrap_or("")),
            "veilPeek" => self.peek(v["selector"].as_str().unwrap_or("")),
            "veilUnpeek" => self.unpeek(),
            "veilRestore" => {
                if let Some(host) = self.here_host() {
                    if self.curtain.restore(v["selector"].as_str().unwrap_or(""), &host).is_some() {
                        self.reveil(&host);
                    }
                }
            }
            "veilRestoreAll" => {
                if let Some(host) = self.here_host() {
                    self.curtain.restore_all(&host);
                    self.reveil(&host);
                    self.reviewing = false;
                    self.notice("Everything is back");
                }
            }
            "hideStart" => {
                self.reviewing = false;
                if self.picking.is_none() {
                    self.toggle_hiding();
                }
            }
            "reviewClose" => {
                self.reviewing = false;
                self.unpeek();
            }
            // Debug builds only: a key press fed in from the UI page over the
            // DevTools port, for testing shortcuts without the real keyboard.
            "debugKey" if cfg!(debug_assertions) => {
                let k = crate::engine::KeyPress {
                    vk: v["vk"].as_u64().unwrap_or(0) as u32,
                    ctrl: v["ctrl"].as_bool().unwrap_or(false),
                    shift: v["shift"].as_bool().unwrap_or(false),
                    alt: v["alt"].as_bool().unwrap_or(false),
                };
                // As if pressed in the page in front.
                if let Some(c) = events::command_for(self.active, k) {
                    self.command(c);
                }
            }
            "go" => {
                let how = v["how"].as_str().unwrap_or("here");
                self.open(text, how, v["shift"].as_bool().unwrap_or(false));
            }
            "suggest" if v["tabs"].as_bool() == Some(true) => self.suggest_tabs(text, &v["seq"]),
            "switch" => {
                let id = v["id"].as_u64().unwrap_or(0);
                if id != self.active && self.tab(id).is_some() {
                    self.activate(id);
                }
            }
            "suggest" => {
                // Kept bookmarks first, then history, each address once.
                let mut items: Vec<history::Suggestion> = Vec::new();
                let typed = text.trim().to_lowercase();
                if !typed.is_empty() {
                    for b in crate::bookmarks::sites(&self.bookmarks) {
                        let url = b.url.clone().unwrap_or_default();
                        let key = history::key_of(&url);
                        if key.starts_with(&typed) || key.split(['.', '/']).any(|p| p.starts_with(&typed)) || b.title.to_lowercase().split_whitespace().any(|w| w.starts_with(&typed)) {
                            items.push(history::Suggestion { title: b.title.clone(), url, key });
                            if items.len() == 2 {
                                break;
                            }
                        }
                    }
                }
                for h in self.history.suggest(text, 3) {
                    if items.len() < 4 && !items.iter().any(|i| i.key == h.key) {
                        items.push(h);
                    }
                }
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
            "newPrivateTab" => self.new_private_tab(),
            "preview" => {
                // The card on hover: the picture kept, if any.
                if let Some(id) = v["id"].as_u64().map(|i| i as ViewId) {
                    if let Some(t) = self.tab(id) {
                        let pic = if t.private.is_none() { t.picture.clone() } else { String::new() };
                        self.post_ui(json!({"t": "preview", "id": id, "picture": pic}));
                    }
                }
            }
            "profileGo" => {
                if let Some(id) = v["id"].as_str() {
                    self.profile_go(id);
                }
            }
            "profileNew" => self.profile_new(v["name"].as_str().unwrap_or("")),
            "profileRename" => {
                if let (Some(id), Some(name)) = (v["id"].as_str(), v["name"].as_str()) {
                    self.profile_rename(id, name);
                }
            }
            "profileDelete" => {
                if let Some(id) = v["id"].as_str() {
                    self.profile_delete(id);
                }
            }
            "pwFillGo" | "pwKeep" | "pwDrop" | "pwNever" | "pwFillAway" => self.password_answer(t, &v),
            "extPress" => {
                let key = v["key"].as_str().unwrap_or("").to_string();
                self.ext_press(&key);
            }
            "extPinUi" => {
                let key = v["key"].as_str().unwrap_or("").to_string();
                self.ext_message("extPin", &json!({"key": key, "on": v["on"]}));
            }
            "extManage" => self.open_settings(),
            "extFind" => self.ext_find(),
            "bookmarks" | "bmOpen" | "bmOpenAll" | "bmTab" | "bmAdd" | "bmEdit" | "bmMove" | "bmDelete" | "bmFolder" => self.bookmark_message(t, &v),
            "spread" => {
                self.spread = v["on"].as_bool().unwrap_or(!self.spread);
                if self.spread {
                    let ids: Vec<String> = self.spaces.iter().filter(|s| self.in_profile(s)).map(|s| s.id.clone()).collect();
                    for s in ids {
                        self.ensure_parked(&s);
                    }
                }
                self.ui_dirty = true;
            }
            "spreadGo" => {
                // A tab in the spread: its space, and it, in front.
                if let Some(id) = v["id"].as_u64().map(|i| i as ViewId) {
                    if let Some(space) = self.space_of_tab(id) {
                        self.spread = false;
                        self.switch_space(&space);
                        self.activate(id);
                        self.ui_dirty = true;
                    }
                }
            }
            "toSpace" => {
                if let (Some(id), Some(to)) = (v["id"].as_u64().map(|i| i as ViewId), v["space"].as_str()) {
                    self.move_to_space(id, to);
                }
            }
            "pin" => {
                if let Some(id) = v["id"].as_u64() {
                    self.pin(id as ViewId);
                }
            }
            "unpin" => {
                if let Some(id) = v["id"].as_u64() {
                    self.unpin(id as ViewId);
                }
            }
            "pinHome" => {
                if let Some(id) = v["id"].as_u64() {
                    self.pin_home(id as ViewId);
                }
            }
            "pinEdit" => {
                if let Some(id) = v["id"].as_u64() {
                    self.pin_edit(id as ViewId, &v);
                }
            }
            "folderNew" => {
                let parent = v["parent"].as_str().map(str::to_string);
                let feed = v["feed"].as_str().map(str::to_string);
                self.folder_new(v["name"].as_str().unwrap_or(""), parent, feed);
            }
            "folderEdit" => {
                if let Some(id) = v["id"].as_str() {
                    self.folder_edit(id, &v);
                }
            }
            "folderDelete" => {
                if let Some(id) = v["id"].as_str() {
                    self.folder_delete(id);
                }
            }
            "feedsRefresh" => self.refresh_feeds(),
            "groupNew" | "groupJoin" | "groupLeave" | "groupEdit" | "groupUngroup" | "groupClose" => self.group_message(t, &v),
            "splitStart" => self.split_key(),
            "splitAdd" => {
                let id = v["id"].as_u64().map(|i| i as ViewId);
                self.split_add(id, v["stacked"].as_bool().unwrap_or(false));
            }
            "splitLeave" => {
                if let Some(id) = v["id"].as_u64() {
                    self.leave_split(id as ViewId);
                    self.place_pages();
                    self.after_split();
                }
            }
            "splitEnd" => {
                let a = self.active;
                if let Some(i) = self.splits.iter().position(|s| s.contains(a)) {
                    let gone = self.splits.remove(i);
                    for t in gone.tabs.into_iter().filter(|t| *t != a) {
                        if let Some(v) = self.tab(t).and_then(|t| t.view.as_ref()) {
                            let _ = v.set_visible(false);
                            let _ = v.set_memory_low(true);
                        }
                    }
                    self.place_pages();
                    self.after_split();
                }
            }
            "splitTurn" | "splitEven" => {
                let a = self.active;
                if let Some(sp) = self.splits.iter_mut().find(|s| s.contains(a)) {
                    if t == "splitTurn" { sp.turn() } else { sp.even_out() }
                }
                self.place_pages();
                self.after_split();
            }
            "splitSeam" => {
                let (gutter, least, c, sc) = (self.gutter(), self.least(), self.card, self.scale as f64);
                let a = self.active;
                let lane = v["lane"].as_u64().unwrap_or(0) as usize;
                let seam = match v["index"].as_u64() {
                    Some(index) => Seam::Pages { lane, index: index as usize },
                    None => Seam::Lanes(lane),
                };
                if let (Some(sp), Some(at)) = (self.splits.iter_mut().find(|s| s.contains(a)), v["at"].as_f64()) {
                    sp.drag(seam, at * sc, c.w as f64, c.h as f64, gutter, least);
                }
                self.place_pages();
                self.after_split();
            }
            "spaceGo" => {
                if let Some(id) = v["id"].as_str() {
                    self.switch_space(&id.to_string());
                }
            }
            "spaceNew" => {
                let name = v["name"].as_str().unwrap_or("").trim().to_string();
                self.add_space(if name.is_empty() { "Space".into() } else { name }, v["shares"].as_bool().unwrap_or(true));
            }
            "spaceDownloads" => {
                // A folder of its own for the space's downloads, or back to
                // the usual one.
                if let Some(id) = v["id"].as_str().map(str::to_string) {
                    let chosen = if v["clear"].as_bool() == Some(true) {
                        Some(None)
                    } else if cfg!(debug_assertions) && v["path"].is_string() {
                        Some(v["path"].as_str().map(str::to_string))
                    } else {
                        crate::window::pick_folder(self.hwnd, "Downloads for this space").map(Some)
                    };
                    if let (Some(chosen), Some(i)) = (chosen, self.spaces.iter().position(|s| s.id == id)) {
                        match chosen {
                            Some(p) => {
                                self.spaces[i].rest.insert("downloads".into(), json!(p));
                            }
                            None => {
                                self.spaces[i].rest.remove("downloads");
                            }
                        }
                        spaces::write(&self.spaces);
        self.sync_soon();
                        self.ui_dirty = true;
                    }
                }
            }
            "spaceEdit" => {
                if let Some(id) = v["id"].as_str() {
                    self.edit_space(id, &v);
                }
            }
            "spaceDelete" => {
                if let Some(id) = v["id"].as_str() {
                    self.delete_space(&id.to_string());
                }
            }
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
            "move" => self.move_before(id, v["before"].as_u64().map(|b| b as ViewId)),
            "duplicate" => self.duplicate(id),
            "reopen" => self.reopen(),
            "closeOthers" => {
                let ids = self.tabs.iter().filter(|t| t.id != id && t.pin.is_none()).map(|t| t.id).collect();
                self.activate(id);
                self.close_many(ids);
            }
            "closeAbove" | "closeBelow" => {
                let Some(i) = self.index(id) else { return };
                let ids = if t == "closeAbove" {
                    self.tabs[..i].iter().filter(|t| t.pin.is_none()).map(|t| t.id).collect()
                } else {
                    self.tabs[i + 1..].iter().filter(|t| t.pin.is_none()).map(|t| t.id).collect()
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
                let mut pinned = false;
                if let Some(t) = self.tab_mut(id) {
                    let n = text.trim();
                    t.name = (!n.is_empty()).then(|| n.to_string());
                    if let Some(p) = t.pin.as_mut() {
                        p.name = t.name.clone();
                        pinned = true;
                    }
                }
                if pinned {
                    self.save_pins();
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
            // The More menu: Lull's commands, as its keys run them.
            "do" => {
                let c = match v["what"].as_str().unwrap_or("") {
                    "newTab" => Some(Command::NewTab),
                    "newPrivateTab" => Some(Command::NewPrivateTab),
                    "splitView" => Some(Command::SplitView),
                    "reopen" => Some(Command::ReopenClosed),
                    "bookmarks" => Some(Command::Bookmarks),
                    "bookmark" => Some(Command::Bookmark),
                    "searchTabs" => Some(Command::SearchTabs),
                    "reader" => Some(Command::Reader),
                    "settings" => Some(Command::Settings),
                    _ => None,
                };
                if let Some(c) = c {
                    self.command(c);
                }
            }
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

    pub fn push_prefs_to_settings(&self) {
        if let Some(s) = &self.settings {
            let engines: Vec<Value> =
                address::ENGINES.iter().map(|e| json!({"key": e.0, "name": e.1})).collect();
            // With several profiles, each space named after its profile too.
            let several = self.profiles.len() > 1;
            let pname = |id: &str| self.profiles.iter().find(|p| p.id.eq_ignore_ascii_case(id)).map(|p| p.name.clone()).unwrap_or_default();
            let spaces: Vec<Value> = self.spaces.iter().map(|s| json!({"id": s.id, "name": if several { format!("{} › {}", pname(&s.profile()), s.name) } else { s.name.clone() }})).collect();
            let profiles: Vec<Value> = self.profiles.iter().map(|p| json!({"id": p.id, "name": p.name, "personal": p.is_personal(), "current": p.id.eq_ignore_ascii_case(&self.profile)})).collect();
            let sync = json!({"others": self.sync_others, "last": self.sync_last, "problem": self.sync_problem});
            let update = json!({"version": crate::updater::version(), "status": crate::updater::status()});
            s.post(&json!({"t": "prefs", "prefs": self.prefs, "engines": engines, "filters": self.filters, "spaces": spaces, "profiles": profiles, "sync": sync, "update": update}).to_string());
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
        let exts = self.ext_state();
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
                    "icon": if !t.icon_inline.is_empty() { t.icon_inline.clone() } else if t.icon.is_empty() { String::new() } else { format!("https://{ICON_HOST}/{}?v={}", t.icon, t.icon_ver) },
                    "letter": t.letter(),
                    "private": t.private.is_some(),
                    "group": t.group,
                    "pin": t.pin.as_ref().map(|p| json!({
                        "letter": p.letter, "row": p.row(), "folder": p.folder, "home": p.home,
                        "away": history::key_of(&p.home) != history::key_of(&t.url),
                    })),
                    "loading": t.loading && t.view.is_some(),
                    "asleep": (t.view.is_none() && !t.creating && !t.url.is_empty()),
                    "blank": t.blank(),
                    "muted": t.muted,
                    "audible": t.audible,
                    "blocked": t.blocked,
                    "named": t.name.is_some(),
                    "touched": t.touched,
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
            "spread": if self.spread { self.spread_state() } else { Value::Null },
            "bookmarked": active.map(|t| crate::bookmarks::for_url(&self.bookmarks, &t.url).is_some()).unwrap_or(false),
            "bookmarks": if self.bookmarks_open { json!(self.bookmarks) } else { Value::Null },
            "bookmarkCard": self.bookmark_card,
            "extensions": exts,
            "pwFill": active.filter(|t| !t.pw_fill.is_empty()).map(|t| json!({"host": crate::vault::site_of(&t.url).map(|s| s.split_once("://").map(|x| x.1.to_string()).unwrap_or(s)), "accounts": t.pw_fill})),
            "pwOffer": active.and_then(|t| t.pw_offer.as_ref()).map(|(site, user, _, changed)| json!({"host": site.split_once("://").map(|x| x.1).unwrap_or(site), "user": user, "changed": changed})),
            "active": self.active,
            "back": active.map(|t| t.can_back()).unwrap_or(false),
            "forward": active.map(|t| t.can_forward()).unwrap_or(false),
            "prefs": self.prefs,
            "folded": self.folded,
            "space": self.space,
            "folders": self.folders.get(&self.space).cloned().unwrap_or_default(),
            "groups": self.groups,
            "split": self.active_split().map(|sp| {
                let s = self.scale as f64;
                let (c, gutter, least) = (self.card, self.gutter(), self.least());
                let (pages, seams) = sp.geometry(c.w as f64, c.h as f64, gutter, least);
                let css = |r: &split::R| json!({"x": (c.x as f64 + r.x) / s, "y": (c.y as f64 + r.y) / s, "w": r.w / s, "h": r.h / s});
                json!({
                    "pages": sp.tabs.iter().zip(&pages).map(|(id, r)| { let mut v = css(r); v["id"] = json!(id); v }).collect::<Vec<_>>(),
                    "seams": seams.iter().map(|(seam, r)| {
                        let mut v = css(r);
                        match seam {
                            Seam::Lanes(l) => { v["lane"] = json!(l); }
                            Seam::Pages { lane, index } => { v["lane"] = json!(lane); v["index"] = json!(index); }
                        }
                        v["upright"] = json!(matches!((seam, sp.axis), (Seam::Lanes(_), split::Axis::Horizontal) | (Seam::Pages { .. }, split::Axis::Vertical)));
                        v
                    }).collect::<Vec<_>>(),
                    "full": sp.full(),
                    "axis": if sp.axis == split::Axis::Horizontal { "horizontal" } else { "vertical" },
                })
            }),
            "profiles": if self.profiles.len() > 1 { json!(self.profiles.iter().map(|p| json!({"id": p.id, "name": p.name, "personal": p.is_personal()})).collect::<Vec<_>>()) } else { Value::Null },
            "profile": self.profile,
            "spaces": self.spaces.iter().filter(|s| self.in_profile(s)).map(|s| json!({
                "id": s.id, "name": s.name, "glyph": s.glyph(), "icon": s.symbol(),
                "colour": s.colour, "own": s.owns_store_in(&self.profiles), "first": s.is_first(),
                "gradient": s.rest.get("gradient"), "strength": s.rest.get("strength"),
                "downloads": s.rest.get("downloads"),
            })).collect::<Vec<_>>(),
            "icons": spaces::ICONS.iter().map(|(n, label, g)| json!([n, label, g])).collect::<Vec<_>>(),
            "colours": spaces::COLOUR_NAMES,
            "anim": if self.anim.is_some() { FOLD_MS } else { 0.0 },
            "fullscreen": self.fullscreen,
            "maximized": unsafe { IsZoomed(self.hwnd) }.as_bool(),
            "card": {"x": c.x as f32 / s, "y": c.y as f32 / s, "w": c.w as f32 / s, "h": c.h as f32 / s},
            "hole": {"x": hl.x as f32 / s, "y": hl.y as f32 / s, "w": hl.w as f32 / s, "h": hl.h as f32 / s},
            "engine": address::engine_name(&self.prefs.search_engine),
            "canReopen": !self.closed.is_empty(),
            "site": active.and_then(|t| self.site_card(t)),
            "reader": active.map(|t| t.reader && self.prefs.reader_follows).unwrap_or(false),
            "picking": self.picking.is_some() && self.picking == Some(self.active),
            "hidden": self.review_state(),
        });
        let _ = self.ui.as_ref().map(|ui| ui.post_json(&state.to_string()));
    }

    // ---- saving -----------------------------------------------------------

    pub fn save_session(&self) {
        let row = |tabs: &[Tab], active: ViewId, groups: &[TabGroup], splits: &[Split]| -> Session {
            let kept = || tabs.iter().filter(|t| !t.url.is_empty() && t.private.is_none());
            let used: Vec<TabGroup> = groups.iter().filter(|g| kept().any(|t| t.group.as_ref() == Some(&g.id))).cloned().collect();
            let place = |id: ViewId| kept().position(|t| t.id == id);
            Session {
                splits: splits.iter().filter_map(|s| s.saved(place)).collect(),
                tabs: kept().map(|t| t.saved()).collect(),
                active: kept().position(|t| t.id == active).map(|i| i as i64).unwrap_or(-1),
                folded: false,
                space: None,
                groups: (!used.is_empty()).then_some(used),
            }
        };
        let mut rows: Vec<(String, Session)> = vec![(self.space.clone(), row(&self.tabs, self.active, &self.groups, &self.splits))];
        for (id, p) in &self.parked {
            rows.push((id.clone(), row(&p.tabs, p.active, &p.groups, &p.splits)));
        }
        // The first space's file also says what the window looked like.
        if !rows.iter().any(|(id, _)| id == spaces::FIRST_ID) {
            rows.push((spaces::FIRST_ID.to_string(), Session::load().unwrap_or_default()));
        }
        for (id, mut s) in rows {
            if id == spaces::FIRST_ID {
                s.folded = self.folded;
                s.space = (self.space != spaces::FIRST_ID).then(|| self.space.clone());
            }
            s.save_space(&id);
        }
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
        for t in self.tabs.iter_mut().chain(self.parked.values_mut().flat_map(|p| p.tabs.iter_mut())) {
            t.view = None;
            t.pending = Pending::None;
        }
        self.ui = None;
    }
}

/// The in-memory profile of private store `n`.
fn private_profile(n: Option<u32>) -> Option<Profile> {
    n.map(|n| Profile { name: format!("private-{n}"), private: true })
}

/// Standard base64, for a private tab's icon kept as a data: address.
fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }
}

/// How many folders deep the folder `id` goes, itself counted.
fn subtree_height(list: &[PinFolder], id: &str) -> usize {
    1 + list.iter().filter(|f| f.parent.as_deref() == Some(id)).map(|f| subtree_height(list, &f.id)).max().unwrap_or(0)
}

/// Pages that may add extensions: lull://extensions and the stores' own.
fn ext_page(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("lull://extensions") {
        return true;
    }
    matches!(
        crate::routes::site_of(&lower).as_deref(),
        Some("chromewebstore.google.com" | "microsoftedge.microsoft.com" | "addons.mozilla.org")
    ) && lower.starts_with("https://")
}

fn site_of_tab_or_empty(url: &str) -> String {
    crate::vault::site_of(url).unwrap_or_default()
}
