//! Bookmarks: folders and sites, after Search's Bookmarks.swift (MIT, see
//! LICENSE-Search). bookmarks.json for Personal, bookmarks-<ID>.json for
//! each other profile, in Search's own format: a list of
//! `{id, title, url?, children?}`, a folder being one without a url.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bookmark {
    #[serde(default = "crate::spaces::new_id")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// None for a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Bookmark>>,
}

impl Bookmark {
    pub fn site(title: &str, url: &str) -> Bookmark {
        let title = if title.trim().is_empty() { crate::address::editable(url) } else { title.to_string() };
        Bookmark { id: crate::spaces::new_id(), title, url: Some(url.to_string()), children: None }
    }

    pub fn folder(title: &str, children: Vec<Bookmark>) -> Bookmark {
        Bookmark { id: crate::spaces::new_id(), title: title.to_string(), url: None, children: Some(children) }
    }

    pub fn is_folder(&self) -> bool {
        self.url.is_none()
    }
}

pub fn file_of(profile: &str) -> String {
    if crate::profiles::is_personal(profile) {
        "bookmarks.json".into()
    } else {
        format!("bookmarks-{}.json", profile.to_ascii_uppercase())
    }
}

pub fn read(profile: &str) -> Vec<Bookmark> {
    crate::store::read_json(&crate::store::file(&file_of(profile))).unwrap_or_default()
}

pub fn write(profile: &str, roots: &[Bookmark]) {
    crate::store::write_json(&crate::store::file(&file_of(profile)), &roots);
}

/// Every site, in order, folders opened.
pub fn sites(nodes: &[Bookmark]) -> Vec<&Bookmark> {
    let mut out = Vec::new();
    for n in nodes {
        match &n.children {
            Some(kids) if n.url.is_none() => out.extend(sites(kids)),
            _ if n.url.is_some() => out.push(n),
            _ => {}
        }
    }
    out
}

pub fn find<'a>(nodes: &'a [Bookmark], id: &str) -> Option<&'a Bookmark> {
    for n in nodes {
        if n.id == id {
            return Some(n);
        }
        if let Some(f) = n.children.as_deref().and_then(|k| find(k, id)) {
            return Some(f);
        }
    }
    None
}

pub fn find_mut<'a>(nodes: &'a mut [Bookmark], id: &str) -> Option<&'a mut Bookmark> {
    for n in nodes.iter_mut() {
        if n.id == id {
            return Some(n);
        }
        if let Some(f) = n.children.as_deref_mut().and_then(|k| find_mut(k, id)) {
            return Some(f);
        }
    }
    None
}

/// The bookmark kept for an address, if any.
pub fn for_url<'a>(nodes: &'a [Bookmark], url: &str) -> Option<&'a Bookmark> {
    sites(nodes).into_iter().find(|b| b.url.as_deref() == Some(url))
}

/// Takes `id` (and all under it) out of the tree.
pub fn detach(nodes: &mut Vec<Bookmark>, id: &str) -> Option<Bookmark> {
    if let Some(i) = nodes.iter().position(|n| n.id == id) {
        return Some(nodes.remove(i));
    }
    for n in nodes.iter_mut() {
        if let Some(kids) = n.children.as_mut() {
            if let Some(found) = detach(kids, id) {
                return Some(found);
            }
        }
    }
    None
}

fn holds(node: &Bookmark, id: &str) -> bool {
    node.id == id || node.children.as_deref().map(|k| k.iter().any(|c| holds(c, id))).unwrap_or(false)
}

/// Puts `id` into folder `into` (None: the top) at `index` (None: the end).
/// A folder never goes into itself.
pub fn move_to(roots: &mut Vec<Bookmark>, id: &str, into: Option<&str>, index: Option<usize>) -> bool {
    if into == Some(id) {
        return false;
    }
    let mut working = roots.clone();
    let Some(node) = detach(&mut working, id) else { return false };
    if let Some(f) = into {
        if holds(&node, f) {
            return false;
        }
    }
    let list = match into {
        None => &mut working,
        Some(f) => match find_mut(&mut working, f) {
            Some(folder) if folder.is_folder() => folder.children.get_or_insert_with(Vec::new),
            _ => return false,
        },
    };
    let at = index.unwrap_or(list.len()).min(list.len());
    list.insert(at, node);
    *roots = working;
    true
}

/// Merges `incoming` into `roots`: a site already kept (same address) is not
/// added again; folders of the same name at the same level are joined.
/// Returns how many sites were added.
pub fn merge(roots: &mut Vec<Bookmark>, incoming: Vec<Bookmark>) -> usize {
    let mut kept: std::collections::HashSet<String> = sites(roots).iter().filter_map(|b| b.url.clone()).collect();
    merge_into(roots, incoming, &mut kept)
}

fn merge_into(list: &mut Vec<Bookmark>, incoming: Vec<Bookmark>, kept: &mut std::collections::HashSet<String>) -> usize {
    let mut added = 0;
    for mut n in incoming {
        if n.is_folder() {
            let kids = n.children.take().unwrap_or_default();
            let at = list.iter().position(|x| x.is_folder() && x.title == n.title);
            let folder = match at {
                Some(i) => &mut list[i],
                None => {
                    n.children = Some(Vec::new());
                    list.push(n);
                    list.last_mut().unwrap()
                }
            };
            added += merge_into(folder.children.get_or_insert_with(Vec::new), kids, kept);
            if at.is_none() && folder.children.as_ref().map(|c| c.is_empty()).unwrap_or(true) {
                list.pop();
            }
        } else if let Some(u) = n.url.clone() {
            if kept.insert(u) {
                list.push(n);
                added += 1;
            }
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_format_and_moves() {
        let json = r#"[{"id":"A","title":"Bar","children":[{"id":"B","title":"Rust","url":"https://rust-lang.org/"}]},{"id":"C","title":"News","url":"https://news.example/"}]"#;
        let mut roots: Vec<Bookmark> = serde_json::from_str(json).unwrap();
        assert_eq!(sites(&roots).len(), 2);
        assert!(for_url(&roots, "https://news.example/").is_some());
        assert!(move_to(&mut roots, "C", Some("A"), Some(0)));
        assert_eq!(roots.len(), 1);
        assert!(!move_to(&mut roots, "A", Some("A"), None));
        let out = serde_json::to_string(&roots).unwrap();
        assert!(out.contains(r#""id":"C","title":"News","url""#) && !out.contains("\"url\":null"));
        let added = merge(&mut roots, vec![Bookmark::folder("Bar", vec![Bookmark::site("x", "https://rust-lang.org/"), Bookmark::site("y", "https://y.example/")])]);
        assert_eq!(added, 1);
        assert_eq!(roots.len(), 1);
    }
}
