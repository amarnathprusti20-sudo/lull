//! Local history for the address field's suggestions, after Search's History:
//! fit (4 address starts with it, 3 a word of the host does, 2 every word
//! starts a word of title or address, 1 found inside) times log(2 + visits
//! faded by age).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

const MOST: usize = 20_000;
/// Visits lose weight over about a month.
const FADING_SECS: f64 = 30.0 * 24.0 * 3600.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub count: u32,
    /// Unix seconds.
    #[serde(default)]
    pub last: u64,
}

#[derive(Default)]
pub struct History {
    /// Its file: history.json, or a profile's own (profiles::history_file).
    file: String,
    visits: Vec<Visit>,
    index: HashMap<String, usize>,
    pub dirty: bool,
}

#[derive(Debug, Serialize)]
pub struct Suggestion {
    pub title: String,
    pub url: String,
    /// The address as shown: no scheme, no www.
    pub key: String,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// An address without scheme or www., lowercased, as it is matched.
pub fn key_of(url: &str) -> String {
    let s = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    let s = s.strip_suffix('/').unwrap_or(s);
    s.to_lowercase()
}

fn host_of(key: &str) -> &str {
    key.split(['/', '?', '#']).next().unwrap_or(key)
}

fn starts_word(needle: &str, text: &str) -> bool {
    let mut prev_alnum = false;
    for (i, c) in text.char_indices() {
        let alnum = c.is_alphanumeric();
        if alnum && !prev_alnum && text[i..].starts_with(needle) {
            return true;
        }
        prev_alnum = alnum;
    }
    false
}

fn fit(needle: &str, words: &[&str], key: &str, findable: &str) -> Option<f64> {
    if key.starts_with(needle) {
        return Some(4.0);
    }
    if starts_word(needle, host_of(key)) {
        return Some(3.0);
    }
    if needle.chars().count() < 3 {
        return None;
    }
    if words.iter().all(|w| starts_word(w, findable)) {
        Some(2.0)
    } else if words.iter().all(|w| findable.contains(w)) {
        Some(1.0)
    } else {
        None
    }
}

impl History {
    pub fn load() -> Self {
        Self::load_from("history.json")
    }

    pub fn load_from(file: &str) -> Self {
        let visits: Vec<Visit> = crate::store::read_json(&crate::store::file(file)).unwrap_or_default();
        let mut h = History { file: file.to_string(), visits, ..Default::default() };
        h.reindex();
        h
    }

    pub fn save(&mut self) {
        if self.dirty {
            crate::store::write_json(&crate::store::file(if self.file.is_empty() { "history.json" } else { &self.file }), &self.visits);
            self.dirty = false;
        }
    }

    fn reindex(&mut self) {
        self.index = self.visits.iter().enumerate().map(|(i, v)| (key_of(&v.url), i)).collect();
    }

    fn recordable(url: &str) -> bool {
        url.starts_with("https://") || url.starts_with("http://") || url.starts_with("file:///")
    }

    pub fn visit(&mut self, url: &str, title: &str) {
        if !Self::recordable(url) {
            return;
        }
        let key = key_of(url);
        let t = now();
        match self.index.get(&key) {
            Some(&i) => {
                let v = &mut self.visits[i];
                v.count = v.count.saturating_add(1);
                v.last = t;
                v.url = url.to_string();
                if !title.is_empty() {
                    v.title = title.to_string();
                }
            }
            None => {
                self.index.insert(key, self.visits.len());
                self.visits.push(Visit { url: url.to_string(), title: title.to_string(), count: 1, last: t });
                if self.visits.len() > MOST {
                    self.prune();
                }
            }
        }
        self.dirty = true;
    }

    /// Visits brought in from another browser: a page known here keeps the
    /// higher count and the later visit. Returns how many pages were new.
    pub fn import(&mut self, visits: Vec<Visit>) -> usize {
        let mut added = 0;
        for v in visits {
            if !Self::recordable(&v.url) {
                continue;
            }
            let key = key_of(&v.url);
            match self.index.get(&key) {
                Some(&i) => {
                    let mine = &mut self.visits[i];
                    mine.count = mine.count.max(v.count);
                    if v.last > mine.last {
                        mine.last = v.last;
                    }
                    if mine.title.is_empty() {
                        mine.title = v.title;
                    }
                }
                None => {
                    self.index.insert(key, self.visits.len());
                    self.visits.push(v);
                    added += 1;
                }
            }
        }
        if self.visits.len() > MOST {
            self.prune();
        }
        self.dirty = true;
        added
    }

    /// The title last seen for `url`'s page, if it was ever visited.
    pub fn title_of(&self, url: &str) -> Option<&str> {
        let v = &self.visits[*self.index.get(&key_of(url))?];
        (!v.title.is_empty()).then_some(v.title.as_str())
    }

    pub fn title(&mut self, url: &str, title: &str) {
        if title.is_empty() {
            return;
        }
        if let Some(&i) = self.index.get(&key_of(url)) {
            if self.visits[i].title != title {
                self.visits[i].title = title.to_string();
                self.dirty = true;
            }
        }
    }

    fn prune(&mut self) {
        let t = now();
        self.visits.sort_by(|a, b| Self::weight(b, t).total_cmp(&Self::weight(a, t)));
        self.visits.truncate(MOST * 9 / 10);
        self.reindex();
    }

    fn weight(v: &Visit, t: u64) -> f64 {
        let age = t.saturating_sub(v.last) as f64;
        v.count as f64 * (-age / FADING_SECS).exp()
    }

    pub fn suggest(&self, typed: &str, limit: usize) -> Vec<Suggestion> {
        let needle = typed.trim().to_lowercase();
        let needle = needle
            .split_once("://")
            .map(|(_, r)| r.to_string())
            .unwrap_or(needle);
        let needle = needle.strip_prefix("www.").map(str::to_string).unwrap_or(needle);
        if needle.is_empty() {
            return vec![];
        }
        let words: Vec<&str> = needle.split_whitespace().collect();
        let t = now();
        let mut best: Vec<(f64, usize, &Visit, String)> = Vec::new();
        for v in &self.visits {
            let key = key_of(&v.url);
            let findable = format!("{} {}", v.title.to_lowercase(), key);
            let Some(f) = fit(&needle, &words, &key, &findable) else { continue };
            let score = f * (2.0 + Self::weight(v, t)).ln();
            let len = key.len();
            let pos = best
                .iter()
                .position(|b| score > b.0 || (score == b.0 && len < b.1))
                .unwrap_or(best.len());
            if pos < limit {
                best.insert(pos, (score, len, v, key));
                best.truncate(limit);
            }
        }
        best.into_iter()
            .map(|(_, _, v, key)| Suggestion { title: v.title.clone(), url: v.url.clone(), key })
            .collect()
    }

    /// The rest of the best match after what was typed, to show selected
    /// after the caret. One letter only finishes the top row's site.
    pub fn completion(typed: &str, options: &[Suggestion]) -> Option<String> {
        if typed.is_empty() || typed.contains(' ') {
            return None;
        }
        let single = typed.chars().count() == 1;
        let lower = typed.to_lowercase();
        let take = if single { 1 } else { options.len() };
        for o in options.iter().take(take) {
            let host = host_of(&o.key).to_string();
            let mut endings = vec![host.clone()];
            if !single && o.key != host {
                endings.insert(0, o.key.clone());
            }
            for key in endings {
                if key.len() > lower.len() && key.starts_with(&lower) && key.is_char_boundary(lower.len()) {
                    return Some(key[lower.len()..].to_string());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_and_completes() {
        let mut h = History::default();
        h.visit("https://www.github.com/", "GitHub");
        h.visit("https://github.com/rust-lang/rust", "The Rust repo");
        h.visit("https://news.ycombinator.com/", "Hacker News");
        h.visit("https://github.com/", "GitHub");
        let s = h.suggest("git", 3);
        assert_eq!(s[0].key, "github.com");
        assert_eq!(History::completion("git", &s).as_deref(), Some("hub.com"));
        assert_eq!(History::completion("g", &s).as_deref(), Some("ithub.com"));
        let s = h.suggest("hacker", 3);
        assert_eq!(s[0].key, "news.ycombinator.com");
        assert_eq!(History::completion("hacker", &s), None);
        assert!(h.suggest("", 3).is_empty());
    }
}
