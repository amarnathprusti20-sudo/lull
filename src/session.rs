//! session.json: the open tabs, after Search's Session (url, title, custom
//! name, muted, last touched) and the index of the front tab (-1: a blank
//! tab is in front). No web view is made for a tab until it is shown.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
    /// A pinned tab: its letter, its pin's id and its pinned page, as
    /// Search's session files keep them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
    #[serde(rename = "pinID", default, skip_serializing_if = "Option::is_none")]
    pub pin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// The tab group it is in.
    #[serde(rename = "groupID", default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// Unix seconds the tab was last in front.
    #[serde(default)]
    pub touched: u64,
    /// Cached icon file name in Favicons\ (Lull addition).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Pages before this one, oldest first (Lull addition): Back still
    /// works after a restart, loading each page fresh.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub back: Vec<String>,
    /// Pages after this one, nearest first (Lull addition).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forward: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active: i64,
    /// The sidebar or tab bar is folded away (Search keeps this per window).
    #[serde(default)]
    pub folded: bool,
    /// The space on screen when Lull last closed (Lull addition, in the
    /// first space's file only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    /// The space's tab groups (Search's TabGroup).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<TabGroup>>,
    /// The space's splits, their pages by place in `tabs`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<crate::split::SavedSplit>,
}

/// A named section of ordinary tabs; its tabs say they are in it.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct TabGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<i64>,
}

impl Session {
    pub fn load() -> Option<Self> {
        Self::load_space(crate::spaces::FIRST_ID)
    }

    /// The row of space `id`: session.json for the first, session-<ID>.json
    /// for the others, as Search names them.
    pub fn load_space(id: &str) -> Option<Self> {
        crate::store::read_json(&crate::store::file(&crate::spaces::Space::session_file(id)))
    }

    pub fn save_space(&self, id: &str) {
        crate::store::write_json(&crate::store::file(&crate::spaces::Space::session_file(id)), self);
    }

    pub fn erase_space(id: &str) {
        let path = crate::store::file(&crate::spaces::Space::session_file(id));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("bak"));
    }
}
