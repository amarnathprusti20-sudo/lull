//! Sync through a folder, after Search's Sync.swift and SyncMerge.swift
//! (MIT, see LICENSE-Search), in its own format, so a Mac running Search
//! and a PC running Lull can share one folder.
//!
//! In the folder, "Search Sync/<scope>/<device>.json": one file per device
//! per scope, written only by that device. Scopes: "app" for the settings,
//! and "profile-<id>" for each profile's spaces, pins and bookmarks. Each
//! file is the whole merged view as that device last had it, item by item
//! (key → a small JSON text) with stamps and tombstones:
//!
//! 1. stamp: the items as this device has them now, against what it last
//!    agreed (its base). What differs is an edit, stamped later than
//!    anything seen; what it agreed on and no longer has is a tombstone.
//!    A first pass with others already there stamps 0, so theirs win.
//! 2. merge: this map and every other device's, item by item: the latest
//!    stamp, then the device id, then a tombstone, then the larger text.
//! 3. what changed is applied here; the merged map is the new base and
//!    this device's own file.
//!
//! What never syncs: history, passwords, cookies, open tabs that aren't
//! pinned, tab groups, private windows, extensions, downloads, window sizes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const INSIDE: &str = "Search Sync";
pub const FORMAT: i64 = 1;
/// How long a deletion is remembered.
pub const TOMBSTONE_LIFE: f64 = 365.0 * 24.0 * 60.0 * 60.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    /// The item's JSON; None for one deleted.
    #[serde(default)]
    pub v: Option<String>,
    pub t: f64,
    pub d: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct File {
    pub format: i64,
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub scope: String,
    pub written: f64,
    pub items: BTreeMap<String, Entry>,
}

pub type Items = BTreeMap<String, Entry>;
pub type Live = BTreeMap<String, String>;

pub fn wins(a: &Entry, b: &Entry) -> bool {
    if a.t != b.t {
        return a.t > b.t;
    }
    if a.d != b.d {
        return a.d > b.d;
    }
    match (&a.v, &b.v) {
        (None, None) => false,
        (None, _) => true,
        (_, None) => false,
        (Some(x), Some(y)) => x > y,
    }
}

pub fn merge(maps: &[&Items]) -> Items {
    let mut out: Items = BTreeMap::new();
    for map in maps {
        for (k, e) in map.iter() {
            if let Some(held) = out.get(k) {
                if !wins(e, held) {
                    continue;
                }
            }
            out.insert(k.clone(), e.clone());
        }
    }
    out
}

/// Two items' texts mean the same value: numbers compared as numbers, so
/// another build's 135 and this one's 135.0 are not an edit.
pub fn same(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (serde_json::from_str::<Value>(a), serde_json::from_str::<Value>(b)) {
        (Ok(x), Ok(y)) => value_eq(&x, &y),
        _ => false,
    }
}

fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| value_eq(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| value_eq(v, w))),
        _ => a == b,
    }
}

const WHOLE_KINDS: &[&str] = &["bm:", "kids:", "pin:", "order:pins:", "title:pin:", "space:", "pinfolder:"];
const WHOLE_KIND_FLOOR: usize = 5;
const LOST_WITH: &[(&str, &str)] = &[("infolder:", "pin:"), ("pinfolders:", "pinfolder:")];

pub fn stamp(current: &Live, base: &Items, device: &str, now: f64, joining: bool, understood: &dyn Fn(&str, &str) -> bool) -> Items {
    let seen = base.values().map(|e| e.t).fold(0.0f64, f64::max);
    let clock = if joining { 0.0 } else { now.max(seen + 0.001) };
    let mut out = base.clone();
    for (k, v) in current {
        let unchanged = base.get(k).and_then(|e| e.v.as_deref()).is_some_and(|b| same(b, v));
        if !unchanged {
            out.insert(k.clone(), Entry { v: Some(v.clone()), t: clock, d: device.to_string() });
        }
    }
    // A whole kind gone at once is a file that didn't read, not a choice.
    let mut lost: BTreeSet<&str> = WHOLE_KINDS
        .iter()
        .copied()
        .filter(|kind| !current.keys().any(|k| k.starts_with(kind)) && base.iter().filter(|(k, e)| k.starts_with(kind) && e.v.is_some()).count() >= WHOLE_KIND_FLOOR)
        .collect();
    for (kind, with) in LOST_WITH {
        if lost.contains(with) {
            lost.insert(kind);
        }
    }
    for (k, e) in base {
        let Some(v) = &e.v else { continue };
        if current.contains_key(k) || !understood(k, v) || lost.iter().any(|kind| k.starts_with(kind)) {
            continue;
        }
        out.insert(k.clone(), Entry { v: None, t: clock, d: device.to_string() });
    }
    out
}

pub fn pass(current: &Live, base: Option<&Items>, theirs: &[Items], device: &str, now: f64, understood: &dyn Fn(&str, &str) -> bool) -> Items {
    let empty = Items::new();
    let joining = base.is_none() && !theirs.is_empty();
    let mine = stamp(current, base.unwrap_or(&empty), device, now, joining, understood);
    let mut maps: Vec<&Items> = vec![&mine];
    maps.extend(theirs.iter());
    prune(merge(&maps), now)
}

pub fn live(map: &Items) -> Live {
    map.iter().filter_map(|(k, e)| e.v.clone().map(|v| (k.clone(), v))).collect()
}

pub fn prune(map: Items, now: f64) -> Items {
    map.into_iter().filter(|(_, e)| e.v.is_some() || e.t >= now - TOMBSTONE_LIFE).collect()
}

/// A value as an item's text: sorted keys, no escaped slashes, as Search
/// writes it.
pub fn text(v: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let b: BTreeMap<&String, Value> = m.iter().map(|(k, v)| (k, sorted(v))).collect();
                let mut out = serde_json::Map::new();
                for (k, v) in b {
                    out.insert(k.clone(), v);
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            _ => v.clone(),
        }
    }
    // serde_json keeps insertion order only with preserve_order; sorted()
    // inserts in order either way.
    serde_json::to_string(&sorted(v)).unwrap_or_default()
}

pub fn value(t: &str) -> Option<Value> {
    serde_json::from_str(t).ok()
}

/// A list's order applied to the ids there: the order's first, then the
/// rest in `fallback`'s order, then any left by id.
pub fn ordered(ids: &BTreeSet<String>, order: &[String], fallback: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for id in order.iter().chain(fallback) {
        if ids.contains(id) && seen.insert(id.clone()) {
            out.push(id.clone());
        }
    }
    out.extend(ids.iter().filter(|i| !seen.contains(*i)).cloned());
    out
}

pub fn decode(data: &[u8], scope: &str) -> Option<File> {
    let mut f: File = serde_json::from_slice(data).ok()?;
    if f.format != FORMAT || f.scope != scope || f.device.is_empty() {
        return None;
    }
    f.items.retain(|_, e| e.t.is_finite() && e.t >= 0.0 && !e.d.is_empty());
    Some(f)
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

fn str_list(t: &str) -> Option<Vec<String>> {
    serde_json::from_str::<Vec<String>>(t).ok()
}

/// Whether this build can read an item: only those can be found missing
/// here and so deleted everywhere.
pub fn understood(key: &str, t: &str) -> bool {
    let obj = || value(t).filter(Value::is_object);
    if key.starts_with("space:") {
        return obj().is_some_and(|v| v["name"].is_string() && v["colour"].is_i64());
    }
    if key.starts_with("gradient:") {
        return obj().is_some_and(|v| v["colours"].as_array().is_some_and(|c| c.len() >= 2));
    }
    if key.starts_with("strength:") {
        return value(t).and_then(|v| v.as_str().map(str::to_string)).is_some_and(|s| ["subtle", "rich", "vivid", "bold"].contains(&s.as_str()));
    }
    if key.starts_with("pin:") {
        return obj().is_some_and(|v| v["letter"].is_string() && v["home"].is_string());
    }
    if key.starts_with("bm:") {
        return obj().is_some_and(|v| v["title"].is_string());
    }
    if key.starts_with("order:") || key.starts_with("kids:") || key.starts_with("pinfolders:") {
        return str_list(t).is_some();
    }
    if key.starts_with("title:pin:") {
        return value(t).is_some_and(|v| v.is_string());
    }
    if key.starts_with("pinfolder:") {
        return obj().is_some_and(|v| v["name"].is_string());
    }
    if key.starts_with("infolder:") {
        return value(t).and_then(|v| v.as_str().map(is_uuid)).unwrap_or(false);
    }
    if let Some(s) = key.strip_prefix("set:") {
        return SETTINGS.contains(&s);
    }
    false
}

/// The settings that follow you, by Search's keys, as far as Lull has them.
/// The others Search sends are carried along untouched.
pub const SETTINGS: &[&str] = &["look", "glyph", "search.engine", "search.custom", "tabs.newPlace", "shield"];

// ---- bookmarks -----------------------------------------------------------------

pub fn bookmark_items(roots: &[crate::bookmarks::Bookmark], out: &mut Live) {
    fn walk(nodes: &[crate::bookmarks::Bookmark], folder: &str, out: &mut Live) {
        if !nodes.is_empty() {
            out.insert(format!("kids:{folder}"), text(&json!(nodes.iter().map(|n| n.id.to_ascii_uppercase()).collect::<Vec<_>>())));
        }
        for n in nodes {
            let id = n.id.to_ascii_uppercase();
            let mut v = json!({"title": n.title});
            if let Some(u) = &n.url {
                v["url"] = json!(u);
            }
            out.insert(format!("bm:{id}"), text(&v));
            if n.url.is_none() {
                walk(n.children.as_deref().unwrap_or(&[]), &id, out);
            }
        }
    }
    walk(roots, "root", out);
}

pub fn apply_bookmarks(live: &Live) -> Vec<crate::bookmarks::Bookmark> {
    use crate::bookmarks::Bookmark;
    let mut nodes: HashMap<String, (String, Option<String>)> = HashMap::new();
    for (k, t) in live.range("bm:".to_string().."bm;".to_string()) {
        let id = &k[3..];
        if !is_uuid(id) {
            continue;
        }
        if let Some(v) = value(t).filter(|v| v["title"].is_string()) {
            nodes.insert(id.to_string(), (v["title"].as_str().unwrap_or("").to_string(), v["url"].as_str().map(str::to_string)));
        }
    }
    let kids = |f: &str| live.get(&format!("kids:{f}")).and_then(|t| str_list(t)).unwrap_or_default();
    fn build(f: &str, nodes: &HashMap<String, (String, Option<String>)>, kids: &dyn Fn(&str) -> Vec<String>, placed: &mut BTreeSet<String>) -> Vec<Bookmark> {
        kids(f)
            .into_iter()
            .filter_map(|id| {
                let (title, url) = nodes.get(&id)?.clone();
                if !placed.insert(id.clone()) {
                    return None;
                }
                let children = if url.is_none() { Some(build(&id, nodes, kids, placed)) } else { None };
                Some(Bookmark { id, title, url, children })
            })
            .collect()
    }
    let mut placed = BTreeSet::new();
    let mut roots = build("root", &nodes, &kids, &mut placed);
    let mut rest: Vec<&String> = nodes.keys().filter(|k| !placed.contains(*k)).collect();
    rest.sort();
    for id in rest {
        if placed.contains(id) {
            continue;
        }
        placed.insert(id.clone());
        let (title, url) = nodes[id].clone();
        let children = if url.is_none() { Some(build(id, &nodes, &kids, &mut placed)) } else { None };
        roots.push(Bookmark { id: id.clone(), title, url, children });
    }
    roots
}

// ---- spaces ----------------------------------------------------------------------

pub fn space_items(list: &[crate::spaces::Space], base: &Live, out: &mut Live) {
    for s in list {
        let id = s.id.to_ascii_uppercase();
        let key = format!("space:{id}");
        // Whether it has its own sign-ins is what was first agreed, never changed.
        let agreed = base.get(&key).and_then(|t| value(t)).and_then(|v| v.get("sharesSignIns").cloned());
        let mut v = json!({"name": s.name, "colour": s.colour});
        if let Some(i) = &s.icon {
            v["icon"] = json!(i);
        }
        match agreed {
            Some(a) if !a.is_null() => v["sharesSignIns"] = a,
            _ => {
                if let Some(sh) = s.shares_sign_ins {
                    v["sharesSignIns"] = json!(sh);
                }
            }
        }
        out.insert(key, text(&v));
        if let Some(g) = s.rest.get("gradient").filter(|g| g["colours"].as_array().is_some_and(|c| c.len() >= 2)) {
            out.insert(format!("gradient:{id}"), text(g));
        }
        if let Some(st) = s.rest.get("strength").and_then(Value::as_str).filter(|s| *s != "subtle") {
            out.insert(format!("strength:{id}"), text(&json!(st)));
        }
    }
    if !list.is_empty() {
        out.insert("order:spaces".into(), text(&json!(list.iter().map(|s| s.id.to_ascii_uppercase()).collect::<Vec<_>>())));
    }
}

/// The profile's spaces as the merged items say: names, colours, icons and
/// looks as merged, in the merged order; what is this device's own (its
/// downloads folder) kept; `home` never taken away.
pub fn apply_spaces(live: &Live, local: &[crate::spaces::Space], profile: &str, home: &str) -> Vec<crate::spaces::Space> {
    let mut found: BTreeMap<String, Value> = BTreeMap::new();
    for (k, t) in live.range("space:".to_string().."space;".to_string()) {
        let id = &k[6..];
        if let Some(v) = value(t).filter(|v| v["name"].is_string()) {
            if is_uuid(id) {
                found.insert(id.to_string(), v);
            }
        }
    }
    let mut ids: BTreeSet<String> = found.keys().cloned().collect();
    for s in local {
        let id = s.id.to_ascii_uppercase();
        if id.eq_ignore_ascii_case(home) || live.get(&format!("space:{id}")).is_some_and(|t| !understood(&format!("space:{id}"), t)) {
            ids.insert(id);
        }
    }
    let order = live.get("order:spaces").and_then(|t| str_list(t)).unwrap_or_default();
    let fallback: Vec<String> = local.iter().map(|s| s.id.to_ascii_uppercase()).collect();
    ordered(&ids, &order, &fallback)
        .into_iter()
        .map(|id| {
            let mine = local.iter().find(|s| s.id.eq_ignore_ascii_case(&id));
            let mut s = mine.cloned().unwrap_or_else(|| {
                let mut s = crate::spaces::Space { id: id.clone(), name: String::new(), colour: 0, icon: None, shares_sign_ins: None, rest: Default::default() };
                if !crate::profiles::is_personal(profile) {
                    s.rest.insert("profile".into(), json!(profile));
                }
                s
            });
            if let Some(v) = found.get(&id) {
                s.name = v["name"].as_str().unwrap_or("").to_string();
                s.colour = v["colour"].as_i64().unwrap_or(0);
                s.icon = v["icon"].as_str().map(str::to_string);
                if mine.is_none() {
                    s.shares_sign_ins = v["sharesSignIns"].as_bool();
                }
                match live.get(&format!("gradient:{id}")).and_then(|t| value(t)).filter(|g| g["colours"].as_array().is_some_and(|c| c.len() >= 2)) {
                    Some(g) => {
                        s.rest.insert("gradient".into(), g);
                    }
                    None => {
                        s.rest.remove("gradient");
                    }
                }
                match live.get(&format!("strength:{id}")).and_then(|t| value(t)).and_then(|v| v.as_str().map(str::to_string)).filter(|s| ["rich", "vivid", "bold"].contains(&s.as_str())) {
                    Some(st) => {
                        s.rest.insert("strength".into(), json!(st));
                    }
                    None => {
                        s.rest.remove("strength");
                    }
                }
            }
            if s.name.is_empty() {
                s.name = "Space".into();
            }
            s
        })
        .collect()
}

// ---- pins and their folders -------------------------------------------------------

pub fn pin_items(by_space: &BTreeMap<String, Vec<crate::pins::PinDef>>, base: &Live, out: &mut Live) {
    for (space, defs) in by_space {
        let shared = space == "shared";
        let sp = if shared { "shared".to_string() } else { space.to_ascii_uppercase() };
        for d in defs {
            let id = d.id.to_ascii_uppercase();
            let mut v = json!({"letter": d.letter, "home": d.home});
            if let Some(n) = &d.name {
                v["name"] = json!(n);
            }
            if let Some(l) = d.listed {
                v["listed"] = json!(l);
            }
            out.insert(format!("pin:{sp}:{id}"), text(&v));
            let tk = format!("title:pin:{id}");
            out.insert(tk.clone(), base.get(&tk).cloned().unwrap_or_else(|| text(&json!(d.title))));
            if !shared {
                if let Some(f) = &d.folder {
                    out.insert(format!("infolder:{id}"), text(&json!(f.to_ascii_uppercase())));
                }
            }
        }
        if !defs.is_empty() {
            out.insert(format!("order:pins:{sp}"), text(&json!(defs.iter().map(|d| d.id.to_ascii_uppercase()).collect::<Vec<_>>())));
        }
    }
}

/// The pins the merged items say a space (or "shared") has.
pub fn apply_pins(live: &Live, space: &str, local: &[crate::pins::PinDef], known: &[crate::pins::PinDef]) -> Vec<crate::pins::PinDef> {
    let sp = if space == "shared" { "shared".to_string() } else { space.to_ascii_uppercase() };
    let prefix = format!("pin:{sp}:");
    let mut found: BTreeMap<String, Value> = BTreeMap::new();
    for (k, t) in live.range(prefix.clone()..format!("pin:{sp};")) {
        let id = &k[prefix.len()..];
        if let Some(v) = value(t).filter(|v| v["letter"].is_string() && v["home"].is_string()) {
            if is_uuid(id) {
                found.insert(id.to_string(), v);
            }
        }
    }
    let ids: BTreeSet<String> = found.keys().cloned().collect();
    let order = live.get(&format!("order:pins:{sp}")).and_then(|t| str_list(t)).unwrap_or_default();
    let fallback: Vec<String> = local.iter().map(|d| d.id.to_ascii_uppercase()).collect();
    ordered(&ids, &order, &fallback)
        .into_iter()
        .map(|id| {
            let v = &found[&id];
            let mine = known.iter().find(|d| d.id.eq_ignore_ascii_case(&id));
            let title = live.get(&format!("title:pin:{id}")).and_then(|t| value(t)).and_then(|v| v.as_str().map(str::to_string)).or_else(|| mine.map(|d| d.title.clone())).unwrap_or_else(|| v["home"].as_str().unwrap_or("").to_string());
            let mut d = mine.cloned().unwrap_or_else(|| crate::pins::PinDef { id: id.clone(), letter: String::new(), home: String::new(), title: String::new(), name: None, listed: None, folder: None, titled: None, rest: Default::default() });
            d.letter = v["letter"].as_str().unwrap_or("").to_string();
            d.home = v["home"].as_str().unwrap_or("").to_string();
            d.title = title;
            d.name = v["name"].as_str().map(str::to_string);
            d.listed = v["listed"].as_bool();
            if space != "shared" {
                d.folder = match live.get(&format!("infolder:{id}")) {
                    None => None,
                    Some(t) => value(t).and_then(|v| v.as_str().map(str::to_string)).filter(|f| is_uuid(f)).or_else(|| mine.and_then(|m| m.folder.clone())),
                };
            }
            d
        })
        .collect()
}

pub fn folder_items(by_space: &BTreeMap<String, Vec<crate::pins::PinFolder>>, out: &mut Live) {
    for (space, folders) in by_space {
        if folders.is_empty() || space == "shared" {
            continue;
        }
        let sp = space.to_ascii_uppercase();
        for f in folders {
            let mut v = json!({"name": f.name});
            if let Some(p) = &f.parent {
                v["parent"] = json!(p.to_ascii_uppercase());
            }
            if let Some(feed) = &f.feed {
                v["feed"] = json!(feed);
            }
            out.insert(format!("pinfolder:{sp}:{}", f.id.to_ascii_uppercase()), text(&v));
        }
        out.insert(format!("pinfolders:{sp}"), text(&json!(folders.iter().map(|f| f.id.to_ascii_uppercase()).collect::<Vec<_>>())));
    }
}

pub fn apply_folders(live: &Live, space: &str, local: &[crate::pins::PinFolder]) -> Vec<crate::pins::PinFolder> {
    let sp = space.to_ascii_uppercase();
    let prefix = format!("pinfolder:{sp}:");
    let mut found: BTreeMap<String, Value> = BTreeMap::new();
    for (k, t) in live.range(prefix.clone()..format!("pinfolder:{sp};")) {
        let id = &k[prefix.len()..];
        if let Some(v) = value(t).filter(|v| v["name"].is_string()) {
            if is_uuid(id) {
                found.insert(id.to_string(), v);
            }
        }
    }
    let ids: BTreeSet<String> = found.keys().cloned().collect();
    let order = live.get(&format!("pinfolders:{sp}")).and_then(|t| str_list(t)).unwrap_or_default();
    let fallback: Vec<String> = local.iter().map(|f| f.id.to_ascii_uppercase()).collect();
    ordered(&ids, &order, &fallback)
        .into_iter()
        .map(|id| {
            let v = &found[&id];
            let mine = local.iter().find(|f| f.id.eq_ignore_ascii_case(&id));
            let feed = v["feed"].as_str().map(str::to_string);
            crate::pins::PinFolder {
                id: id.clone(),
                name: v["name"].as_str().unwrap_or("").to_string(),
                parent: v["parent"].as_str().map(str::to_string),
                collapsed: mine.map(|m| m.collapsed).unwrap_or(false),
                items: mine.filter(|m| feed.is_some() && m.feed == feed).and_then(|m| m.items.clone()),
                feed,
            }
        })
        .collect()
}

// ---- files ---------------------------------------------------------------------------

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn state_file(scope: &str) -> PathBuf {
    crate::store::file(&format!("sync-{scope}.json"))
}

pub fn read_base(scope: &str) -> Option<Items> {
    crate::store::read_json(&state_file(scope))
}

/// One scope's pass against the folder: the other devices' files read, the
/// merge made, this device's file and base written if they changed. Returns
/// the merged live items and the other devices' names.
pub fn run(root: &Path, scope: &str, device: &str, name: &str, current: &Live) -> Option<(Live, Vec<String>)> {
    let dir = root.join(scope);
    std::fs::create_dir_all(&dir).ok()?;
    let mut theirs = Vec::new();
    let mut names = Vec::new();
    if let Ok(read) = std::fs::read_dir(&dir) {
        for e in read.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            let Some(other) = file.strip_suffix(".json") else { continue };
            if other.eq_ignore_ascii_case(device) {
                continue;
            }
            if let Some(f) = std::fs::read(e.path()).ok().and_then(|b| decode(&b, scope)) {
                names.push(f.name.clone().unwrap_or_else(|| "Another device".into()));
                theirs.push(f.items);
            }
        }
    }
    let base = read_base(scope);
    let t = now();
    let merged = pass(current, base.as_ref(), &theirs, device, t, &understood);
    let mine = dir.join(format!("{device}.json"));
    let on_disk = std::fs::read(&mine).ok().and_then(|b| decode(&b, scope)).map(|f| f.items);
    if on_disk.as_ref() != Some(&merged) {
        let file = File { format: FORMAT, device: device.to_string(), name: Some(name.to_string()), scope: scope.to_string(), written: t, items: merged.clone() };
        let tmp = dir.join(format!("{device}.json.tmp"));
        let body = serde_json::to_vec(&file).ok()?;
        std::fs::write(&tmp, body).ok()?;
        std::fs::rename(&tmp, &mine).ok()?;
    }
    if base.as_ref() != Some(&merged) {
        crate::store::write_json(&state_file(scope), &merged);
    }
    Some((live(&merged), names))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(v: Option<&str>, t: f64, d: &str) -> Entry {
        Entry { v: v.map(str::to_string), t, d: d.into() }
    }

    #[test]
    fn merge_rules() {
        let a: Items = [("x".to_string(), e(Some("1"), 5.0, "A"))].into();
        let b: Items = [("x".to_string(), e(None, 5.0, "A"))].into();
        assert_eq!(merge(&[&a, &b])["x"].v, None, "a tombstone wins a tie");
        let c: Items = [("x".to_string(), e(Some("2"), 6.0, "B"))].into();
        assert_eq!(merge(&[&a, &b, &c])["x"].v.as_deref(), Some("2"));
        assert!(same("{\"angle\":135,\"grain\":false}", "{\"grain\":false,\"angle\":135.0}"));
    }

    #[test]
    fn two_devices() {
        let any = |_: &str, _: &str| true;
        // A first, alone.
        let a_cur: Live = [("set:look".to_string(), "\"dark\"".to_string())].into();
        let a1 = pass(&a_cur, None, &[], "A", 100.0, &any);
        assert_eq!(a1["set:look"].t, 100.0);
        // B joins with its own value: A's wins (B stamps 0).
        let b_cur: Live = [("set:look".to_string(), "\"light\"".to_string()), ("set:glyph".to_string(), "\"icons\"".to_string())].into();
        let b1 = pass(&b_cur, None, &[a1.clone()], "B", 200.0, &any);
        assert_eq!(live(&b1)["set:look"], "\"dark\"");
        assert_eq!(live(&b1)["set:glyph"], "\"icons\"");
        // B deletes glyph afterwards: a tombstone A takes.
        let mut b_cur2 = live(&b1);
        b_cur2.remove("set:glyph");
        let b2 = pass(&b_cur2, Some(&b1), &[a1.clone()], "B", 300.0, &any);
        let a2 = pass(&live(&a1), Some(&a1), &[b2], "A", 400.0, &any);
        assert!(!live(&a2).contains_key("set:glyph"));
    }

    #[test]
    fn bookmarks_round_trip() {
        use crate::bookmarks::Bookmark;
        let roots = vec![Bookmark::folder("F", vec![Bookmark::site("a", "https://a.example/")]), Bookmark::site("b", "https://b.example/")];
        let mut items = Live::new();
        bookmark_items(&roots, &mut items);
        let back = apply_bookmarks(&items);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].children.as_ref().unwrap()[0].url.as_deref(), Some("https://a.example/"));
        let f = text(&json!({"url": "https://x/y", "title": "t"}));
        assert_eq!(f, r#"{"title":"t","url":"https://x/y"}"#);
    }
}
