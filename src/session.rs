//! session.json: the open tabs, after Search's Session (url, title, custom
//! name, muted, last touched) and the index of the front tab (-1: a blank
//! tab is in front). No web view is made for a tab until it is shown.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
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
}

impl Session {
    pub fn load() -> Option<Self> {
        crate::store::read_json(&crate::store::file("session.json"))
    }

    pub fn save(&self) {
        crate::store::write_json(&crate::store::file("session.json"), self);
    }
}
