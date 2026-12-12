//! Engine layer. Every WebView2 call lives here so another backend
//! (for example WebKitGTK on Linux) can be added later behind the same API.
//!
//! The rest of the app sees:
//! - [`Engine`]: one shared browser environment (one set of browser processes).
//! - [`View`]: one web view (a tab, the UI page, or the settings page).
//! - [`ViewEvent`]: what a view reports back, delivered through a [`Sink`].
//! - [`Compositor`] / [`Layer`]: where visually hosted views are drawn.

mod compose;

use std::{path::Path, rc::Rc, sync::mpsc};

pub use compose::{Compositor, Layer};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler,
    ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    ContainsFullScreenElementChangedEventHandler, CursorChangedEventHandler,
    CoTaskMemPWSTR, CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, FaviconChangedEventHandler, GetFaviconCompletedHandler,
    HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler,
    ExecuteScriptCompletedHandler, LaunchingExternalUriSchemeEventHandler,
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    WebResourceRequestedEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ProcessFailedEventHandler,
    SourceChangedEventHandler, WebMessageReceivedEventHandler, ContentLoadingEventHandler, WindowCloseRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, POINT, RECT},
        Graphics::DirectComposition::IDCompositionVisual2,
        System::Com::{IStream, STREAM_SEEK_SET},
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT},
            WindowsAndMessaging::HCURSOR,
        },
    },
    core::{BOOL, Error, HSTRING, Interface, PWSTR, Result},
};

pub type ViewId = u64;

/// Pages the UI and settings views may show. Anything else is refused.
pub const UI_ORIGIN: &str = "https://lull.example/";

/// A key press seen while a view had focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub vk: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Something a view reports back to the app.
pub enum ViewEvent {
    TitleChanged(String),
    SourceChanged(String),
    Loading(bool),
    History { back: bool, forward: bool },
    /// The site's icon changed; `png` is the icon itself when it could be read.
    /// `page`: the address of the page the icon is for, read as it came.
    Favicon { uri: String, png: Option<Vec<u8>>, page: String },
    Audio(bool),
    Fullscreen(bool),
    /// The page asked for a new window (link with target=_blank, window.open).
    NewWindow(NewWindowRequest),
    /// A JSON message posted by the page (a web page's only from its top
    /// document, and only read for the blocker's hide rules).
    Message(String),
    /// A new document started in the view's top frame.
    DocStart,
    /// The page's renderer went away (crash, killed).
    Crashed,
    /// A lull:// address: answer it with [`Engine::answer`].
    Internal(InternalRequest),
    /// The page called window.close().
    CloseRequested,
    /// The pointer shape the view wants (visually hosted views).
    Cursor(HCURSOR),
    /// The tab's back/forward list, as DevTools' Page.getNavigationHistory
    /// JSON, asked for with [`View::nav_list`].
    NavList(String),
}

/// Receives events from every view. For key presses the return value says
/// whether the app used the key (then the page never sees it).
pub trait Sink {
    fn event(&self, id: ViewId, event: ViewEvent);
    fn key(&self, id: ViewId, key: KeyPress) -> bool;
    /// Whether a request for `url` (of adblock request type `kind`), made by
    /// the page at `page`, is stopped. Asked synchronously, for every request.
    fn blocks(&self, id: ViewId, url: &str, page: &str, kind: &str) -> bool;
}

/// A WebView2 profile: its own cookies and site data, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Kept in memory only (InPrivate).
    pub private: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    /// A web page tab.
    Page,
    /// Lull's own pages (UI, settings): get web messages, stay on UI_ORIGIN,
    /// no context menu or zoom.
    Ui,
}

/// Where a view is drawn.
pub enum Host {
    /// Into a DirectComposition visual inside `layer` (main window).
    Visual(IDCompositionVisual2, IDCompositionVisual2),
    /// As a child window of the parent (settings window).
    Window,
}

#[derive(Clone, Copy, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
    X(u16),
}

/// Mouse input forwarded to a visually hosted view.
#[derive(Clone, Copy, Debug)]
pub enum Mouse {
    Move,
    Down(Button),
    Up(Button),
    Double(Button),
    Wheel(i16),
    HWheel(i16),
    Leave,
}

/// One shared WebView2 environment, so every view shares one set of browser processes.
pub struct Engine {
    env: ICoreWebView2Environment,
}

/// One web view.
pub struct View {
    controller: ICoreWebView2Controller,
    comp: Option<ICoreWebView2CompositionController>,
    webview: ICoreWebView2,
    visual: Option<(IDCompositionVisual2, IDCompositionVisual2)>,
    /// The id of the script set with [`View::set_page_script`], once
    /// WebView2 has given it, and how many times it has been set.
    script: Rc<std::cell::RefCell<(Option<String>, u32)>>,
}

/// A request for a lull:// page, held open until Lull answers it.
pub struct InternalRequest {
    pub uri: String,
    args: ICoreWebView2WebResourceRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

/// One WebView2 process, for lull://memory.
pub struct ProcessReport {
    pub pid: u32,
    pub kind: &'static str,
    /// Private bytes (what Task Manager calls Memory).
    pub private: u64,
}

/// Private bytes of a process, 0 when Windows won't say.
pub fn private_bytes(pid: u32) -> u64 {
    use windows::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        c.cb = size;
        let ok = GetProcessMemoryInfo(h, (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), size).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if ok { c.PrivateUsage as u64 } else { 0 }
    }
}

fn kind_name(k: COREWEBVIEW2_PROCESS_KIND) -> &'static str {
    match k {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => "Browser",
        COREWEBVIEW2_PROCESS_KIND_RENDERER => "Pages",
        COREWEBVIEW2_PROCESS_KIND_UTILITY => "Utility",
        COREWEBVIEW2_PROCESS_KIND_SANDBOX_HELPER => "Sandbox helper",
        COREWEBVIEW2_PROCESS_KIND_GPU => "Graphics",
        COREWEBVIEW2_PROCESS_KIND_PPAPI_PLUGIN | COREWEBVIEW2_PROCESS_KIND_PPAPI_BROKER => "Plugin",
        _ => "Other",
    }
}

/// A pending request from a page to open a new window. Either hand it a new
/// view with [`NewWindowRequest::fulfill`] or drop it to cancel the popup.
pub struct NewWindowRequest {
    pub uri: String,
    pub user_initiated: bool,
    /// The width and height the page asked for (window.open's features), if any.
    pub size: Option<(u32, u32)>,
    /// The address of the frame that asked, when WebView2 says.
    pub frame: Option<String>,
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
    done: bool,
}

thread_local! {
    /// Where downloads land, when not Windows' own Downloads folder: the
    /// space on screen's own folder (Search's Space.downloads).
    static DOWNLOADS: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The folder downloads go to from now on; None for the usual one.
pub fn set_downloads_folder(folder: Option<std::path::PathBuf>) {
    DOWNLOADS.with(|d| *d.borrow_mut() = folder);
}

fn win_err(e: webview2_com::Error) -> Error {
    match e {
        webview2_com::Error::WindowsError(e) => e,
        other => Error::new(E_POINTER, format!("{other:?}")),
    }
}

fn take_string(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut s = PWSTR::null();
    if get(&mut s).is_ok() && !s.is_null() {
        CoTaskMemPWSTR::from(s).to_string()
    } else {
        String::new()
    }
}

fn take_bool(get: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut b = BOOL(0);
    get(&mut b).is_ok() && b.as_bool()
}

fn key_down(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

fn read_stream(s: &IStream) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    unsafe {
        let _ = s.Seek(0, STREAM_SEEK_SET, None);
        loop {
            let mut read = 0u32;
            let hr = s.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read));
            if hr.is_err() || read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > 1 << 20 {
                break;
            }
        }
    }
    out
}

/// Keeps note of the fields typed in on a page, so a tab holding something
/// typed and not sent isn't put to sleep (after Search's PageDrafts, see
/// LICENSE-Search). `__lullDrafts()` says whether any still holds text.
/// The adblock request type for a WebView2 resource context.
fn request_kind(c: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match c {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "subdocument",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        _ => "other",
    }
}

pub const DRAFTS_SCRIPT: &str = r#"(() => {
  if (globalThis.__lullDrafts) return;
  const fields = new Set();
  const eligible = el => el instanceof HTMLTextAreaElement || el.isContentEditable ||
    (el instanceof HTMLInputElement && ['text','email','url','tel','number','search'].includes(el.type));
  document.addEventListener('input', e => {
    const el = e.target;
    if (!e.isTrusted || !el || fields.has(el) || !eligible(el)) return;
    for (const old of fields) if (!old.isConnected) fields.delete(old);
    fields.add(el);
  }, true);
  Object.defineProperty(globalThis, '__lullDrafts', { value: () => {
    for (const el of fields) {
      if (!el.isConnected || !eligible(el)) continue;
      if (el.isContentEditable ? el.textContent.trim() : el.value.trim() && el.value !== el.defaultValue) return true;
    }
    fields.clear();
    return false;
  } });
})();"#;

/// Passed to every browser process Lull starts.
pub const BROWSER_ARGS: &str = "--process-per-site --enable-low-end-device-mode";

impl Engine {
    /// Answer a lull:// request: `build` gets every WebView2 process and
    /// returns the page's HTML.
    pub fn answer(&self, req: InternalRequest, build: impl FnOnce(Vec<ProcessReport>) -> String + 'static) {
        let env = self.env.clone();
        let finish = move |html: String| unsafe {
            let bytes = html.into_bytes();
            if let Some(stream) = windows::Win32::UI::Shell::SHCreateMemStream(Some(&bytes)) {
                if let Ok(resp) = env.CreateWebResourceResponse(
                    &stream,
                    200,
                    &HSTRING::from("OK"),
                    &HSTRING::from("Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store"),
                ) {
                    let _ = req.args.SetResponse(&resp);
                }
            }
            let _ = req.deferral.Complete();
        };
        let mut out = Vec::new();
        if let Ok(env8) = self.env.cast::<ICoreWebView2Environment8>() {
            unsafe {
                if let Ok(list) = env8.GetProcessInfos() {
                    let mut n = 0u32;
                    let _ = list.Count(&mut n);
                    for i in 0..n {
                        let Ok(info) = list.GetValueAtIndex(i) else { continue };
                        let (mut pid, mut kind) = (0i32, COREWEBVIEW2_PROCESS_KIND::default());
                        let _ = info.ProcessId(&mut pid);
                        let _ = info.Kind(&mut kind);
                        out.push(ProcessReport { pid: pid as u32, kind: kind_name(kind), private: private_bytes(pid as u32) });
                    }
                }
            }
        }
        finish(build(out));
    }

    /// Create the shared environment. Blocks (pumping messages) until ready.
    pub fn new(user_data_dir: &Path) -> Result<Self> {
        let _ = std::fs::create_dir_all(user_data_dir);
        let data_dir = HSTRING::from(user_data_dir.as_os_str());

        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                // PLAN.md's RAM flags: one renderer per site rather than per
                // tab, and Chromium's low-memory mode.
                let options = webview2_com::CoreWebView2EnvironmentOptions::default();
                options.set_additional_browser_arguments(BROWSER_ARGS.to_string());
                // Extensions (Milestone 6): loaded per profile by Lull.
                options.set_are_browser_extensions_enabled(true);
                // lull:// pages (lull://memory) are answered by Lull itself.
                let lull = webview2_com::CoreWebView2CustomSchemeRegistration::new("lull".into());
                lull.set_treat_as_secure(true);
                lull.set_has_authority_component(true);
                options.set_scheme_registrations(vec![Some(lull.into())]);
                let options: ICoreWebView2EnvironmentOptions = options.into();
                CreateCoreWebView2EnvironmentWithOptions(None, &data_dir, &options, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, env| {
                hr?;
                let _ = tx.send(env.ok_or_else(|| Error::from(E_POINTER)));
                Ok(())
            }),
        )
        .map_err(win_err)?;

        let env = rx.recv().map_err(|_| Error::from(E_POINTER))??;
        Ok(Self { env })
    }

    /// Start creating a view. `done` runs later, from the message loop, once
    /// the view exists. The view starts hidden.
    pub fn create_view(
        &self,
        parent: HWND,
        id: ViewId,
        kind: ViewKind,
        host: Host,
        sink: Rc<dyn Sink>,
        done: impl FnOnce(Result<View>) + 'static,
    ) -> Result<()> {
        self.create_view_in(None, parent, id, kind, host, sink, done)
    }

    /// As `create_view`, in a WebView2 profile of its own: its own cookies
    /// and site data (a space that keeps its own sign-ins), or, private,
    /// kept only in memory and gone with the last view in it. All profiles
    /// share this environment's browser process.
    #[allow(clippy::too_many_arguments)]
    pub fn create_view_in(
        &self,
        profile: Option<&Profile>,
        parent: HWND,
        id: ViewId,
        kind: ViewKind,
        host: Host,
        sink: Rc<dyn Sink>,
        done: impl FnOnce(Result<View>) + 'static,
    ) -> Result<()> {
        let options = match profile {
            None => None,
            Some(p) => {
                let env10: ICoreWebView2Environment10 = self.env.cast()?;
                let o = unsafe { env10.CreateCoreWebView2ControllerOptions()? };
                unsafe {
                    o.SetProfileName(&HSTRING::from(p.name.as_str()))?;
                    o.SetIsInPrivateModeEnabled(p.private)?;
                }
                Some((env10, o))
            }
        };
        match host {
            Host::Visual(visual, layer) => {
                let env3: ICoreWebView2Environment3 = self.env.cast()?;
                let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(
                    Box::new(move |hr, comp| {
                        let result = hr
                            .and_then(|_| comp.ok_or_else(|| Error::from(E_POINTER)))
                            .and_then(|comp| {
                                unsafe { comp.SetRootVisualTarget(&visual)? };
                                let controller = comp.cast()?;
                                View::setup(controller, Some(comp), Some((visual, layer)), id, kind, sink)
                            });
                        done(result);
                        Ok(())
                    }),
                );
                match &options {
                    Some((env10, o)) => unsafe { env10.CreateCoreWebView2CompositionControllerWithOptions(parent, o, &handler) },
                    None => unsafe { env3.CreateCoreWebView2CompositionController(parent, &handler) },
                }
            }
            Host::Window => {
                let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |hr, controller| {
                        let result = hr
                            .and_then(|_| controller.ok_or_else(|| Error::from(E_POINTER)))
                            .and_then(|c| View::setup(c, None, None, id, kind, sink));
                        done(result);
                        Ok(())
                    },
                ));
                match &options {
                    Some((env10, o)) => unsafe { env10.CreateCoreWebView2ControllerWithOptions(parent, o, &handler) },
                    None => unsafe { self.env.CreateCoreWebView2Controller(parent, &handler) },
                }
            }
        }
    }
}

impl View {
    fn setup(
        controller: ICoreWebView2Controller,
        comp: Option<ICoreWebView2CompositionController>,
        visual: Option<(IDCompositionVisual2, IDCompositionVisual2)>,
        id: ViewId,
        kind: ViewKind,
        sink: Rc<dyn Sink>,
    ) -> Result<Self> {
        let webview = unsafe { controller.CoreWebView2()? };
        let mut token = 0i64;

        unsafe {
            controller.SetIsVisible(false)?;
            let settings = webview.Settings()?;

            if kind == ViewKind::Ui {
                settings.SetAreDefaultContextMenusEnabled(false)?;
                settings.SetIsZoomControlEnabled(false)?;
                settings.SetIsStatusBarEnabled(false)?;
                settings.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
                // Transparent where the UI page draws nothing: the page card shows through.
                if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
                    let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 });
                }
                // A windowed UI page (Settings) draws its own title band:
                // `app-region: drag` in its CSS moves the window.
                if comp.is_none() {
                    if let Ok(s9) = settings.cast::<ICoreWebView2Settings9>() {
                        let _ = s9.SetIsNonClientRegionSupportEnabled(true);
                    }
                }

                let s = sink.clone();
                webview.add_WebMessageReceived(
                    &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let json = take_string(|p| args.WebMessageAsJson(p));
                            s.event(id, ViewEvent::Message(json));
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;

                // Lull's own pages never leave their origin.
                webview.add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            let uri = take_string(|p| args.Uri(p));
                            if !uri.starts_with(UI_ORIGIN) {
                                args.SetCancel(true)?;
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            } else {
                Self::page_events(&webview, id, &sink)?;
            }

            if let Some(comp) = &comp {
                let s = sink.clone();
                comp.add_CursorChanged(
                    &CursorChangedEventHandler::create(Box::new(move |c, _| {
                        if let Some(c) = c {
                            let mut h = HCURSOR::default();
                            if c.Cursor(&mut h).is_ok() && !h.is_invalid() {
                                s.event(id, ViewEvent::Cursor(h));
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }

            let s = sink;
            controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                    args.KeyEventKind(&mut kind)?;
                    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                    {
                        return Ok(());
                    }
                    let mut vk = 0u32;
                    args.VirtualKey(&mut vk)?;
                    let key = KeyPress {
                        vk,
                        ctrl: key_down(VK_CONTROL.0),
                        shift: key_down(VK_SHIFT.0),
                        alt: key_down(VK_MENU.0),
                    };
                    if s.key(id, key) {
                        args.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        Ok(Self { controller, comp, webview, visual, script: Rc::default() })
    }

    unsafe fn page_events(webview: &ICoreWebView2, id: ViewId, sink: &Rc<dyn Sink>) -> Result<()> {
        let s = sink.clone();
        let mut token = 0i64;
        unsafe {
            // Every request, from every frame and worker: lull:// pages are
            // answered by Lull, and the blocker is asked about the rest.
            let all = HSTRING::from("*");
            match webview.cast::<ICoreWebView2_22>() {
                Ok(wv22) => wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &all,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?,
                Err(_) => webview.AddWebResourceRequestedFilter(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
            }
            // The address the main frame is on its way to: its own document
            // request is never the blocker's to stop.
            let heading = Rc::new(std::cell::RefCell::new(String::new()));
            let h = heading.clone();
            webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        *h.borrow_mut() = take_string(|p| args.Uri(p));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            webview.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |wv, args| {
                    let Some(args) = args else { return Ok(()) };
                    let request = args.Request()?;
                    let uri = take_string(|p| request.Uri(p));
                    if uri.starts_with("lull://") {
                        let deferral = args.GetDeferral()?;
                        s.event(id, ViewEvent::Internal(InternalRequest { uri, args, deferral }));
                        return Ok(());
                    }
                    let Some(wv) = wv else { return Ok(()) };
                    let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                    args.ResourceContext(&mut context)?;
                    if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && *heading.borrow() == uri {
                        return Ok(());
                    }
                    let page = take_string(|p| wv.Source(p));
                    if s.blocks(id, &uri, &page, request_kind(context)) {
                        if let Ok(env) = wv.cast::<ICoreWebView2_2>().and_then(|w| w.Environment()) {
                            let resp = env.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), &HSTRING::new())?;
                            args.SetResponse(&resp)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        unsafe {
            webview.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(DRAFTS_SCRIPT),
                &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
            )?;
        }
        let mut token = 0i64;
        unsafe {
            // A clicked email or phone link goes straight to the app Windows
            // has for it, as the original does; any other app link keeps
            // WebView2's own "Open …?" question.
            if let Ok(wv18) = webview.cast::<ICoreWebView2_18>() {
                wv18.add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                        let Some(args) = args else { return Ok(()) };
                        let uri = take_string(|p| args.Uri(p));
                        let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
                        let clicked = take_bool(|b| args.IsUserInitiated(b));
                        if clicked && (scheme == "mailto" || scheme == "tel") {
                            args.SetCancel(true)?;
                            windows::Win32::UI::Shell::ShellExecuteW(
                                None,
                                &HSTRING::from("open"),
                                &HSTRING::from(uri),
                                None,
                                None,
                                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                            );
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }

            let s = sink.clone();
            webview.add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _| {
                    if let Some(wv) = wv {
                        s.event(id, ViewEvent::TitleChanged(take_string(|p| wv.DocumentTitle(p))));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |wv, _| {
                    if let Some(wv) = wv {
                        s.event(id, ViewEvent::SourceChanged(take_string(|p| wv.Source(p))));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, _| {
                    s.event(id, ViewEvent::DocStart);
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let json = take_string(|p| args.WebMessageAsJson(p));
                        s.event(id, ViewEvent::Message(json));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, _| {
                    s.event(id, ViewEvent::Loading(true));
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                    s.event(id, ViewEvent::Loading(false));
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |wv, _| {
                    if let Some(wv) = wv {
                        let back = take_bool(|p| wv.CanGoBack(p));
                        let forward = take_bool(|p| wv.CanGoForward(p));
                        s.event(id, ViewEvent::History { back, forward });
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_ContainsFullScreenElementChanged(
                &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |wv, _| {
                    if let Some(wv) = wv {
                        let full = take_bool(|p| wv.ContainsFullScreenElement(p));
                        s.event(id, ViewEvent::Fullscreen(full));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    s.event(id, ViewEvent::CloseRequested);
                    Ok(())
                })),
                &mut token,
            )?;

            let s = sink.clone();
            webview.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                        args.ProcessFailedKind(&mut kind)?;
                        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                            || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                        {
                            s.event(id, ViewEvent::Crashed);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            if let Ok(wv8) = webview.cast::<ICoreWebView2_8>() {
                let s = sink.clone();
                wv8.add_IsDocumentPlayingAudioChanged(
                    &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |wv, _| {
                        if let Some(wv8) = wv.and_then(|w| w.cast::<ICoreWebView2_8>().ok()) {
                            let on = take_bool(|p| wv8.IsDocumentPlayingAudio(p));
                            s.event(id, ViewEvent::Audio(on));
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }

            if let Ok(wv4) = webview.cast::<ICoreWebView2_4>() {
                wv4.add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else { return Ok(()) };
                        let Some(folder) = DOWNLOADS.with(|d| d.borrow().clone()) else { return Ok(()) };
                        if !folder.is_dir() {
                            return Ok(());
                        }
                        // The name WebView2 chose (made unique there), in the
                        // space's folder instead; unique there too.
                        let chosen = take_string(|p| args.ResultFilePath(p));
                        let name = Path::new(&chosen).file_name().map(|n| n.to_owned()).unwrap_or_else(|| "download".into());
                        let mut target = folder.join(&name);
                        let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        let ext = Path::new(&name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                        let mut n = 1;
                        while target.exists() && n < 1000 {
                            target = folder.join(format!("{stem} ({n}){ext}"));
                            n += 1;
                        }
                        args.SetResultFilePath(&HSTRING::from(target.as_os_str()))
                    })),
                    &mut token,
                )?;
            }

            // Picture in Picture on the right-click menu of a page with a
            // video. WebView2 has its own only on the video itself, which
            // sites like YouTube cover with their controls.
            if let (Ok(wv11), Ok(env9)) = (
                webview.cast::<ICoreWebView2_11>(),
                webview.cast::<ICoreWebView2_2>().and_then(|w| w.Environment()).and_then(|e| e.cast::<ICoreWebView2Environment9>()),
            ) {
                wv11.add_ContextMenuRequested(
                    &ContextMenuRequestedEventHandler::create(Box::new(move |wv, args| {
                        let (Some(wv), Some(args)) = (wv, args) else { return Ok(()) };
                        let items = args.MenuItems()?;
                        let mut count = 0u32;
                        items.Count(&mut count)?;
                        for i in 0..count {
                            // WebView2 spells its own "pictureInPciture".
                            let name = take_string(|p| items.GetValueAtIndex(i)?.Name(p)).to_ascii_lowercase();
                            if name.starts_with("pictureinp") {
                                return Ok(());
                            }
                        }
                        let mut at = POINT::default();
                        args.Location(&mut at)?;
                        let deferral = args.GetDeferral()?;
                        let (env9, wv2) = (env9.clone(), wv.clone());
                        let asked = ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
                            if hr.is_ok() && json == "true" {
                                if let Ok(item) = env9.CreateContextMenuItem(&HSTRING::from("Picture in Picture"), None::<&IStream>, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND) {
                                    let wv = wv2.clone();
                                    let mut t = 0i64;
                                    let _ = item.add_CustomItemSelected(
                                        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                                            // Through DevTools, as a user's press: a page may
                                            // open Picture in Picture only on one.
                                            let js = format!(
                                                "(()=>{{let v=document.elementsFromPoint({x},{y}).find(e=>e.tagName==='VIDEO');\
                                                 const a=[...document.querySelectorAll('video')].filter(e=>e.readyState>0);\
                                                 if(!v)v=a.find(e=>!e.paused)||a.sort((p,q)=>q.clientWidth*q.clientHeight-p.clientWidth*p.clientHeight)[0];\
                                                 if(!v)return;if(document.pictureInPictureElement===v){{document.exitPictureInPicture();return;}}\
                                                 v.disablePictureInPicture=false;v.requestPictureInPicture().catch(()=>{{}});}})()",
                                                x = at.x,
                                                y = at.y
                                            );
                                            let params = serde_json::json!({"expression": js, "userGesture": true}).to_string();
                                            let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
                                            wv.CallDevToolsProtocolMethod(&HSTRING::from("Runtime.evaluate"), &HSTRING::from(params), &done)
                                        })),
                                        &mut t,
                                    );
                                    let _ = items.InsertValueAtIndex(0, &item);
                                }
                            }
                            deferral.Complete()
                        }));
                        wv.ExecuteScript(&HSTRING::from("[...document.querySelectorAll('video')].some(e=>e.readyState>0)"), &asked)
                    })),
                    &mut token,
                )?;
            }

            if let Ok(wv15) = webview.cast::<ICoreWebView2_15>() {
                let s = sink.clone();
                wv15.add_FaviconChanged(
                    &FaviconChangedEventHandler::create(Box::new(move |wv, _| {
                        let Some(wv15) = wv.and_then(|w| w.cast::<ICoreWebView2_15>().ok()) else {
                            return Ok(());
                        };
                        let uri = take_string(|p| wv15.FaviconUri(p));
                        let page = take_string(|p| wv15.Source(p));
                        if uri.is_empty() {
                            s.event(id, ViewEvent::Favicon { uri, png: None, page });
                            return Ok(());
                        }
                        let s2 = s.clone();
                        let wv_done = wv15.clone();
                        let handler = GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                            let png = if hr.is_ok() { stream.as_ref().map(read_stream) } else { None };
                            let png = png.filter(|b| !b.is_empty());
                            // Gone to another page while it was fetched: the
                            // icon is that page's, or nobody's; dropped.
                            let now = take_string(|p| wv_done.Source(p));
                            let page = if now == page { page.clone() } else { String::new() };
                            s2.event(id, ViewEvent::Favicon { uri: uri.clone(), png, page });
                            Ok(())
                        }));
                        wv15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &handler)
                    })),
                    &mut token,
                )?;
            }

            let s = sink.clone();
            webview.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let uri = take_string(|p| args.Uri(p));
                        let user_initiated = take_bool(|p| args.IsUserInitiated(p));
                        let deferral = args.GetDeferral()?;
                        let size = args.WindowFeatures().ok().and_then(|f| {
                            let has = take_bool(|p| f.HasSize(p));
                            let (mut w, mut h) = (0u32, 0u32);
                            let _ = f.Width(&mut w);
                            let _ = f.Height(&mut h);
                            has.then_some((w, h))
                        });
                        let frame = args
                            .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
                            .and_then(|a| a.OriginalSourceFrameInfo())
                            .ok()
                            .map(|f| take_string(|p| f.Source(p)))
                            .filter(|f| !f.is_empty());
                        s.event(
                            id,
                            ViewEvent::NewWindow(NewWindowRequest {
                                uri,
                                user_initiated,
                                size,
                                frame,
                                args,
                                deferral,
                                done: false,
                            }),
                        );
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }

    pub fn navigate(&self, url: &str) -> Result<()> {
        unsafe { self.webview.Navigate(&HSTRING::from(url)) }
    }

    /// Size the view. For a visually hosted view the position comes from its
    /// layer, so only the size matters; for a windowed one it is the rect.
    pub fn set_bounds(&self, rect: RECT) -> Result<()> {
        unsafe { self.controller.SetBounds(rect) }
    }

    /// The page moved into another window, drawn into `visual` there
    /// (the floating video); `None` takes it back home to `parent`.
    pub fn rehost(&self, parent: HWND, visual: Option<&IDCompositionVisual2>) -> Result<()> {
        unsafe {
            self.controller.SetParentWindow(parent)?;
            if let Some(comp) = &self.comp {
                match visual {
                    Some(v) => comp.SetRootVisualTarget(v)?,
                    None => {
                        if let Some((home, _)) = &self.visual {
                            comp.SetRootVisualTarget(home)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// A page at `x`, `y` inside its layer, `w` by `h` (Split View); a view
    /// in a window of its own is only sized.
    pub fn place_at(&self, x: i32, y: i32, w: i32, h: i32) -> Result<()> {
        if let Some((child, _)) = &self.visual {
            unsafe {
                child.SetOffsetX2(x as f32)?;
                child.SetOffsetY2(y as f32)?;
            }
        }
        self.set_bounds(RECT { left: 0, top: 0, right: w.max(1), bottom: h.max(1) })
    }

    /// A tab out of sight asks its page to keep less in memory (PLAN.md's
    /// background memory target); back on screen, it goes back to normal.
    pub fn set_memory_low(&self, low: bool) -> Result<()> {
        let wv19: ICoreWebView2_19 = self.webview.cast()?;
        let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        unsafe { wv19.SetMemoryUsageTargetLevel(level) }
    }

    /// Put the page to sleep: its timers and scripts stop and WebView2 gives
    /// back what memory it can. Only a hidden view can be. It wakes by
    /// Run a script in the page and hand its JSON result to `done`
    /// ("null" when it failed).
    /// The script every new document in this view runs first, replacing the
    /// one set before (empty: none). Pages already open keep the old one
    /// until they load again.
    pub fn set_page_script(&self, js: &str) {
        let generation = {
            let mut s = self.script.borrow_mut();
            if let Some(old) = s.0.take() {
                unsafe {
                    let _ = self.webview.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
                }
            }
            s.1 += 1;
            s.1
        };
        if js.is_empty() {
            return;
        }
        let slot = self.script.clone();
        let wv = self.webview.clone();
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |hr, id| {
            if hr.is_ok() {
                let mut s = slot.borrow_mut();
                if s.1 == generation {
                    s.0 = Some(id);
                } else {
                    // Set again meanwhile: this one is already out of date.
                    unsafe {
                        let _ = wv.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id));
                    }
                }
            }
            Ok(())
        }));
        unsafe {
            let _ = self.webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(js), &handler);
        }
    }

    pub fn eval(&self, js: &str, done: impl FnOnce(String) + 'static) -> Result<()> {
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
            done(if hr.is_ok() { json } else { "null".into() });
            Ok(())
        }));
        unsafe { self.webview.ExecuteScript(&HSTRING::from(js), &handler) }
    }

    pub fn set_visible(&self, visible: bool) -> Result<()> {
        unsafe { self.controller.SetIsVisible(visible) }
    }

    pub fn focus(&self) -> Result<()> {
        unsafe { self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) }
    }

    pub fn reload(&self) -> Result<()> {
        unsafe { self.webview.Reload() }
    }

    /// Reload without the cache (DevTools protocol: WebView2 has no direct call).
    pub fn reload_hard(&self) -> Result<()> {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            self.webview.CallDevToolsProtocolMethod(
                &HSTRING::from("Page.reload"),
                &HSTRING::from(r#"{"ignoreCache":true}"#),
                &done,
            )
        }
    }

    /// A small picture of the page as it is on screen (DevTools
    /// Page.captureScreenshot), as base64 JPEG, handed to `done`. A page not
    /// on screen is not drawn, and never answers: ask before hiding it.
    pub fn picture(&self, w: i32, h: i32, scale: f64, done: impl FnOnce(String) + 'static) -> Result<()> {
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
            if hr.is_ok() {
                if let Some(data) = serde_json::from_str::<serde_json::Value>(&json).ok().and_then(|v| v["data"].as_str().map(str::to_string)) {
                    done(data);
                }
            }
            Ok(())
        }));
        let params = format!(r#"{{"format":"jpeg","quality":62,"clip":{{"x":0,"y":0,"width":{w},"height":{h},"scale":{scale}}}}}"#);
        unsafe { self.webview.CallDevToolsProtocolMethod(&HSTRING::from("Page.captureScreenshot"), &HSTRING::from(params), &handler) }
    }

    /// The page's back/forward list (DevTools Page.getNavigationHistory:
    /// `{currentIndex, entries: [{id, url, title}]}`), handed to `done`.
    pub fn nav_list(&self, done: impl FnOnce(String) + 'static) -> Result<()> {
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
            if hr.is_ok() {
                done(json);
            }
            Ok(())
        }));
        unsafe {
            self.webview.CallDevToolsProtocolMethod(
                &HSTRING::from("Page.getNavigationHistory"),
                &HSTRING::from("{}"),
                &handler,
            )
        }
    }

    /// Load `url` in place of the current history entry (location.replace),
    /// so the back/forward list doesn't grow.
    pub fn replace(&self, url: &str) -> Result<()> {
        let js = format!("location.replace({})", serde_json::to_string(url).unwrap_or_default());
        let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe { self.webview.ExecuteScript(&HSTRING::from(js), &done) }
    }

    /// Go straight to one entry of [`View::nav_list`], however far away.
    pub fn go_to_entry(&self, entry: i64) -> Result<()> {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            self.webview.CallDevToolsProtocolMethod(
                &HSTRING::from("Page.navigateToHistoryEntry"),
                &HSTRING::from(format!(r#"{{"entryId":{entry}}}"#)),
                &done,
            )
        }
    }

    /// The extensions in this view's profile: (id, name, enabled).
    pub fn extensions(&self, done: impl FnOnce(Vec<(String, String, bool)>) + 'static) -> Result<()> {
        let wv13: ICoreWebView2_13 = self.webview.cast()?;
        let p7: ICoreWebView2Profile7 = unsafe { wv13.Profile()? }.cast()?;
        let handler = webview2_com::ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
            let mut out = Vec::new();
            if let (Ok(()), Some(list)) = (hr, list) {
                let mut n = 0u32;
                unsafe {
                    let _ = list.Count(&mut n);
                    for i in 0..n {
                        let Ok(e) = list.GetValueAtIndex(i) else { continue };
                        let mut id = windows::core::PWSTR::null();
                        let mut name = windows::core::PWSTR::null();
                        let mut on = windows::core::BOOL::default();
                        let _ = e.Id(&mut id);
                        let _ = e.Name(&mut name);
                        let _ = e.IsEnabled(&mut on);
                        out.push((CoTaskMemPWSTR::from(id).to_string(), CoTaskMemPWSTR::from(name).to_string(), on.as_bool()));
                    }
                }
            }
            done(out);
            Ok(())
        }));
        unsafe { p7.GetBrowserExtensions(&handler) }
    }

    /// Loads an unpacked extension's folder into this view's profile; `done`
    /// gets its id, or the reason WebView2 gave.
    pub fn add_extension(&self, folder: &str, done: impl FnOnce(std::result::Result<String, String>) + 'static) -> Result<()> {
        let wv13: ICoreWebView2_13 = self.webview.cast()?;
        let p7: ICoreWebView2Profile7 = unsafe { wv13.Profile()? }.cast()?;
        let handler = webview2_com::ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, e| {
            match (hr, e) {
                (Ok(()), Some(e)) => unsafe {
                    let mut id = windows::core::PWSTR::null();
                    let _ = e.Id(&mut id);
                    done(Ok(CoTaskMemPWSTR::from(id).to_string()));
                },
                (Err(err), _) => done(Err(err.message())),
                _ => done(Err("no extension".into())),
            }
            Ok(())
        }));
        unsafe { p7.AddBrowserExtension(&HSTRING::from(folder), &handler) }
    }

    /// Turns an extension in this view's profile on or off, or removes it.
    pub fn extension_set(&self, id: &str, enable: Option<bool>) -> Result<()> {
        let wv13: ICoreWebView2_13 = self.webview.cast()?;
        let p7: ICoreWebView2Profile7 = unsafe { wv13.Profile()? }.cast()?;
        let want = id.to_string();
        let handler = webview2_com::ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
            if let (Ok(()), Some(list)) = (hr, list) {
                let mut n = 0u32;
                unsafe {
                    let _ = list.Count(&mut n);
                    for i in 0..n {
                        let Ok(e) = list.GetValueAtIndex(i) else { continue };
                        let mut id = windows::core::PWSTR::null();
                        let _ = e.Id(&mut id);
                        if CoTaskMemPWSTR::from(id).to_string() != want {
                            continue;
                        }
                        match enable {
                            Some(on) => {
                                let _ = e.Enable(on, &webview2_com::BrowserExtensionEnableCompletedHandler::create(Box::new(|_| Ok(()))));
                            }
                            None => {
                                let _ = e.Remove(&webview2_com::BrowserExtensionRemoveCompletedHandler::create(Box::new(|_| Ok(()))));
                            }
                        }
                    }
                }
            }
            Ok(())
        }));
        unsafe { p7.GetBrowserExtensions(&handler) }
    }

    /// light | dark | anything else follows Windows. Applies to every view
    /// sharing this profile, pages included.
    pub fn set_color_scheme(&self, look: &str) -> Result<()> {
        let wv13: ICoreWebView2_13 = self.webview.cast()?;
        let scheme = match look {
            "light" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            "dark" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            _ => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        };
        unsafe { wv13.Profile()?.SetPreferredColorScheme(scheme) }
    }

    pub fn stop(&self) -> Result<()> {
        unsafe { self.webview.Stop() }
    }

    pub fn go_back(&self) -> Result<()> {
        unsafe { self.webview.GoBack() }
    }

    pub fn go_forward(&self) -> Result<()> {
        unsafe { self.webview.GoForward() }
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        let wv8: ICoreWebView2_8 = self.webview.cast()?;
        unsafe { wv8.SetIsMuted(muted) }
    }

    /// Send a JSON message to the page (`window.chrome.webview` "message" event).
    pub fn post_json(&self, json: &str) -> Result<()> {
        unsafe { self.webview.PostWebMessageAsJson(&HSTRING::from(json)) }
    }

    /// Serve a local folder at `https://<host>/`.
    pub fn map_folder(&self, host: &str, folder: &Path) -> Result<()> {
        let wv3: ICoreWebView2_3 = self.webview.cast()?;
        unsafe {
            wv3.SetVirtualHostNameToFolderMapping(
                &HSTRING::from(host),
                &HSTRING::from(folder.as_os_str()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
            )
        }
    }

    /// Tell WebView2 the parent window moved, so dropdowns and popups line up.
    pub fn notify_parent_moved(&self) {
        unsafe {
            let _ = self.controller.NotifyParentWindowPositionChanged();
        }
    }

    /// Forward mouse input. `at` is relative to the view's top-left corner.
    pub fn send_mouse(&self, mouse: Mouse, keys: u32, at: POINT) {
        let Some(comp) = &self.comp else { return };
        use Button::*;
        let (kind, data) = match mouse {
            Mouse::Move => (COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE, 0),
            Mouse::Leave => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, 0),
            Mouse::Wheel(d) => (COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, d as i32 as u32),
            Mouse::HWheel(d) => (COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL, d as i32 as u32),
            Mouse::Down(Left) => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, 0),
            Mouse::Down(Right) => (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN, 0),
            Mouse::Down(Middle) => (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN, 0),
            Mouse::Down(X(n)) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN, n as u32),
            Mouse::Up(Left) => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP, 0),
            Mouse::Up(Right) => (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP, 0),
            Mouse::Up(Middle) => (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP, 0),
            Mouse::Up(X(n)) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, n as u32),
            Mouse::Double(Left) => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOUBLE_CLICK, 0),
            Mouse::Double(Right) => (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOUBLE_CLICK, 0),
            Mouse::Double(Middle) => (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOUBLE_CLICK, 0),
            Mouse::Double(X(n)) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOUBLE_CLICK, n as u32),
        };
        unsafe {
            let _ = comp.SendMouseInput(kind, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(keys as i32), data, at);
        }
    }

    /// The cursor the page wants right now (visually hosted views only).
    pub fn cursor(&self) -> Option<HCURSOR> {
        let comp = self.comp.as_ref()?;
        let mut c = HCURSOR::default();
        unsafe { comp.Cursor(&mut c).ok()? };
        (!c.is_invalid()).then_some(c)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.Close();
        }
        if let Some((visual, layer)) = &self.visual {
            compose::detach(layer, visual);
        }
    }
}

impl NewWindowRequest {
    /// Make `view` the new window. `view` must be fresh (never navigated).
    pub fn fulfill(mut self, view: &View) -> Result<()> {
        self.done = true;
        unsafe {
            let r = self.args.SetNewWindow(&view.webview);
            let _ = self.args.SetHandled(true);
            let _ = self.deferral.Complete();
            r
        }
    }
}

impl Drop for NewWindowRequest {
    fn drop(&mut self) {
        if !self.done {
            // Cancel: no popup window, nothing opened.
            unsafe {
                let _ = self.args.SetHandled(true);
                let _ = self.deferral.Complete();
            }
        }
    }
}
