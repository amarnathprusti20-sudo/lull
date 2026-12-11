//! Spaces: separate sets of tabs, each with its own row and, unless it was
//! made signed in with the others, its own cookies and sign-ins (a WebView2
//! profile of its own). spaces.json and session-<id>.json are Search's
//! files, read and written in its format, so the two can share them.
//! Behaviour after Search's Spaces.swift (MIT, see LICENSE-Search).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The first space: the session and the store there were before spaces.
pub const FIRST_ID: &str = "00000000-0000-0000-0000-000000000001";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Space {
    pub id: String,
    pub name: String,
    /// Which of the colours its icon wears; 0 is none.
    #[serde(default)]
    pub colour: i64,
    /// Its icon, by Search's name for it (a symbol name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Signed in where the first space is, rather than a store of its own.
    #[serde(rename = "sharesSignIns", default, skip_serializing_if = "Option::is_none")]
    pub shares_sign_ins: Option<bool>,
    /// Anything else Search keeps (downloads, profile, gradient, strength):
    /// carried through untouched.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// The icons a space can wear, by Search's names; Lull draws them with
/// Segoe Fluent Icons. Names Lull can't draw show the briefcase.
pub const ICONS: &[(&str, &str, &str)] = &[
    ("briefcase", "Work", "\u{E821}"),
    ("desktopcomputer", "Desktop", "\u{E7F4}"),
    ("laptopcomputer", "Laptop", "\u{E7F8}"),
    ("chevron.left.forwardslash.chevron.right", "Code", "\u{E943}"),
    ("terminal", "Terminal", "\u{E756}"),
    ("sparkles", "AI", "\u{E734}"),
    ("lightbulb", "Ideas", "\u{EA80}"),
    ("gamecontroller", "Games", "\u{E7FC}"),
    ("music.note", "Music", "\u{E8D6}"),
    ("film", "Film", "\u{E8B2}"),
    ("paintpalette", "Art", "\u{E790}"),
    ("camera", "Photos", "\u{E722}"),
    ("house", "Home", "\u{E80F}"),
    ("book", "Reading", "\u{E8F1}"),
    ("graduationcap", "Studies", "\u{E7BE}"),
    ("cart", "Shopping", "\u{E7BF}"),
    ("airplane", "Travel", "\u{E709}"),
    ("heart", "Personal", "\u{EB51}"),
];

pub const COLOUR_NAMES: &[&str] = &["None", "Blue", "Green", "Orange", "Red", "Violet"];

impl Space {
    pub fn first() -> Space {
        Space { id: FIRST_ID.into(), name: "Personal".into(), colour: 0, icon: None, shares_sign_ins: None, rest: Map::new() }
    }

    pub fn is_first(&self) -> bool {
        self.id.eq_ignore_ascii_case(FIRST_ID)
    }

    /// Its icon's name: its own if Lull can draw it, else a house for the
    /// first and a briefcase for any other.
    pub fn symbol(&self) -> &str {
        match self.icon.as_deref() {
            Some(i) if ICONS.iter().any(|(n, ..)| *n == i) => i,
            _ if self.is_first() => "house",
            _ => "briefcase",
        }
    }

    pub fn glyph(&self) -> &'static str {
        let s = self.symbol();
        ICONS.iter().find(|(n, ..)| *n == s).map(|(.., g)| *g).unwrap_or("\u{E821}")
    }

    /// Signed out of the others, with a store of its own: any but the first
    /// space and those made signed in with it. One from before the choice
    /// (nil) has its own.
    pub fn owns_store(&self) -> bool {
        !(self.is_first() || self.shares_sign_ins == Some(true))
    }

    /// The profile it is in (Search's `profile`): Personal when none.
    pub fn profile(&self) -> String {
        self.rest
            .get("profile")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| crate::profiles::PERSONAL_ID.to_string())
    }

    /// A store of its own, as Search decides it: not the first space, not
    /// one made signed in with the others, and not another profile's home
    /// from before the choice.
    pub fn owns_store_in(&self, profiles: &[crate::profiles::Profile]) -> bool {
        let p = self.profile();
        let home = !crate::profiles::is_personal(&p) && profiles.iter().any(|x| x.id.eq_ignore_ascii_case(&p) && x.home.eq_ignore_ascii_case(&self.id));
        self.owns_store() && !(home && self.shares_sign_ins.is_none())
    }

    /// The WebView2 profile its tabs use, if not the default one: its own,
    /// or its profile's.
    pub fn profile_name(&self, profiles: &[crate::profiles::Profile]) -> Option<String> {
        if self.owns_store_in(profiles) {
            Some(format!("space-{}", self.id.to_ascii_lowercase()))
        } else {
            crate::profiles::store_name(&self.profile())
        }
    }

    /// session.json for the first space, session-<ID>.json for the others.
    pub fn session_file(id: &str) -> String {
        if id.eq_ignore_ascii_case(FIRST_ID) {
            "session.json".into()
        } else {
            format!("session-{}.json", id.to_ascii_uppercase())
        }
    }
}

/// Every space, as the user arranged them; the first made if there is none.
/// Spaces of other profiles (a Search feature Lull doesn't have) are kept in
/// the file but not shown.
pub fn read() -> Vec<Space> {
    let mut list: Vec<Space> = crate::store::read_json(&crate::store::file("spaces.json")).unwrap_or_default();
    list.retain(|s| !s.id.is_empty());
    if !list.iter().any(personal) {
        list.insert(0, Space::first());
    }
    list
}

pub fn write(list: &[Space]) {
    crate::store::write_json(&crate::store::file("spaces.json"), &list);
}

/// Whether a space is in Search's Personal profile.
pub fn personal(s: &Space) -> bool {
    crate::profiles::is_personal(&s.profile())
}

/// A fresh space id, upper case as Swift writes a UUID.
pub fn new_id() -> String {
    let g = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap_or_default();
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

/// The icon a new space gets: the first no space wears yet.
pub fn free_icon(list: &[Space]) -> String {
    ICONS
        .iter()
        .map(|(n, ..)| *n)
        .find(|n| !list.iter().any(|s| s.symbol() == *n))
        .unwrap_or("briefcase")
        .to_string()
}

/// Profiles of deleted spaces, erased at the next start, before WebView2
/// has them open.
pub fn erase_later(profile: &str) {
    let path = crate::store::file("erase-profiles.json");
    let mut list: Vec<String> = crate::store::read_json(&path).unwrap_or_default();
    if !list.iter().any(|p| p == profile) {
        list.push(profile.to_string());
    }
    crate::store::write_json(&path, &list);
}

/// At start: erase what deleted spaces left behind.
pub fn sweep(user_data: &std::path::Path) {
    let path = crate::store::file("erase-profiles.json");
    let list: Vec<String> = crate::store::read_json(&path).unwrap_or_default();
    let folder = user_data.join("EBWebView");
    for p in &list {
        if (p.starts_with("space-") || p.starts_with("profile-")) && !p.contains(['/', '\\', '.']) {
            // WebView2 keeps a profile in WV2Profile_<name>.
            let _ = std::fs::remove_dir_all(folder.join(format!("WV2Profile_{p}")));
        }
    }
    // Private tabs' stores live in memory; WebView2 still leaves an empty
    // folder for each. None is open at the start.
    if let Ok(dir) = std::fs::read_dir(&folder) {
        for e in dir.flatten() {
            if e.file_name().to_string_lossy().starts_with("WV2Profile_private-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("bak"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_search_spaces() {
        let json = r#"[{"id":"00000000-0000-0000-0000-000000000001","name":"Personal","colour":0},
            {"id":"7A1D2C3B-0000-4000-8000-000000000002","name":"Work","colour":1,"icon":"terminal","sharesSignIns":false,"strength":"vivid"}]"#;
        let list: Vec<Space> = serde_json::from_str(json).unwrap();
        assert!(list[0].is_first() && !list[0].owns_store());
        assert_eq!(list[0].symbol(), "house");
        assert!(list[1].owns_store());
        assert_eq!(list[1].glyph(), "\u{E756}");
        assert_eq!(Space::session_file(&list[1].id), "session-7A1D2C3B-0000-4000-8000-000000000002.json");
        // What Lull doesn't use is written back as it was.
        let back = serde_json::to_value(&list[1]).unwrap();
        assert_eq!(back["strength"], "vivid");
        assert_eq!(back["sharesSignIns"], false);
    }

    #[test]
    fn new_ids_are_uuids() {
        let id = new_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id, id.to_ascii_uppercase());
    }
}
