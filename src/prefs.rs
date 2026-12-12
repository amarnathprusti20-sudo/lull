//! Settings, stored in settings.json under Search's own key names (so folder
//! sync can share them later) with Search's defaults.

use serde::{Deserialize, Serialize};

fn thirty() -> u32 {
    30
}

/// EasyList and EasyPrivacy: the lists uBlock Origin and Brave start with.
fn standard_lists() -> Vec<String> {
    vec!["https://easylist.to/easylist/easylist.txt".into(), "https://easylist.to/easylist/easyprivacy.txt".into()]
}

fn yes() -> bool {
    true
}
fn width() -> f64 {
    232.0
}
fn s(v: &str) -> String {
    v.to_string()
}
fn system() -> String {
    s("system")
}
fn left() -> String {
    s("left")
}
fn side() -> String {
    s("side")
}
fn small() -> String {
    s("small")
}
fn icons() -> String {
    s("icons")
}
fn google() -> String {
    s("google")
}
fn none() -> String {
    s("none")
}
fn next() -> String {
    s("next")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefs {
    /// system | light | dark
    #[serde(default = "system")]
    pub look: String,
    /// Tabs in the sidebar (true) or along the top.
    #[serde(default = "yes")]
    pub sidebar: bool,
    /// left | right
    #[serde(rename = "sidebar.position", default = "left")]
    pub sidebar_position: String,
    #[serde(rename = "sidebar.width", default = "width")]
    pub sidebar_width: f64,
    #[serde(rename = "sidebar.roomy", default)]
    pub sidebar_roomy: bool,
    #[serde(rename = "sidebar.hides", default)]
    pub sidebar_hides: bool,
    #[serde(rename = "layout.cards", default = "yes")]
    pub layout_cards: bool,
    #[serde(rename = "tabs.compact", default)]
    pub tabs_compact: bool,
    #[serde(rename = "toolbar.left", default)]
    pub toolbar_left: bool,
    #[serde(rename = "helm.back.hidden", default)]
    pub helm_back_hidden: bool,
    #[serde(rename = "helm.forward.hidden", default)]
    pub helm_forward_hidden: bool,
    #[serde(rename = "helm.reload.hidden", default)]
    pub helm_reload_hidden: bool,
    #[serde(rename = "column.newTab.hidden", default)]
    pub column_new_tab_hidden: bool,
    #[serde(rename = "address.shown", default)]
    pub address_shown: bool,
    /// side | page
    #[serde(rename = "address.place", default = "side")]
    pub address_place: String,
    /// small | medium
    #[serde(rename = "address.width", default = "small")]
    pub address_width: String,
    /// icons | letters
    #[serde(default = "icons")]
    pub glyph: String,
    #[serde(rename = "tabs.address", default = "yes")]
    pub tabs_address: bool,
    #[serde(rename = "tabs.highContrast", default)]
    pub tabs_high_contrast: bool,
    #[serde(rename = "tabs.sleep.dim", default)]
    pub tabs_sleep_dim: bool,
    #[serde(rename = "search.engine", default = "google")]
    pub search_engine: String,
    #[serde(rename = "search.custom", default)]
    pub search_custom: String,
    /// Engine for Shift+Enter, or "none".
    #[serde(rename = "search.shift", default = "none")]
    pub search_shift: String,
    /// next | top | end
    #[serde(rename = "tabs.newPlace", default = "next")]
    pub tabs_new_place: String,
    #[serde(rename = "tabs.newAfterCurrent", default)]
    pub tabs_new_after_current: bool,
    #[serde(rename = "tabs.newEveryTime", default)]
    pub tabs_new_every_time: bool,
    #[serde(rename = "tabs.closeGoesBack", default)]
    pub tabs_close_goes_back: bool,
    #[serde(rename = "tabs.keepWindow", default)]
    pub tabs_keep_window: bool,
    #[serde(rename = "tabs.closeWindowWithPage", default)]
    pub tabs_close_window_with_page: bool,
    #[serde(rename = "tabs.closeUnderField", default)]
    pub tabs_close_under_field: bool,
    /// Sized website pop-ups open in small windows, not tabs.
    #[serde(rename = "tabs.popupWindows", default = "yes")]
    pub tabs_popup_windows: bool,
    /// Minutes a tab waits out of sight before it sleeps; 0: never (PLAN.md:
    /// 5 minutes to never, 30 by default).
    #[serde(rename = "tabs.sleep.minutes", default = "thirty")]
    pub tabs_sleep_minutes: u32,
    #[serde(rename = "start.fresh", default)]
    pub start_fresh: bool,
    /// Block Ads and Trackers (Search's Shield), on unless switched off.
    #[serde(default = "yes")]
    pub shield: bool,
    /// Sites the blocker is off for, with their subdomains.
    #[serde(rename = "shield.paused", default)]
    pub shield_paused: Vec<String>,
    /// Use my own filters: the rules typed in Settings and the lists below.
    /// On from the start, for the standard lists (the user's choice of
    /// 2026-12-12: Search's short list alone let too many ads through).
    #[serde(rename = "shield.custom", default = "yes")]
    pub shield_custom: bool,
    #[serde(rename = "shield.myFilters", default)]
    pub shield_my_filters: String,
    /// Filter subscriptions: HTTPS addresses of filter lists.
    #[serde(rename = "shield.lists", default = "standard_lists")]
    pub shield_lists: Vec<String>,
    /// Reading mode: light, dark or system (Search's `reader.look`).
    #[serde(rename = "reader.look", default = "system")]
    pub reader_look: String,
    /// Reading mode follows light and dark, with its chooser in the corner;
    /// off: always light (Search's `reader.follows`, on by default).
    #[serde(rename = "reader.follows", default = "yes")]
    pub reader_follows: bool,
    /// Hide Elements also moves and resizes what is dragged (Search's
    /// `hiding.shapes`, off unless turned on).
    #[serde(rename = "hiding.shapes", default)]
    pub hiding_shapes: bool,
    /// A video playing when you leave its tab floats in a small window of
    /// its own (Search's `float.leave`, on by default).
    #[serde(rename = "float.leave", default = "yes")]
    pub float_leave: bool,
    /// Send links to a space (Search's SpaceRoutes): off by default.
    /// A card with a picture of a pin's page on hover (Search: on).
    #[serde(rename = "pins.preview", default = "yes")]
    pub pins_preview: bool,
    /// The same card for every tab (Search: off).
    #[serde(rename = "tabs.preview", default)]
    pub tabs_preview: bool,
    /// A look into folded folders and groups on hover (Search: off).
    #[serde(rename = "pins.peek", default)]
    pub pins_peek: bool,
    /// Offer to save a password sent from a page, and to fill one in
    /// (Search: on).
    #[serde(rename = "passwords.offer", default = "yes")]
    pub passwords_offer: bool,
    /// Extensions in spaces with their own sign-ins and in other profiles
    /// too, each running its own copy there (Search: everywhere).
    #[serde(rename = "extensions.everywhere", default = "yes")]
    pub extensions_everywhere: bool,
    /// The folder synced through (Search's sync.folder); empty: off.
    #[serde(rename = "sync.folder", default)]
    pub sync_folder: String,
    /// Download updates and switch them in at the next start (Search: on).
    #[serde(rename = "updates.auto", default = "yes")]
    pub updates_auto: bool,
    #[serde(rename = "spaces.links", default)]
    pub spaces_links: bool,
    /// Each site and the space its links open in.
    #[serde(rename = "spaces.links.rules", default)]
    pub spaces_links_rules: Vec<crate::routes::Route>,
}

impl Default for Prefs {
    fn default() -> Self {
        serde_json::from_str("{}").expect("defaults")
    }
}

impl Prefs {
    pub fn load() -> Self {
        crate::store::read_json(&crate::store::file("settings.json")).unwrap_or_default()
    }

    pub fn save(&self) {
        crate::store::write_json(&crate::store::file("settings.json"), self);
    }

    /// Set one key from the settings page. Returns false for an unknown key
    /// or a value of the wrong type.
    pub fn set(&mut self, key: &str, value: serde_json::Value) -> bool {
        let mut map = match serde_json::to_value(&*self) {
            Ok(serde_json::Value::Object(m)) => m,
            _ => return false,
        };
        if !map.contains_key(key) {
            return false;
        }
        map.insert(key.to_string(), value);
        match serde_json::from_value::<Prefs>(serde_json::Value::Object(map)) {
            Ok(mut p) => {
                p.sidebar_width = p.sidebar_width.clamp(120.0, 440.0);
                if p.tabs_sleep_minutes != 0 {
                    p.tabs_sleep_minutes = p.tabs_sleep_minutes.clamp(5, 7 * 24 * 60);
                }
                if key == "spaces.links.rules" {
                    let mut seen = std::collections::HashSet::new();
                    p.spaces_links_rules = std::mem::take(&mut p.spaces_links_rules)
                        .into_iter()
                        .filter_map(|r| Some(crate::routes::Route { site: crate::routes::site(&r.site)?, space: r.space }))
                        .rev()
                        .filter(|r| seen.insert(r.site.clone()))
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                }
                if key == "shield.paused" {
                    let mut sites: Vec<String> = p
                        .shield_paused
                        .iter()
                        .filter_map(|v| crate::shield::site_of(v))
                        .collect();
                    sites.sort();
                    sites.dedup();
                    p.shield_paused = sites;
                }
                if key == "shield.lists" {
                    let mut lists: Vec<String> = Vec::new();
                    for l in p.shield_lists.iter().filter_map(|v| crate::shield::custom::subscription_url(v)) {
                        if !lists.contains(&l) {
                            lists.push(l);
                        }
                    }
                    p.shield_lists = lists;
                }
                if !matches!(p.reader_look.as_str(), "system" | "light" | "dark") {
                    return false;
                }
                if key == "search.custom" {
                    p.search_custom = crate::address::normalize_template(&p.search_custom);
                }
                *self = p;
                true
            }
            Err(_) => false,
        }
    }

    /// The template typed searches go to.
    pub fn template(&self) -> &str {
        crate::address::engine_template(&self.search_engine, &self.search_custom)
            .unwrap_or(crate::address::ENGINES[0].2)
    }

    pub fn shift_template(&self) -> Option<&str> {
        if self.search_shift == "none" {
            return None;
        }
        crate::address::engine_template(&self.search_shift, &self.search_custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_search() {
        let p = Prefs::default();
        assert!(p.sidebar && p.layout_cards && p.tabs_address);
        assert_eq!(p.sidebar_width, 232.0);
        assert_eq!(p.search_engine, "google");
        assert_eq!(p.tabs_new_place, "next");
        assert!(!p.address_shown);
        assert_eq!(p.tabs_sleep_minutes, 30);
        assert!(p.shield && p.shield_paused.is_empty());
        assert_eq!(p.reader_look, "system");
        assert!(p.reader_follows);
    }

    #[test]
    fn paused_sites_cleaned() {
        let mut p = Prefs::default();
        assert!(p.set("shield.paused", serde_json::json!(["https://WWW.Example.com/x", "example.com", "  ", "news.example.org"])));
        assert_eq!(p.shield_paused, vec!["example.com", "news.example.org"]);
    }

    #[test]
    fn sleep_minutes_kept_in_range() {
        let mut p = Prefs::default();
        assert!(p.set("tabs.sleep.minutes", serde_json::json!(1)));
        assert_eq!(p.tabs_sleep_minutes, 5);
        assert!(p.set("tabs.sleep.minutes", serde_json::json!(0)));
        assert_eq!(p.tabs_sleep_minutes, 0);
        assert!(!p.set("tabs.sleep.minutes", serde_json::json!(-3)));
    }

    #[test]
    fn set_validates() {
        let mut p = Prefs::default();
        assert!(p.set("sidebar.width", serde_json::json!(999)));
        assert_eq!(p.sidebar_width, 440.0);
        assert!(!p.set("nope", serde_json::json!(1)));
        assert!(!p.set("sidebar", serde_json::json!("x")));
        assert!(p.sidebar);
    }
}
