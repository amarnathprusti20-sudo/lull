# Lull: build plan

Lull is a small, quiet browser for Windows. It ports the design and features of
Search (the Mac browser by Office Commun, MIT licensed) and is tuned to use as
little RAM as possible.

This file is the working plan. Claude Code should follow it milestone by
milestone, building and running each milestone on the Windows laptop before
moving on.

## Ground rules

- **Name and branding.** The app is called Lull. Do not use the name "Search" or
  Search's app icon anywhere user facing. Office Commun reserves both.
- **Licence.** Lull is MIT. Any code, block rules, scripts or design taken from
  Search keep its MIT notice in `LICENSE-Search`, shipped next to the exe.
- **Crate name.** `lull-browser` (the name `lull` is taken on crates.io).
  The binary is `lull.exe`.
- **Default search engine.** Google, switchable in settings (Bing, DuckDuckGo,
  Brave Search, custom URL).
- **References.**
  - Search for Mac source (behaviour, shortcuts, block rules, reader script,
    sync file format)
  - aidma123/Search-Windows-Port (WPF + WebView2, low RAM tricks)
  - Topurrra/searchwin (WinUI 3 + WebView2, sleeping tabs via suspend)
  - Oriel (feature parity reference, folder sync compatible with Search)

## Targets

- Windows 10 and Windows 11
- x64 and ARM64 (native builds for both)
- Engine: the system Microsoft Edge WebView2 runtime. Nothing bundled.
- Windows only for v1, but keep all WebView2 code behind an `engine` module so a
  Linux backend (WebKitGTK) can be added later.

## Stack

- Rust (stable), `windows` crate, `webview2-com`
- One shared `CoreWebView2Environment` for every tab and for the UI, so there is
  only one set of browser processes
- Browser UI (sidebar, address field, Ctrl+K switcher, settings) is a small local
  HTML/CSS/JS page hosted in its own WebView2 in the same environment, served via
  `SetVirtualHostNameToFolderMapping`. It talks to Rust through `postMessage`.
- Storage: small JSON files in `%LOCALAPPDATA%\Lull\`
- Passwords: Lull's own vault in Windows Credential Manager, protected by the
  Windows account, with Search's save and fill offers (changed in M4 planning:
  WebView2's own store can't take imported passwords)
- Ad blocking: Brave's `adblock` crate (adblock-rust)
- Build tooling: `cargo`, GitHub Actions, installer via WiX or Inno Setup

## RAM strategy (balanced)

1. **Lazy restore.** Tabs from the last session come back as title + URL only.
   No WebView2 is created until the tab is clicked.
2. **Background memory target.** When a tab leaves the foreground, set its
   `MemoryUsageTargetLevel` to Low.
3. **Sleeping tabs.** After 30 minutes in the background (Settings: 5 minutes
   to never), destroy the tab's WebView2 and keep only its URL, back/forward
   pages and scroll position; it reloads when shown. (Changed in M2:
   `TrySuspendAsync` was measured to free almost nothing, ~3 MB against
   ~355 MB for unloading three busy tabs.)
4. **Never sleep** tabs that are playing audio, pinned tabs the user marks as
   "keep awake", or the visible tabs of a split view.
5. **Browser flags** passed through `AdditionalBrowserArguments`:
   `--process-per-site` and `--enable-low-end-device-mode`.
6. **Settings** expose the sleep timer (5 min to never) for people who want it
   more or less aggressive.
7. **Measure it.** Add a hidden `lull://memory` page that lists private MB per
   WebView2 process, so every milestone can be compared against Search ports.

Target: empty window under 60 MB private memory total, and noticeably less than
aidma123's port with the same 6 tabs open.

## Features for v1 (everything Search has, except iCloud)

### Tabs and layout
- Tabs down the side or across the top (toggle, Ctrl+Shift+S)
- Sidebar fold (collapse to icons)
- Pinned tabs and folders, plus tab groups for ordinary tabs (added in M4)
- Spaces: separate tab sets, switch with Alt+1 to Alt+9, optional separate
  profile (cookies) per space
- Ctrl+K: fuzzy search open and pinned tabs
- Reopen closed tab, duplicate tab, copy clean link (tracking params stripped)
- Same keyboard shortcuts as Search, with Ctrl where the Mac uses Cmd

### Address field
- One field for addresses and searches, completed from history and bookmarks
- No toolbar, no start page, no account

### Page tools
- Split view (up to four pages, side by side or stacked, draggable dividers;
  changed in M4 from two, to match Search)
- Reading mode using Search's extraction script
- Floating video (picture in picture)
- Hide page elements per site (point and click), remembered per site
- Private tabs (separate in-memory profile, nothing saved)
- Find in page

### Ad and tracker blocking
- Default: Search's own block rules
- Optional in settings: EasyList, EasyPrivacy and uBlock Origin lists through
  adblock-rust
- Network blocking via `WebResourceRequested`, cosmetic hiding via injected CSS
- Per-site pause toggle

### Import
- Bookmarks, history and passwords from Arc, Chrome, Edge, Brave, Opera, Vivaldi
  and Firefox where the data is readable; otherwise from exported files

### Sync
- No iCloud
- Folder sync: the user picks a folder (OneDrive, Dropbox, Google Drive).
  Inside it Lull uses Search's own `Search Sync` folder and file format, so
  a Mac running Search shares it (the name is on disk only, never in Lull's UI).
  Spaces, pins, bookmarks and settings sync. Use Search's file format where
  possible so a Mac running Search can read the same folder.

### Extensions
- Load unpacked extensions through WebView2's browser extension API
  (`AreBrowserExtensionsEnabled`, `AddBrowserExtensionAsync`)
- **Extension converter** (Lull specific):
  1. User pastes a Chrome Web Store link or extension ID, or drops a `.crx`/zip
  2. Lull downloads the CRX, strips the header and unpacks it to
     `%LOCALAPPDATA%\Lull\Extensions\<id>\`
  3. It reads `manifest.json` and checks every permission and API against what
     WebView2 supports
  4. It shows a report: works, works with limits, will not work
  5. It patches what it safely can (for example removes unsupported optional
     keys) and loads the extension
  6. An extensions page lists installed ones with enable, disable, remove and
     "check for update"
- **Firefox extensions** (added 2026-12-09): the same converter takes a Firefox
  add-on (an addons.mozilla.org link or a dropped `.xpi`):
  1. Lull downloads the `.xpi` (a plain zip) and unpacks it next to the
     Chrome ones
  2. It rewrites `manifest.json` into Chrome's form: drops
     `browser_specific_settings`, turns Firefox's background scripts into what
     WebView2 runs, and maps keys that differ
  3. It adds a small shim so Firefox's promise-based `browser.*` calls run on
     Chrome's `chrome.*`
  4. The report also marks Firefox-only APIs (for example `sidebarAction`,
     `proxy`, blocking `webRequest`) as "will not work"

## Milestones

Each milestone ends with: build for x64, run on the laptop, check `lull://memory`,
commit, tag.

| # | Milestone | Done when |
|---|---|---|
| 0 | Skeleton | A Rust window opens one WebView2 tab at google.com |
| 1 | Tabs and UI | Sidebar/top tabs, address field, new/close/switch tabs, session restore with lazy tabs |
| 2 | RAM | Memory target, sleeping tabs, flags, `lull://memory` page, settings for sleep timer |
| 3 | Ad blocking | Search's rules on by default, uBO lists optional, per-site pause |
| 4 | Core Search features | Spaces (with Search's extras), pins, folders, tab groups, Ctrl+K, split view, reader, floating video (Lull's own window), element hiding, private tabs |
| 5 | Data | Import from other browsers, folder sync, passwords |
| 6 | Extensions | Unpacked loading plus the converter and its report, for Chrome and Firefox extensions |
| 7 | Release | Installer, auto update, GitHub Actions, README, licences (ARM64 later, the user's choice of 2026-12-11) |

### Milestone 4 status

Done and checked in a running Lull: reader, Ctrl+K, element hiding,
private tabs (own in-memory store each, nothing written), Spaces (own
cookies and sign-ins optional, Alt+1–9, icons, colours, gradients and wash
strength, a downloads folder each, delete erases the space's store at the
next start), the spread of every space side by side, swiping between
spaces (sideways on the touchpad over the column), Move to Space, pins
(squares and rows, Ctrl+W lets a pin's page go), pin folders and live
(feed) folders, glances at pins (a picture of the page on hover) and peeks
into folded folders and groups, tab groups, Split View up to four pages,
floating video in Lull's own window, send links to a space, and profiles
(changed in M4: they swap in Lull's one window, Search's "profiles in one
window", rather than a window each). Spaces, pins, folders, groups,
splits and profiles use Search's files and formats.

Differences from Search, for Windows: only links pages open in new tabs
are sent to a space (Lull is not yet the system's browser, so there are
no links from other apps); a glance's picture is taken while the page is
on screen, as WebView2 does not draw hidden pages.

### Milestone 5 status

Done and checked in a running Lull: bookmarks in Search's bookmarks.json
(per profile), Ctrl+Shift+B keeps the page with a card to name and file it,
Ctrl+Shift+O opens the bookmarks list (folders, search, drag to move, open
all), and bookmarks lead the address field's suggestions. Import from
Chrome, Edge, Brave, Opera, Vivaldi, Arc and Firefox (bookmarks, history,
passwords) read from copies of their files, and from a bookmarks .html or a
passwords .csv. Passwords: Lull's own vault in Windows Credential Manager,
an offer to save one sent from a page (Save, Not now, Never here), a card
to fill one in, and Settings › Passwords, where one is shown or copied only
after Windows Hello. Sync through a folder in Search's format (settings,
spaces, pins, pin folders, bookmarks), checked against a Search-format file.

Differences from Search, for Windows: Chrome and Edge lock saved passwords
to themselves since 2024 ("app-bound"), so theirs come in through a .csv
exported from that browser; Lull says so after an import. Windows Hello
stands in for Touch ID. The sign-in watcher reads only a page's top
document, not sign-ins inside frames.

### Milestone 6 status

Done and checked in a running Lull: extensions on WebView2's extension
support, loaded into each store as its first page opens (with Settings ›
Extensions in every space, on by default, also into spaces with their own
sign-ins and other profiles; never private tabs). Add from a Chrome Web
Store, Edge Add-ons or Firefox Add-ons link, a .crx/.zip/.xpi file or an
unpacked folder; Firefox add-ons are converted (manifest rewritten, a
browser.* shim, background scripts in a service worker for MV3). Each has a
report (works, works with limits, won't work) and keys only other browsers
read are taken out. The puzzle button lists them, pinned ones sit beside
it, and a button opens the extension's popup in a small window. Settings
turns each on or off, pins, opens its options, updates or reloads it, and
removes it. Checked with local test extensions (a Chrome folder and a
Firefox .xpi); the store downloads were not run in testing.

### Milestone 7 status

Done: an original crescent-moon icon (assets/lull.ico) built into lull.exe
with its version (build.rs, the Windows SDK's rc.exe). A per-user Inno
Setup installer (installer/lull.iss, publisher "Lull", no admin) that
registers Lull with Windows as a browser it can offer as the default;
Settings › About Lull opens Windows' Default apps page, since Windows
leaves the choice to the person. Links from other apps go to the Lull
already open. Quiet updates (src/updater.rs): the newest GitHub Release is
looked for a minute after start and then hourly, its zip is checked
against an ECDSA P-256 signature before it is opened, and the new exe is
swapped in to start the next time Lull opens. GitHub Actions build and test every push, and a v* tag
makes the installer, signs the update zip and publishes the release.
README, MIT LICENSE and THIRD-PARTY.md added.

The update signing key (made 2026-12-12): its public half is in
assets/update-key.pub; the private key is the LULL_UPDATE_KEY Actions secret,
with a DPAPI-sealed copy in %USERPROFILE%\.lull-signing on the user's PC.
Not tested yet: a real update from a
release, and the installer on this PC.

### After Milestone 7 (2026-12-12)

- Find Extensions (lull://extensions, Settings › Extensions, the puzzle
  menu): one search for Firefox Add-ons (its public API) and the Chrome Web
  Store. Google forbids framing its store, so Chrome results open the store
  in the tab. Store pages (Chrome Web Store, Edge Add-ons, Firefox Add-ons)
  get an Add to Lull button. Checked live: uBlock Origin from Firefox
  Add-ons (converted) and Dark Reader from the Chrome Web Store both loaded
  and ran.
- Shield: EasyList and EasyPrivacy on by default (the user's choice; the
  short list alone let w3schools' ads through). Costs about 9 MB in Lull's
  own process; w3schools showed no ads after.
- Windows Hello: its answer was posted to the Settings window, which
  ignores it; now it goes to the main window.

Later: code signing (removes the SmartScreen warning), winget and Scoop
packages, Linux backend.

## Setup on the laptop

1. Install Rust: `winget install Rustlang.Rustup`, then `rustup default stable`
2. Add the ARM64 target: `rustup target add aarch64-pc-windows-msvc`
3. Install Visual Studio Build Tools with the "Desktop development with C++"
   workload (MSVC + Windows SDK)
4. Confirm the WebView2 runtime is installed (it is on Windows 11 by default)
5. Install Git and Claude Code, clone the repo, open it in Claude Code and point
   it at this file
