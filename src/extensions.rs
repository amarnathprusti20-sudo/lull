//! Extensions (Milestone 6): Chrome extensions on WebView2's extension
//! support, and Firefox add-ons converted to run there. Behaviour after
//! Search's Extensions.swift and Crx.swift (MIT, see LICENSE-Search): the
//! More menu with a list, pins beside the address, a popup when one is pressed.
//!
//! Installed ones live in %LOCALAPPDATA%\Lull\Extensions\<key>\, listed in
//! extensions.json. WebView2 keeps extensions per profile (store), so Lull
//! loads the list into each store as its first page opens.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub works: Vec<String>,
    pub limited: Vec<String>,
    pub wont: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Ext {
    /// Its folder's name under Extensions (or, for an unpacked folder of
    /// your own, a key for it).
    pub key: String,
    /// WebView2's id for it, once loaded.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// "chrome", "firefox", "file" or "folder".
    pub source: String,
    /// The store id (Chrome), the add-on's slug (Firefox) or a folder path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub pinned: bool,
    /// Its popup page, inside its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<String>,
    /// Its icon, inside its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub report: Report,
}

fn yes() -> bool {
    true
}

pub fn root() -> PathBuf {
    crate::store::file("Extensions")
}

impl Ext {
    pub fn folder(&self) -> PathBuf {
        match (&self.source[..], &self.from) {
            ("folder", Some(p)) => PathBuf::from(p),
            _ => root().join(&self.key),
        }
    }
}

pub fn read() -> Vec<Ext> {
    crate::store::read_json(&crate::store::file("extensions.json")).unwrap_or_default()
}

pub fn write(list: &[Ext]) {
    crate::store::write_json(&crate::store::file("extensions.json"), &list);
}

// ---- what was given ----------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Wanted {
    Chrome(String),
    Firefox(String),
}

/// A Chrome Web Store link or bare id, or an addons.mozilla.org link.
pub fn wanted(text: &str) -> Option<Wanted> {
    let t = text.trim();
    let is_id = |s: &str| s.len() == 32 && s.chars().all(|c| ('a'..='p').contains(&c));
    if is_id(t) {
        return Some(Wanted::Chrome(t.to_string()));
    }
    let lower = t.to_ascii_lowercase();
    if lower.contains("chromewebstore.google.com") || lower.contains("chrome.google.com/webstore") || lower.contains("microsoftedge.microsoft.com/addons") {
        let path = t.split(['?', '#']).next().unwrap_or(t);
        return path.split('/').find(|p| is_id(p)).map(|p| Wanted::Chrome(p.to_string()));
    }
    if lower.contains("addons.mozilla.org") {
        let path = t.split(['?', '#']).next().unwrap_or(t);
        let parts: Vec<&str> = path.split('/').collect();
        let at = parts.iter().position(|p| *p == "addon")?;
        let slug = parts.get(at + 1).filter(|s| !s.is_empty())?;
        return Some(Wanted::Firefox(slug.to_string()));
    }
    None
}

/// Where a store's package is fetched from.
pub fn package_url(w: &Wanted) -> String {
    match w {
        Wanted::Chrome(id) => format!(
            "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=131.0.0.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
        ),
        Wanted::Firefox(slug) => format!("https://addons.mozilla.org/api/v5/addons/addon/{slug}/"),
    }
}

/// From AMO's answer about an add-on, its newest file's address.
pub fn firefox_file(answer: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(answer).ok()?;
    v["current_version"]["file"]["url"].as_str().map(str::to_string)
}

// ---- unpacking -------------------------------------------------------------------------

/// A .crx's zip, its header taken off; a .zip or .xpi as it is.
pub fn zip_of(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() < 16 || &bytes[..4] != b"Cr24" {
        return (bytes.len() > 4 && &bytes[..2] == b"PK").then_some(bytes);
    }
    let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
    let start = match u32_at(4) {
        3 => 12 + u32_at(8),
        2 => 16 + u32_at(8) + u32_at(12),
        _ => return None,
    };
    bytes.get(start..).filter(|z| z.len() > 4 && &z[..2] == b"PK")
}

/// Unpacks into `into` (made empty first), refusing any name that would
/// land outside it. A single top folder holding manifest.json is lifted.
pub fn unpack(zip: &[u8], into: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(into);
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| format!("not a package Lull can open ({e})"))?;
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = f.enclosed_name() else { continue };
        let out = into.join(name);
        if f.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        total += f.size();
        if total > 500 * 1024 * 1024 {
            return Err("the package is too large".into());
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        std::fs::write(&out, buf).map_err(|e| e.to_string())?;
    }
    if !into.join("manifest.json").exists() {
        let dirs: Vec<PathBuf> = std::fs::read_dir(into).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        if let [only] = &dirs[..] {
            if only.is_dir() && only.join("manifest.json").exists() {
                let tmp = into.with_extension("lift");
                let _ = std::fs::remove_dir_all(&tmp);
                std::fs::rename(only, &tmp).map_err(|e| e.to_string())?;
                std::fs::remove_dir_all(into).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, into).map_err(|e| e.to_string())?;
            }
        }
    }
    if !into.join("manifest.json").exists() {
        return Err("there is no manifest.json in it".into());
    }
    Ok(())
}

pub fn read_manifest(folder: &Path) -> Option<Value> {
    let bytes = std::fs::read(folder.join("manifest.json")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// A manifest's own name or description in its default language, when it
/// says __MSG_name__.
pub fn localized(folder: &Path, m: &Value, text: &str) -> String {
    let Some(key) = text.strip_prefix("__MSG_").and_then(|t| t.strip_suffix("__")) else { return text.to_string() };
    let lang = m["default_locale"].as_str().unwrap_or("en");
    for l in [lang, "en", "en_US"] {
        let Some(msgs) = std::fs::read(folder.join("_locales").join(l).join("messages.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            continue;
        };
        if let Some(obj) = msgs.as_object() {
            if let Some((_, v)) = obj.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                if let Some(s) = v["message"].as_str() {
                    return s.to_string();
                }
            }
        }
    }
    key.to_string()
}

// ---- Firefox to Chrome ------------------------------------------------------------------

/// The shim put first in a converted add-on's scripts: Firefox's promise
/// based `browser.*` on Chrome's `chrome.*` (which returns promises too
/// in Manifest V3 and in recent Chromium for most calls).
pub const BROWSER_SHIM: &str = "// Added by Lull: Firefox's browser.* on Chrome's chrome.*\nif (typeof globalThis.browser === 'undefined' && typeof globalThis.chrome !== 'undefined') { globalThis.browser = globalThis.chrome; }\n";

/// Rewrites a Firefox manifest into Chrome's form, in `folder`. Returns
/// what was changed, for the report.
pub fn firefox_to_chrome(folder: &Path) -> Result<Vec<String>, String> {
    let mut m = read_manifest(folder).ok_or("its manifest.json doesn't read")?;
    let mut notes = Vec::new();
    std::fs::write(folder.join("lull-browser-shim.js"), BROWSER_SHIM).map_err(|e| e.to_string())?;
    if let Some(o) = m.as_object_mut() {
        for k in ["browser_specific_settings", "applications", "developer", "theme_experiment", "user_scripts"] {
            if o.remove(k).is_some() {
                notes.push(format!("Took out Firefox's \u{201c}{k}\u{201d}"));
            }
        }
        if o.remove("sidebar_action").is_some() {
            notes.push("Its sidebar won't show: Lull has no extension sidebar".into());
        }
    }
    let mv = m["manifest_version"].as_i64().unwrap_or(2);
    // Background: Firefox runs scripts (an event page) even in MV3, Chrome's
    // MV3 a service worker. A worker is made that loads them.
    if let Some(scripts) = m["background"]["scripts"].as_array().cloned() {
        let names: Vec<String> = scripts.iter().filter_map(|s| s.as_str().map(str::to_string)).collect();
        if mv >= 3 {
            let body = std::iter::once("lull-browser-shim.js".to_string()).chain(names.iter().cloned()).map(|n| format!("importScripts({});", json!(n))).collect::<Vec<_>>().join("\n");
            std::fs::write(folder.join("lull-background.js"), body + "\n").map_err(|e| e.to_string())?;
            m["background"] = json!({"service_worker": "lull-background.js"});
            notes.push("Its background scripts run in a service worker".into());
        } else {
            let mut all = vec![json!("lull-browser-shim.js")];
            all.extend(names.into_iter().map(Value::String));
            m["background"]["scripts"] = Value::Array(all);
        }
    }
    if let Some(cs) = m["content_scripts"].as_array_mut() {
        for c in cs.iter_mut() {
            if let Some(js) = c["js"].as_array_mut() {
                js.insert(0, json!("lull-browser-shim.js"));
            }
        }
    }
    // Firefox lets MV3 keep host patterns in permissions; Chrome wants them apart.
    if mv >= 3 {
        if let Some(perms) = m["permissions"].as_array().cloned() {
            let (hosts, apis): (Vec<Value>, Vec<Value>) = perms.into_iter().partition(|p| p.as_str().is_some_and(|s| s.contains("://") || s == "<all_urls>"));
            if !hosts.is_empty() {
                let mut h = m["host_permissions"].as_array().cloned().unwrap_or_default();
                h.extend(hosts);
                m["host_permissions"] = Value::Array(h);
                m["permissions"] = Value::Array(apis);
            }
        }
    }
    std::fs::write(folder.join("manifest.json"), serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(notes)
}

// ---- the report ------------------------------------------------------------------------

/// What WebView2 runs, what it runs with limits, and what it won't, from the
/// manifest. Also patches what can safely be patched (keys WebView2 has no
/// use for), in place.
pub fn check(folder: &Path, firefox: bool) -> Report {
    let mut r = Report::default();
    let Some(mut m) = read_manifest(folder) else {
        r.wont.push("Its manifest.json doesn't read".into());
        return r;
    };
    let mv = m["manifest_version"].as_i64().unwrap_or(2);
    if mv == 2 {
        r.limited.push("Built for Manifest V2, which Chromium is retiring: it may stop working in a later WebView2".into());
    }
    let perms: Vec<String> = ["permissions", "optional_permissions"]
        .iter()
        .flat_map(|k| m[*k].as_array().cloned().unwrap_or_default())
        .filter_map(|p| p.as_str().map(str::to_string))
        .collect();
    let has = |p: &str| perms.iter().any(|x| x == p);
    if m.get("content_scripts").is_some() {
        r.works.push("Its scripts on pages".into());
    }
    if m["background"].is_object() {
        r.works.push("Its background work".into());
    }
    if m.get("action").or(m.get("browser_action")).or(m.get("page_action")).is_some() {
        r.limited.push("Its button: in Lull's More menu (pin it to keep it beside the address), its popup opens in a small window".into());
    }
    if m.get("options_page").or(m.get("options_ui")).is_some() {
        r.works.push("Its options page, from Settings › Extensions".into());
    }
    for p in ["storage", "alarms", "declarativeNetRequest", "declarativeNetRequestWithHostAccess", "scripting", "cookies", "webRequest", "i18n", "runtime", "activeTab", "unlimitedStorage", "offscreen"] {
        if has(p) {
            r.works.push(format!("{p}"));
        }
    }
    for (p, why) in [
        ("contextMenus", "Its right-click menu items may not show"),
        ("notifications", "Its notifications may not show"),
        ("tabs", "It sees Lull's pages, with limits on moving tabs and windows"),
        ("windows", "Window handling is limited"),
        ("downloads", "Downloads it starts may not be reported back to it"),
        ("identity", "Signing in through the browser account may not work"),
        ("commands", "Its keyboard shortcuts aren't set up in Lull"),
        ("webRequestBlocking", "Blocking requests needs Manifest V2's webRequest, which may stop working"),
        ("clipboardRead", "Reading the clipboard may be refused"),
    ] {
        if has(p) || (p == "commands" && m.get("commands").is_some()) {
            r.limited.push(why.into());
        }
    }
    for (p, why) in [
        ("nativeMessaging", "Talking to an app on the PC (native messaging) won't work"),
        ("sidePanel", "Its side panel won't show: Lull has no extension side panel"),
        ("tabGroups", "Tab groups belong to Lull and can't be reached"),
        ("history", "Browser history belongs to Lull and can't be reached"),
        ("bookmarks", "Bookmarks belong to Lull and can't be reached"),
        ("topSites", "Top sites won't work"),
        ("sessions", "Recently closed tabs won't work"),
        ("proxy", "Proxy settings won't work"),
        ("privacy", "Browser privacy settings won't work"),
        ("debugger", "The debugger API won't work"),
        ("tts", "Text to speech won't work"),
        ("pageCapture", "Saving pages won't work"),
        ("tabCapture", "Recording tabs won't work"),
        ("desktopCapture", "Recording the screen won't work"),
        ("enterprise.platformKeys", "Enterprise keys won't work"),
    ] {
        if has(p) {
            r.wont.push(why.into());
        }
    }
    if m.get("chrome_url_overrides").is_some() {
        r.wont.push("Replacing the new tab or history page won't work".into());
    }
    if m.get("omnibox").is_some() {
        r.wont.push("Its address-bar keyword won't work".into());
    }
    if m.get("devtools_page").is_some() {
        r.wont.push("Its developer tools panel won't show".into());
    }
    if firefox {
        for p in ["menus", "find", "pkcs11", "theme", "dns", "captivePortal"] {
            if has(p) {
                r.wont.push(format!("Firefox's {p} API has no Chrome version"));
            }
        }
    }
    // What can be patched: keys only other browsers read, and the update
    // address (Lull checks for updates itself).
    let mut patched = false;
    if let Some(o) = m.as_object_mut() {
        for k in ["update_url", "key_note", "minimum_edge_version", "browser_specific_settings", "chrome_settings_overrides", "file_browser_handlers", "input_components", "side_panel"] {
            if o.remove(k).is_some() {
                patched = true;
                if k == "chrome_settings_overrides" {
                    r.wont.push("Changing the home page or search engine won't work".into());
                }
                if k == "side_panel" && !r.wont.iter().any(|w| w.contains("side panel")) {
                    r.wont.push("Its side panel won't show: Lull has no extension side panel".into());
                }
            }
        }
    }
    if patched {
        let _ = std::fs::write(folder.join("manifest.json"), serde_json::to_vec_pretty(&m).unwrap_or_default());
    }
    r.works.dedup();
    r
}

/// The Ext for an unpacked folder: its name, version, popup and icon.
pub fn describe(folder: &Path, key: &str, source: &str, from: Option<String>, report: Report) -> Option<Ext> {
    let m = read_manifest(folder)?;
    let name = localized(folder, &m, m["name"].as_str().unwrap_or("Extension"));
    let action = m.get("action").or(m.get("browser_action")).or(m.get("page_action")).cloned().unwrap_or(Value::Null);
    let popup = action["default_popup"].as_str().map(str::to_string);
    let icon_of = |v: &Value| -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => {
                let mut sizes: Vec<(u32, String)> = o.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string()))).collect();
                sizes.sort();
                // The smallest at least 32, else the largest.
                sizes.iter().find(|(s, _)| *s >= 32).or(sizes.last()).map(|(_, p)| p.clone())
            }
            _ => None,
        }
    };
    let icon = icon_of(&action["default_icon"]).or_else(|| icon_of(&m["icons"]));
    Some(Ext {
        key: key.to_string(),
        id: String::new(),
        name: name.chars().take(80).collect(),
        version: m["version"].as_str().unwrap_or("").to_string(),
        source: source.to_string(),
        from,
        enabled: true,
        pinned: false,
        popup: popup.map(|p| p.trim_start_matches('/').to_string()),
        icon: icon.map(|p| p.trim_start_matches('/').to_string()),
        report,
    })
}

/// An icon as a data: address, for Lull's interface.
pub fn icon_data(e: &Ext) -> Option<String> {
    let rel = e.icon.as_ref()?;
    let path = e.folder().join(rel);
    let bytes = std::fs::read(&path).ok().filter(|b| b.len() < 512 * 1024)?;
    let mime = match path.extension().and_then(|x| x.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("svg") => "image/svg+xml",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    };
    Some(format!("data:{mime};base64,{}", base64(&bytes)))
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// A key for a new folder under Extensions.
pub fn new_key(name_hint: &str) -> String {
    let slug: String = name_hint.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
    let id = crate::spaces::new_id();
    format!("{}-{}", if slug.is_empty() { "ext" } else { &slug }, &id[..8]).to_ascii_lowercase()
}

/// Fetches a store's package (on a thread): the bytes, or why not.
pub fn fetch(w: &Wanted) -> Result<Vec<u8>, String> {
    match w {
        Wanted::Chrome(_) => crate::shield::custom::fetch(&package_url(w)).map_err(|e| format!("couldn't download it ({e})")),
        Wanted::Firefox(_) => {
            let answer = crate::shield::custom::fetch(&package_url(w)).map_err(|e| format!("couldn't find it ({e})"))?;
            let url = firefox_file(&answer).ok_or("the add-on page didn't say where its file is")?;
            if !url.starts_with("https://") {
                return Err("its file isn't on a secure address".into());
            }
            crate::shield::custom::fetch(&url).map_err(|e| format!("couldn't download it ({e})"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(wanted("https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh?hl=en"), Some(Wanted::Chrome("ddkjiahejlhfcafbddmgiahcphecmpfh".into())));
        assert_eq!(wanted("ddkjiahejlhfcafbddmgiahcphecmpfh"), Some(Wanted::Chrome("ddkjiahejlhfcafbddmgiahcphecmpfh".into())));
        assert_eq!(wanted("https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/"), Some(Wanted::Firefox("ublock-origin".into())));
        assert_eq!(wanted("https://example.com/"), None);
    }

    #[test]
    fn crx_header() {
        let zip = b"PK\x03\x04rest";
        let mut crx3 = b"Cr24".to_vec();
        crx3.extend(3u32.to_le_bytes());
        crx3.extend(4u32.to_le_bytes());
        crx3.extend([9, 9, 9, 9]);
        crx3.extend(zip);
        assert_eq!(zip_of(&crx3), Some(&zip[..]));
        assert_eq!(zip_of(zip), Some(&zip[..]));
        assert_eq!(zip_of(b"nothing here at all"), None);
        assert_eq!(base64(b"hi!"), "aGkh");
        assert_eq!(base64(b"hi"), "aGk=");
    }

    #[test]
    fn firefox_rewrite_and_report() {
        let dir = std::env::temp_dir().join(format!("lull-ext-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"T","version":"1","background":{"scripts":["bg.js"]},"permissions":["storage","<all_urls>","nativeMessaging"],"browser_specific_settings":{"gecko":{"id":"t@x"}},"content_scripts":[{"matches":["<all_urls>"],"js":["c.js"]}],"action":{"default_popup":"p.html","default_icon":{"16":"i16.png","48":"i48.png"}}}"#,
        )
        .unwrap();
        let notes = firefox_to_chrome(&dir).unwrap();
        assert!(!notes.is_empty());
        let m = read_manifest(&dir).unwrap();
        assert_eq!(m["background"]["service_worker"], "lull-background.js");
        assert_eq!(m["content_scripts"][0]["js"][0], "lull-browser-shim.js");
        assert_eq!(m["host_permissions"][0], "<all_urls>");
        assert!(m.get("browser_specific_settings").is_none());
        let r = check(&dir, true);
        assert!(r.wont.iter().any(|w| w.contains("native")));
        assert!(r.limited.iter().any(|w| w.contains("popup")));
        let e = describe(&dir, "k", "firefox", None, r).unwrap();
        assert_eq!(e.popup.as_deref(), Some("p.html"));
        assert_eq!(e.icon.as_deref(), Some("i48.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
