//! Profiles: separate browsers in one Lull, after Search's Profiles.swift
//! (MIT, see LICENSE-Search). A profile holds its own spaces (and so their
//! tabs, pins and groups), its own cookies and sign-ins, and its own
//! history. Lull shows one at a time in its one window, as Search does with
//! "profiles in one window": switching swaps them in place. There is always
//! one, Personal: everything from before profiles, left where it was. Until
//! a second is made, nothing about profiles shows. profiles.json is
//! Search's file, in its format; with only Personal there is no file.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const PERSONAL_ID: &str = "00000000-0000-0000-0000-0000000000A1";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Its first space: the home a deleted space's tabs fall back to.
    pub home: String,
    /// Anything else Search keeps (its downloads folder): carried through.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Profile {
    pub fn personal() -> Profile {
        Profile { id: PERSONAL_ID.into(), name: "Personal".into(), home: crate::spaces::FIRST_ID.into(), rest: Map::new() }
    }

    pub fn is_personal(&self) -> bool {
        is_personal(&self.id)
    }
}

pub fn is_personal(id: &str) -> bool {
    id.eq_ignore_ascii_case(PERSONAL_ID)
}

/// Every profile in the user's order, Personal always among them.
pub fn read() -> Vec<Profile> {
    let mut list: Vec<Profile> = crate::store::read_json(&crate::store::file("profiles.json")).unwrap_or_default();
    list.retain(|p| !p.id.is_empty());
    if !list.iter().any(Profile::is_personal) {
        list.insert(0, Profile::personal());
    }
    list
}

pub fn write(list: &[Profile]) {
    let path = crate::store::file("profiles.json");
    if list.len() == 1 && list[0] == Profile::personal() {
        let _ = std::fs::remove_file(path);
        return;
    }
    crate::store::write_json(&path, &list);
}

/// The WebView2 profile a profile's shared spaces use: none (the default
/// store) for Personal.
pub fn store_name(id: &str) -> Option<String> {
    (!is_personal(id)).then(|| format!("profile-{}", id.to_ascii_lowercase()))
}

/// history.json for Personal, history-<ID>.json for any other.
pub fn history_file(id: &str) -> String {
    if is_personal(id) {
        "history.json".into()
    } else {
        format!("history-{}.json", id.to_ascii_uppercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_stores() {
        assert_eq!(history_file(PERSONAL_ID), "history.json");
        assert_eq!(history_file("ab-1"), "history-AB-1.json");
        assert_eq!(store_name(PERSONAL_ID), None);
        assert_eq!(store_name("AB-1").as_deref(), Some("profile-ab-1"));
    }
}
