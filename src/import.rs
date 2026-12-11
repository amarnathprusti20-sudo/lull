//! Bringing things over from another browser, after Search's Import.swift
//! (MIT, see LICENSE-Search): bookmarks, history and passwords, read from
//! the browser's own files, each copied first (the browser is usually
//! running, and reading its live database underneath it is how you get a
//! lock error). Chromium browsers (Chrome, Edge, Brave, Opera, Vivaldi,
//! Arc) and Firefox. Also from files: a bookmarks .html any browser exports
//! and a passwords .csv.
//!
//! Chrome-family passwords are sealed with a key the browser keeps sealed
//! by Windows (DPAPI); since Chrome 127, Chrome and Edge seal new ones
//! further to the browser itself ("app-bound", v20), which no other program
//! can open: those are counted and the user is told to export a .csv.
//! Firefox's are sealed with a key in key4.db, readable unless the user set
//! a primary password.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::bookmarks::Bookmark;
use crate::history::Visit;

#[derive(Clone, Debug, Serialize)]
pub struct Source {
    /// Chrome, Edge, …: also the name of the folder imported bookmarks go in.
    pub name: String,
    /// The browser's own profiles: (folder, name shown).
    pub profiles: Vec<(String, String)>,
    #[serde(skip)]
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// User Data folder; for Opera, a folder that is itself the profile.
    Chromium { root: PathBuf },
    /// Firefox's Profiles folder.
    Firefox { root: PathBuf },
}

impl Default for Kind {
    fn default() -> Self {
        Kind::Firefox { root: PathBuf::new() }
    }
}

#[derive(Default, Debug, Serialize)]
pub struct Found {
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<Visit>,
    /// (site, account, password): handed straight to the vault.
    #[serde(skip)]
    pub passwords: Vec<(String, String, String)>,
    /// Passwords that could not be opened (Chrome's app-bound ones, or a
    /// Firefox primary password).
    pub sealed: usize,
}

fn env(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_default()
}

/// The browsers found on this PC, with their profiles.
pub fn sources() -> Vec<Source> {
    let local = env("LOCALAPPDATA");
    let roaming = env("APPDATA");
    let mut out = Vec::new();
    let chromium = [
        ("Chrome", local.join(r"Google\Chrome\User Data")),
        ("Edge", local.join(r"Microsoft\Edge\User Data")),
        ("Brave", local.join(r"BraveSoftware\Brave-Browser\User Data")),
        ("Vivaldi", local.join(r"Vivaldi\User Data")),
    ];
    for (name, root) in chromium {
        if let Some(s) = chromium_source(name, root, false) {
            out.push(s);
        }
    }
    for (name, dir) in [("Opera", "Opera Stable"), ("Opera GX", "Opera GX Stable")] {
        let root = roaming.join("Opera Software").join(dir);
        if let Some(s) = chromium_source(name, root, true) {
            out.push(s);
        }
    }
    // Arc keeps its Chromium profile inside its Store package.
    if let Ok(dir) = std::fs::read_dir(local.join("Packages")) {
        for e in dir.flatten() {
            if e.file_name().to_string_lossy().starts_with("TheBrowserCompany.Arc_") {
                if let Some(s) = chromium_source("Arc", e.path().join(r"LocalCache\Local\Arc\User Data"), false) {
                    out.push(s);
                }
            }
        }
    }
    let ff = roaming.join(r"Mozilla\Firefox\Profiles");
    if let Ok(dir) = std::fs::read_dir(&ff) {
        let mut profiles: Vec<(String, String)> = dir
            .flatten()
            .filter(|e| e.path().join("places.sqlite").exists())
            .map(|e| {
                let f = e.file_name().to_string_lossy().into_owned();
                let shown = f.split_once('.').map(|(_, n)| n.to_string()).unwrap_or_else(|| f.clone());
                (f, shown)
            })
            .collect();
        // The one used most lately first.
        profiles.sort_by_key(|(f, _)| std::cmp::Reverse(std::fs::metadata(ff.join(f).join("places.sqlite")).and_then(|m| m.modified()).ok()));
        if !profiles.is_empty() {
            out.push(Source { name: "Firefox".into(), profiles, kind: Kind::Firefox { root: ff } });
        }
    }
    out
}

fn chromium_source(name: &str, root: PathBuf, single: bool) -> Option<Source> {
    if !root.is_dir() {
        return None;
    }
    let mut profiles = Vec::new();
    if single {
        // Opera: the folder is the profile (newer ones have a Default inside).
        let f = if root.join("Default").join("Bookmarks").exists() || root.join("Default").join("History").exists() { "Default" } else { "." };
        profiles.push((f.to_string(), "Default".to_string()));
    } else {
        let state: Value = std::fs::read(root.join("Local State")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        if let Some(cache) = state["profile"]["info_cache"].as_object() {
            for (dir, info) in cache {
                if root.join(dir).is_dir() {
                    let shown = info["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(dir).to_string();
                    profiles.push((dir.clone(), shown));
                }
            }
        }
        if profiles.is_empty() && root.join("Default").is_dir() {
            profiles.push(("Default".into(), "Default".into()));
        }
        profiles.sort_by(|a, b| (a.0 != "Default").cmp(&(b.0 != "Default")).then(a.0.cmp(&b.0)));
    }
    (!profiles.is_empty()).then(|| Source { name: name.into(), profiles, kind: Kind::Chromium { root } })
}

/// A copy of a browser's file (and its journal) to read: in Lull's own
/// scratch folder, removed when dropped.
struct Copy {
    dir: PathBuf,
    file: PathBuf,
}

impl Copy {
    fn of(path: &Path) -> Option<Copy> {
        if !path.exists() {
            return None;
        }
        let dir = std::env::temp_dir().join(format!("lull-import-{}-{}", std::process::id(), crate::spaces::new_id()));
        std::fs::create_dir_all(&dir).ok()?;
        let name = path.file_name()?;
        let file = dir.join(name);
        std::fs::copy(path, &file).ok()?;
        for ext in ["-wal", "-shm", "-journal"] {
            let side = PathBuf::from(format!("{}{ext}", path.display()));
            if side.exists() {
                let _ = std::fs::copy(&side, dir.join(format!("{}{ext}", name.to_string_lossy())));
            }
        }
        Some(Copy { dir, file })
    }

    fn open(&self) -> Option<rusqlite::Connection> {
        rusqlite::Connection::open_with_flags(&self.file, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub struct Want {
    pub bookmarks: bool,
    pub history: bool,
    pub passwords: bool,
}

/// Reads what was asked for from one profile of a browser.
pub fn read(source: &Source, profile: &str, want: &Want) -> Found {
    let mut f = Found::default();
    match &source.kind {
        Kind::Chromium { root, .. } => {
            let dir = if profile == "." { root.clone() } else { root.join(profile) };
            if want.bookmarks {
                f.bookmarks = chromium_bookmarks(&dir.join("Bookmarks"));
            }
            if want.history {
                f.history = chromium_history(&dir.join("History"));
            }
            if want.passwords {
                // Local State sits beside the profiles (Opera: in the folder itself).
                let state = if root.join("Local State").exists() { root.join("Local State") } else { dir.join("Local State") };
                let (p, sealed) = chromium_passwords(&state, &dir.join("Login Data"));
                f.passwords = p;
                f.sealed = sealed;
            }
        }
        Kind::Firefox { root } => {
            let dir = root.join(profile);
            if want.bookmarks || want.history {
                if let Some(copy) = Copy::of(&dir.join("places.sqlite")) {
                    if let Some(db) = copy.open() {
                        if want.bookmarks {
                            f.bookmarks = firefox_bookmarks(&db);
                        }
                        if want.history {
                            f.history = firefox_history(&db);
                        }
                    }
                }
            }
            if want.passwords {
                let (p, sealed) = firefox_passwords(&dir);
                f.passwords = p;
                f.sealed = sealed;
            }
        }
    }
    f
}

// ---- Chromium ----------------------------------------------------------------

fn web(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

fn chromium_bookmarks(path: &Path) -> Vec<Bookmark> {
    let Some(top) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return vec![] };
    let roots = &top["roots"];
    let mut out = chromium_nodes(&roots["bookmark_bar"]["children"]);
    for (key, name) in [("other", "Other"), ("synced", "Mobile")] {
        let kids = chromium_nodes(&roots[key]["children"]);
        if !kids.is_empty() {
            out.push(Bookmark::folder(name, kids));
        }
    }
    out
}

fn chromium_nodes(list: &Value) -> Vec<Bookmark> {
    list.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let name = e["name"].as_str().unwrap_or("");
                    match e["type"].as_str() {
                        Some("folder") => Some(Bookmark::folder(name, chromium_nodes(&e["children"]))),
                        Some("url") => e["url"].as_str().filter(|u| web(u)).map(|u| Bookmark::site(name, u)),
                        _ => None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Chrome counts time in microseconds from 1601.
fn from_webkit(t: i64) -> u64 {
    ((t / 1_000_000) - 11_644_473_600).max(0) as u64
}

fn chromium_history(path: &Path) -> Vec<Visit> {
    let Some(copy) = Copy::of(path) else { return vec![] };
    let Some(db) = copy.open() else { return vec![] };
    let Ok(mut q) = db.prepare("SELECT url, title, visit_count, last_visit_time FROM urls WHERE hidden = 0 AND visit_count > 0 ORDER BY last_visit_time DESC LIMIT 20000") else {
        return vec![];
    };
    q.query_map([], |r| {
        Ok(Visit {
            url: r.get::<_, String>(0)?,
            title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            count: r.get::<_, i64>(2)?.clamp(0, u32::MAX as i64) as u32,
            last: from_webkit(r.get::<_, i64>(3)?),
        })
    })
    .map(|rows| rows.flatten().filter(|v| web(&v.url)).collect())
    .unwrap_or_default()
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn chromium_passwords(state: &Path, logins: &Path) -> (Vec<(String, String, String)>, usize) {
    let key = std::fs::read(state)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["os_crypt"]["encrypted_key"].as_str().and_then(base64_decode))
        .and_then(|k| k.strip_prefix(b"DPAPI").map(|k| k.to_vec()))
        .and_then(|k| crate::crypt::unprotect(&k));
    let Some(copy) = Copy::of(logins) else { return (vec![], 0) };
    let Some(db) = copy.open() else { return (vec![], 0) };
    let Ok(mut q) = db.prepare("SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0") else { return (vec![], 0) };
    let rows: Vec<(String, String, Vec<u8>)> = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?)))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut sealed = 0;
    for (origin, user, value) in rows {
        let Some(site) = crate::vault::site_of(&origin) else { continue };
        if value.is_empty() {
            continue;
        }
        let plain = if value.starts_with(b"v10") || value.starts_with(b"v11") {
            key.as_deref().and_then(|k| crate::crypt::aes_gcm_open(k, &value[3..15], &value[15..]))
        } else if value.starts_with(b"v20") {
            None
        } else {
            crate::crypt::unprotect(&value)
        };
        match plain.and_then(|p| String::from_utf8(p).ok()) {
            Some(p) if !p.is_empty() => out.push((site, user, p)),
            _ => sealed += 1,
        }
    }
    (out, sealed)
}

// ---- Firefox -------------------------------------------------------------------

fn firefox_history(db: &rusqlite::Connection) -> Vec<Visit> {
    let Ok(mut q) = db.prepare("SELECT url, title, visit_count, last_visit_date FROM moz_places WHERE visit_count > 0 AND hidden = 0 ORDER BY last_visit_date DESC LIMIT 20000") else {
        return vec![];
    };
    q.query_map([], |r| {
        Ok(Visit {
            url: r.get::<_, String>(0)?,
            title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            count: r.get::<_, i64>(2)?.clamp(0, u32::MAX as i64) as u32,
            last: (r.get::<_, Option<i64>>(3)?.unwrap_or(0) / 1_000_000).max(0) as u64,
        })
    })
    .map(|rows| rows.flatten().filter(|v| web(&v.url)).collect())
    .unwrap_or_default()
}

fn firefox_bookmarks(db: &rusqlite::Connection) -> Vec<Bookmark> {
    // (id, type, parent, title, url), in order within each folder.
    let Ok(mut q) = db.prepare(
        "SELECT b.id, b.type, b.parent, COALESCE(b.title, ''), p.url, b.guid FROM moz_bookmarks b LEFT JOIN moz_places p ON b.fk = p.id ORDER BY b.parent, b.position",
    ) else {
        return vec![];
    };
    let rows: Vec<(i64, i64, i64, String, Option<String>, String)> = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get::<_, Option<String>>(5)?.unwrap_or_default())))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    fn kids(rows: &[(i64, i64, i64, String, Option<String>, String)], parent: i64, depth: usize) -> Vec<Bookmark> {
        if depth > 30 {
            return vec![];
        }
        rows.iter()
            .filter(|r| r.2 == parent)
            .filter_map(|(id, ty, _, title, url, _)| match ty {
                1 => url.as_deref().filter(|u| web(u)).map(|u| Bookmark::site(title, u)),
                2 => Some(Bookmark::folder(if title.is_empty() { "Folder" } else { title }, kids(rows, *id, depth + 1))),
                _ => None,
            })
            .collect()
    }
    let root = |guid: &str| rows.iter().find(|r| r.5 == guid).map(|r| r.0);
    let mut out = Vec::new();
    if let Some(bar) = root("toolbar_____") {
        out.extend(kids(&rows, bar, 0));
    }
    for (guid, name) in [("menu________", "Menu"), ("unfiled_____", "Other"), ("mobile______", "Mobile")] {
        if let Some(id) = root(guid) {
            let k = kids(&rows, id, 0);
            if !k.is_empty() {
                out.push(Bookmark::folder(name, k));
            }
        }
    }
    out
}

/// One DER value: (tag, contents, what follows).
fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let first = *b.get(1)? as usize;
    let (len, head) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *b.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let body = b.get(head..head + len)?;
    Some((tag, body, &b[head + len..]))
}

fn der_int(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |a, &x| (a << 8) | x as u64)
}

const OID_PBES2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0d];
const OID_DES3: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x03, 0x07];
const OID_AES256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2a];

/// key4.db's PBES2 (PBKDF2-SHA256, AES-256-CBC), with no primary password.
fn nss_pbes2(item: &[u8], global_salt: &[u8]) -> Option<Vec<u8>> {
    let (_, top, _) = der(item)?;
    let (_, alg, rest) = der(top)?;
    let (_, ct, _) = der(rest)?;
    let (_, oid, params) = der(alg)?;
    if oid != OID_PBES2 {
        return None;
    }
    let (_, params, _) = der(params)?;
    let (_, kdf, enc) = der(params)?;
    let (_, _kdf_oid, kdf_params) = der(kdf)?;
    let (_, kdf_params, _) = der(kdf_params)?;
    let (_, salt, r) = der(kdf_params)?;
    let (_, iter, r) = der(r)?;
    let (_, keylen, _) = der(r)?;
    let (_, enc, _) = der(enc)?;
    let (_, _enc_oid, r) = der(enc)?;
    let (_, iv, _) = der(r)?;
    let pass = crate::crypt::sha1(global_salt);
    let key = crate::crypt::pbkdf2_sha256(&pass, salt, der_int(iter), der_int(keylen).clamp(16, 32) as usize)?;
    // NSS stores 14 bytes of the iv; the first two are the DER header it dropped.
    let mut full = vec![0x04, 0x0e];
    full.extend_from_slice(iv);
    if full.len() != 16 {
        full = iv.to_vec();
    }
    crate::crypt::cbc_open(false, &key, &full, ct)
}

fn firefox_key(dir: &Path) -> Option<Vec<u8>> {
    let copy = Copy::of(&dir.join("key4.db"))?;
    let db = copy.open()?;
    let (salt, check): (Vec<u8>, Vec<u8>) = db.query_row("SELECT item1, item2 FROM metadata WHERE id = 'password'", [], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
    // A primary password set: the check does not open, and nothing does.
    if nss_pbes2(&check, &salt)?.as_slice() != b"password-check" {
        return None;
    }
    let a11: Vec<u8> = db.query_row("SELECT a11 FROM nssPrivate", [], |r| r.get(0)).ok()?;
    nss_pbes2(&a11, &salt)
}

fn nss_open(key: &[u8], b64: &str) -> Option<String> {
    let raw = base64_decode(b64)?;
    let (_, top, _) = der(&raw)?;
    let (_, _keyid, r) = der(top)?;
    let (_, alg, r) = der(r)?;
    let (_, ct, _) = der(r)?;
    let (_, oid, r) = der(alg)?;
    let (_, iv, _) = der(r)?;
    let plain = if oid == OID_DES3 {
        crate::crypt::cbc_open(true, key.get(..24)?, iv, ct)?
    } else if oid == OID_AES256 {
        crate::crypt::cbc_open(false, key.get(..32)?, iv, ct)?
    } else {
        return None;
    };
    String::from_utf8(plain).ok()
}

fn firefox_passwords(dir: &Path) -> (Vec<(String, String, String)>, usize) {
    let Some(logins) = std::fs::read(dir.join("logins.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return (vec![], 0) };
    let list = logins["logins"].as_array().cloned().unwrap_or_default();
    let Some(key) = firefox_key(dir) else { return (vec![], list.len()) };
    let mut out = Vec::new();
    let mut sealed = 0;
    for l in list {
        let Some(site) = l["hostname"].as_str().and_then(crate::vault::site_of) else { continue };
        let user = l["encryptedUsername"].as_str().and_then(|u| nss_open(&key, u));
        let pass = l["encryptedPassword"].as_str().and_then(|p| nss_open(&key, p));
        match (user, pass) {
            (Some(u), Some(p)) if !p.is_empty() => out.push((site, u, p)),
            _ => sealed += 1,
        }
    }
    (out, sealed)
}

// ---- files ---------------------------------------------------------------------

/// A bookmarks file as every browser exports it (the old Netscape format):
/// folders are <H3>, sites <A HREF>, each level a <DL>.
pub fn bookmarks_html(text: &str) -> Vec<Bookmark> {
    let lower = text.to_ascii_lowercase();
    let mut stack: Vec<(String, Vec<Bookmark>)> = vec![(String::new(), Vec::new())];
    let mut pending: Option<String> = None;
    let mut i = 0;
    while let Some(off) = lower[i..].find('<') {
        let at = i + off;
        let rest = &lower[at..];
        let end = rest.find('>').map(|e| at + e + 1).unwrap_or(lower.len());
        if rest.starts_with("<h3") {
            let close = lower[end..].find("</h3>").map(|c| end + c).unwrap_or(end);
            pending = Some(unescape(&text[end..close]));
            i = close;
        } else if rest.starts_with("<a ") {
            let tag = &text[at..end];
            let close = lower[end..].find("</a>").map(|c| end + c).unwrap_or(end);
            let title = unescape(&text[end..close]);
            if let Some(href) = attr(tag, "href") {
                if web(&href) {
                    stack.last_mut().unwrap().1.push(Bookmark::site(&title, &href));
                }
            }
            i = close;
        } else if rest.starts_with("<dl") {
            stack.push((pending.take().unwrap_or_default(), Vec::new()));
            i = end;
        } else if rest.starts_with("</dl") {
            if stack.len() > 1 {
                let (name, kids) = stack.pop().unwrap();
                let outer = stack.len() == 1;
                let parent = &mut stack.last_mut().unwrap().1;
                if name.is_empty() && outer && parent.is_empty() {
                    // The file's outer list: its contents are the top level.
                    parent.extend(kids);
                } else {
                    parent.push(Bookmark::folder(if name.is_empty() { "Folder" } else { &name }, kids));
                }
            }
            i = end;
        } else {
            i = end;
        }
        if i >= lower.len() {
            break;
        }
    }
    while stack.len() > 1 {
        let (name, kids) = stack.pop().unwrap();
        stack.last_mut().unwrap().1.push(Bookmark::folder(if name.is_empty() { "Folder" } else { &name }, kids));
    }
    let mut top = stack.pop().map(|s| s.1).unwrap_or_default();
    // Exports wrap everything in one "Bookmarks bar"/"Bookmarks Menu" folder often; kept as is.
    top.retain(|b| !(b.is_folder() && b.children.as_ref().map(|c| c.is_empty()).unwrap_or(true)));
    top
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    let (q, body) = match rest.chars().next()? {
        '"' => ('"', &rest[1..]),
        '\'' => ('\'', &rest[1..]),
        _ => (' ', rest),
    };
    let end = body.find([q, '>']).unwrap_or(body.len());
    Some(unescape(&body[..end]))
}

fn unescape(s: &str) -> String {
    s.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// A passwords .csv as Chrome, Edge, Firefox, Safari or 1Password export
/// it: a header row naming the url, username and password columns.
pub fn passwords_csv(text: &str) -> Vec<(String, String, String)> {
    let rows = csv_rows(text);
    let Some(head) = rows.first() else { return vec![] };
    let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.trim().to_ascii_lowercase().as_str()));
    let (Some(u), Some(n), Some(p)) = (col(&["url", "origin", "website", "login_uri", "hostname"]), col(&["username", "login", "login_username", "user"]), col(&["password", "login_password"])) else {
        return vec![];
    };
    rows.iter()
        .skip(1)
        .filter_map(|r| {
            let site = crate::vault::site_of(r.get(u)?.trim())?;
            let pass = r.get(p)?.to_string();
            (!pass.is_empty()).then(|| (site, r.get(n).cloned().unwrap_or_default(), pass))
        })
        .collect()
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netscape_file() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
<DT><H3 ADD_DATE="1">Bookmarks bar</H3>
<DL><p>
<DT><A HREF="https://rust-lang.org/" ADD_DATE="1">Rust &amp; co</A>
<DT><H3>Dev</H3>
<DL><p><DT><A HREF="https://github.com/">GitHub</A></DL><p>
</DL><p>
<DT><A HREF="javascript:alert(1)">Nope</A>
<DT><A HREF='https://news.example/'>News</A>
</DL><p>"#;
        let b = bookmarks_html(html);
        assert_eq!(b.len(), 2, "{b:?}");
        assert_eq!(b[0].title, "Bookmarks bar");
        let kids = b[0].children.as_ref().unwrap();
        assert_eq!(kids[0].title, "Rust & co");
        assert_eq!(kids[1].children.as_ref().unwrap()[0].url.as_deref(), Some("https://github.com/"));
        assert_eq!(b[1].url.as_deref(), Some("https://news.example/"));
    }

    #[test]
    fn csv_file() {
        let csv = "name,url,username,password,note\r\nEx,https://ex.example/login,me,\"p,\"\"w\",\r\nBad,ftp://x,me,p,\n";
        let p = passwords_csv(csv);
        assert_eq!(p, vec![("https://ex.example".to_string(), "me".to_string(), "p,\"w".to_string())]);
    }

    #[test]
    fn der_reads() {
        let (t, body, rest) = der(&[0x04, 0x02, 0xaa, 0xbb, 0x05]).unwrap();
        assert_eq!((t, body, rest), (0x04, &[0xaa, 0xbb][..], &[0x05][..]));
        assert_eq!(base64_decode("aGk=").unwrap(), b"hi");
    }
}

#[cfg(test)]
mod probe {
    /// Counts only, from this PC's browsers; nothing saved. Run by hand:
    /// cargo test probe_this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn probe_this_pc() {
        for s in super::sources() {
            for (dir, _) in &s.profiles {
                let f = super::read(&s, dir, &super::Want { bookmarks: true, history: true, passwords: true });
                println!("{} [{}]: bookmarks {}, history {}, passwords {}, sealed {}", s.name, s.profiles.len(), crate::bookmarks::sites(&f.bookmarks).len(), f.history.len(), f.passwords.len(), f.sealed);
            }
        }
    }
}
