//! Ctrl+K: the address field raised to switch to an open tab, after Search
//! for Mac's `openPages` (MIT, see LICENSE-Search). Only what is open, never
//! history or an engine: the tab row read when you ask for it.

/// One open tab, as the switcher sees it.
pub struct Page<'a> {
    pub id: u64,
    /// What the tab is called: its own name, else its title, else its address.
    pub label: &'a str,
    /// The page's own title, looked at only when the tab has a name of its own.
    pub raw: &'a str,
    /// Its address as shown.
    pub pretty: &'a str,
    /// When it was last in front (Unix seconds).
    pub touched: u64,
}

/// Most recently looked at first: six with nothing typed, three once the
/// words narrow it down. A tab matches when any of its label, its own title
/// (for a renamed tab) or its address contains what is typed.
pub fn open_pages(pages: &[Page], typed: &str) -> Vec<u64> {
    let needle = typed.trim().to_lowercase();
    let mut hits: Vec<&Page> = pages
        .iter()
        .filter(|p| {
            needle.is_empty()
                || p.label.to_lowercase().contains(&needle)
                || p.raw.to_lowercase().contains(&needle)
                || p.pretty.to_lowercase().contains(&needle)
        })
        .collect();
    // Stable: tabs looked at in the same second keep their row order.
    hits.sort_by(|a, b| b.touched.cmp(&a.touched));
    hits.truncate(if needle.is_empty() { 6 } else { 3 });
    hits.into_iter().map(|p| p.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page<'a>(id: u64, label: &'a str, raw: &'a str, pretty: &'a str, touched: u64) -> Page<'a> {
        Page { id, label, raw, pretty, touched }
    }

    #[test]
    fn newest_first_and_capped() {
        let pages: Vec<Page> = (0..8).map(|i| page(i, "Tab", "", "example.com", i)).collect();
        assert_eq!(open_pages(&pages, ""), vec![7, 6, 5, 4, 3, 2]);
        assert_eq!(open_pages(&pages, " tab "), vec![7, 6, 5]);
    }

    #[test]
    fn matches_label_title_or_address() {
        let pages = [
            page(1, "Mail", "Inbox (3) - Gmail", "mail.google.com", 5),
            page(2, "Lullaby - Wikipedia", "", "en.wikipedia.org/wiki/Lullaby", 9),
            page(3, "Docs", "", "docs.rs", 1),
        ];
        assert_eq!(open_pages(&pages, "GMAIL"), vec![1]);
        assert_eq!(open_pages(&pages, "wiki"), vec![2]);
        assert_eq!(open_pages(&pages, "docs.rs"), vec![3]);
        assert!(open_pages(&pages, "nothing").is_empty());
    }
}
