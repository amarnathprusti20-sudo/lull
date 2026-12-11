//! Pinned tabs and the folders among the pinned rows, per space. pins.json
//! and pin-folders.json are Search's files, in its format: a map from the
//! space's id to its list ("shared" for the pins every space shows).
//! After Search's Pins.swift, PinFolders.swift and LiveFolders.swift (MIT,
//! see LICENSE-Search).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PinDef {
    pub id: String,
    pub letter: String,
    /// The page it was pinned at.
    pub home: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A row, not a square.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<bool>,
    /// The folder among the pinned rows that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The title is the pin's own, kept wherever the pin goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titled: Option<bool>,
    /// pair, shape and anything newer: carried through.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl PinDef {
    pub fn row(&self) -> bool {
        self.listed == Some(true)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FeedItem {
    pub id: String,
    pub title: String,
    pub link: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PinFolder {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
    /// A live folder's feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<FeedItem>>,
}

/// A folder, in a folder, in a folder: no deeper.
pub const MAX_DEPTH: usize = 3;

fn read_map<T: serde::de::DeserializeOwned>(name: &str) -> BTreeMap<String, Vec<T>> {
    // Leniently, one list at a time: a list that doesn't read is dropped,
    // the others kept.
    let raw: Map<String, Value> = crate::store::read_json(&crate::store::file(name)).unwrap_or_default();
    raw.into_iter()
        .filter_map(|(k, v)| serde_json::from_value::<Vec<T>>(v).ok().map(|l| (k, l)))
        .collect()
}

/// Every space's pins, by space id as Search writes it.
pub fn read_pins() -> BTreeMap<String, Vec<PinDef>> {
    read_map("pins.json")
}

pub fn write_pins(all: &BTreeMap<String, Vec<PinDef>>) {
    let kept: BTreeMap<&String, &Vec<PinDef>> = all.iter().filter(|(_, l)| !l.is_empty()).collect();
    crate::store::write_json(&crate::store::file("pins.json"), &kept);
}

pub fn read_folders() -> BTreeMap<String, Vec<PinFolder>> {
    read_map("pin-folders.json")
}

pub fn write_folders(all: &BTreeMap<String, Vec<PinFolder>>) {
    let kept: BTreeMap<&String, &Vec<PinFolder>> = all.iter().filter(|(_, l)| !l.is_empty()).collect();
    crate::store::write_json(&crate::store::file("pin-folders.json"), &kept);
}

/// How deep folder `id` lies: 1 at the top of the rows.
pub fn depth(folders: &[PinFolder], id: &str) -> usize {
    let mut d = 0;
    let mut at = Some(id.to_string());
    while let Some(f) = at.and_then(|i| folders.iter().find(|f| f.id == i)) {
        d += 1;
        if d > MAX_DEPTH + 1 {
            break;
        }
        at = f.parent.clone();
    }
    d
}

/// Folder `id` and every folder inside it.
pub fn within(folders: &[PinFolder], id: &str) -> Vec<String> {
    let mut out = vec![id.to_string()];
    let mut i = 0;
    while i < out.len() {
        let here = out[i].clone();
        for f in folders.iter().filter(|f| f.parent.as_deref() == Some(&here)) {
            if !out.contains(&f.id) {
                out.push(f.id.clone());
            }
        }
        i += 1;
    }
    out
}

/// The posts of an RSS or Atom feed: title and link of each, newest first
/// as the feed lists them, at most 25.
pub fn parse_feed(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (open, close) in [("<item", "</item>"), ("<entry", "</entry>")] {
        let mut rest = xml;
        while let Some(a) = rest.find(open) {
            let Some(b) = rest[a..].find(close) else { break };
            let block = &rest[a..a + b];
            rest = &rest[a + b + close.len()..];
            let title = tag_text(block, "title").unwrap_or_default();
            let link = tag_text(block, "link")
                .filter(|l| !l.is_empty())
                .or_else(|| attr_of(block, "<link", "href"))
                .unwrap_or_default();
            if !link.is_empty() {
                out.push((if title.is_empty() { link.clone() } else { title }, link));
            }
            if out.len() >= 25 {
                return out;
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

fn tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut from = 0;
    // Skip <titlefoo>: the next character must end the name.
    let a = loop {
        let i = from + block[from..].find(&open)?;
        let next = block[i + open.len()..].chars().next()?;
        if next == '>' || next == ' ' || next == '/' {
            break i;
        }
        from = i + open.len();
    };
    let gt = a + block[a..].find('>')?;
    if block[..gt].ends_with('/') {
        return None;
    }
    let end = gt + 1 + block[gt + 1..].find(&format!("</{tag}>"))?;
    let mut text = block[gt + 1..end].trim().to_string();
    if let Some(inner) = text.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")) {
        text = inner.trim().to_string();
    } else {
        text = unescape(&text);
    }
    Some(text)
}

fn attr_of(block: &str, open: &str, attr: &str) -> Option<String> {
    let mut rest = block;
    while let Some(a) = rest.find(open) {
        let gt = a + rest[a..].find('>')?;
        let el = &rest[a..gt];
        // An Atom entry's alternate link, or the only one.
        if !el.contains("rel=") || el.contains("rel=\"alternate\"") {
            let key = format!("{attr}=\"");
            if let Some(i) = el.find(&key) {
                let v = &el[i + key.len()..];
                return v.find('"').map(|j| unescape(&v[..j]));
            }
        }
        rest = &rest[gt..];
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_search_pins() {
        let json = r#"{"id":"A3B1C2D4-0000-4000-8000-000000000009","letter":"G","home":"https://github.com/","title":"GitHub","listed":true,"pair":"B3B1C2D4-0000-4000-8000-000000000009"}"#;
        let p: PinDef = serde_json::from_str(json).unwrap();
        assert!(p.row());
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back["pair"], "B3B1C2D4-0000-4000-8000-000000000009");
        assert!(back.get("folder").is_none());
    }

    #[test]
    fn folders_nest() {
        let f = |id: &str, parent: Option<&str>| PinFolder { id: id.into(), name: id.into(), parent: parent.map(Into::into), collapsed: false, feed: None, items: None };
        let list = vec![f("a", None), f("b", Some("a")), f("c", Some("b")), f("d", None)];
        assert_eq!(depth(&list, "c"), 3);
        assert_eq!(within(&list, "a"), vec!["a", "b", "c"]);
    }

    #[test]
    fn reads_feeds() {
        let rss = "<rss><channel><title>Blog</title><item><title>One &amp; two</title><link>https://a.example/1</link></item><item><title><![CDATA[Three]]></title><link>https://a.example/3</link></item></channel></rss>";
        assert_eq!(parse_feed(rss), vec![("One & two".into(), "https://a.example/1".into()), ("Three".into(), "https://a.example/3".into())]);
        let atom = r#"<feed><entry><title type="html">Post</title><link rel="alternate" href="https://b.example/p"/></entry></feed>"#;
        assert_eq!(parse_feed(atom), vec![("Post".into(), "https://b.example/p".into())]);
    }
}
