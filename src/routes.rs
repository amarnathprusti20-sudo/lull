//! Send links to a space, after Search's SpaceRoutes.swift (MIT, see
//! LICENSE-Search): links to chosen sites open in their space, with its
//! sign-ins. A rule is a site, its subdomains with it, and a space; the most
//! specific site wins. Only a link a page opens in a new tab, from a page in
//! another space, is sent: a link followed in its own tab, an address typed,
//! a private tab's links, a sized pop-up and anything not http or https stay
//! where they are, as does a link whose rule names a space that has gone.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub site: String,
    pub space: String,
}

/// What was typed, as the site a rule keeps: "https://www.Notion.so/x",
/// "notion.so" and "*.notion.so" are all "notion.so". None for anything
/// that isn't a host.
pub fn site(typed: &str) -> Option<String> {
    let mut text = typed.trim().to_ascii_lowercase();
    if let Some(rest) = text.strip_prefix("*.") {
        text = rest.to_string();
    }
    if text.is_empty() {
        return None;
    }
    let after = text.split_once("://").map(|(_, r)| r.to_string()).unwrap_or(text);
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    clean(&host)
}

/// The site of a web address; None for anything but http and https.
pub fn site_of(url: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    site(&lower)
}

fn clean(host: &str) -> Option<String> {
    let mut host = host.trim_matches(|c| c == '[' || c == ']').to_string();
    if host.ends_with('.') {
        host.pop();
    }
    if host.starts_with("www.") && host[4..].contains('.') {
        host = host[4..].to_string();
    }
    if host.is_empty() || host.len() > 253 || !host.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.' || c == ':') {
        return None;
    }
    if host.contains(':') {
        return Some(host);
    }
    if host.split('.').any(str::is_empty) || !(host.contains('.') || host == "localhost") {
        return None;
    }
    Some(host)
}

/// The rule for an address: the one whose site is its host or a domain of
/// it, the longest such site when more than one is.
pub fn matching<'a>(url: &str, routes: &'a [Route]) -> Option<&'a Route> {
    let host = site_of(url)?;
    routes
        .iter()
        .filter(|r| host == r.site || (!host.contains(':') && host.ends_with(&format!(".{}", r.site))))
        .max_by_key(|r| r.site.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites() {
        assert_eq!(site("https://www.Notion.so/x").as_deref(), Some("notion.so"));
        assert_eq!(site("*.notion.so").as_deref(), Some("notion.so"));
        assert_eq!(site("notion.so").as_deref(), Some("notion.so"));
        assert_eq!(site("localhost:8080").as_deref(), Some("localhost"));
        assert_eq!(site("nodot"), None);
        assert_eq!(site(""), None);
        assert_eq!(site_of("lull://memory"), None);
    }

    #[test]
    fn longest_wins() {
        let r = vec![
            Route { site: "google.com".into(), space: "A".into() },
            Route { site: "docs.google.com".into(), space: "B".into() },
        ];
        assert_eq!(matching("https://docs.google.com/d/1", &r).unwrap().space, "B");
        assert_eq!(matching("https://mail.google.com/", &r).unwrap().space, "A");
        assert_eq!(matching("https://notgoogle.com/", &r), None);
    }
}
