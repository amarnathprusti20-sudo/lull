//! Hiding page elements, after Search for Mac's Curtain.swift (MIT, see
//! LICENSE-Search): a list of selectors per site in hidden.json, put on as a
//! stylesheet before the page draws, so nothing is seen arriving and leaving.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One thing taken off a site (or moved or resized), in Search's own shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Veil {
    pub selector: String,
    /// What it was, in words.
    pub label: String,
    /// How big it was and where it sat when hidden: "W×H · top left".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Seconds since 2001-01-01, as Swift's JSONEncoder writes a Date.
    pub date: f64,
    /// What it was (kind, picture, words), checked on later visits before
    /// it is hidden; none for a steady id or a test hook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print: Option<String>,
    /// Where else to look for it when its place holds something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// Moved or resized rather than hidden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dx: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dy: Option<f64>,
}

impl Shape {
    fn over(self, old: Option<Shape>) -> Shape {
        let old = old.unwrap_or_default();
        Shape {
            width: self.width.or(old.width),
            height: self.height.or(old.height),
            dx: self.dx.or(old.dx),
            dy: self.dy.or(old.dy),
        }
    }
    fn moved(&self) -> bool {
        self.dx.is_some() || self.dy.is_some()
    }
    pub fn resized(&self) -> bool {
        self.width.is_some() || self.height.is_some()
    }
    fn done(&self) -> &'static str {
        match (self.moved(), self.resized()) {
            (true, true) => "Moved and resized",
            (true, false) => "Moved",
            _ => "Resized",
        }
    }
}

/// Seconds since 2001-01-01 (Apple's reference date) for now.
pub fn now_2001() -> f64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    unix - 978_307_200.0
}

impl Veil {
    /// The name the page's marks give it, the same from one launch to the
    /// next: FNV-1a over selector, newline, print, in base 36.
    pub fn key(&self) -> String {
        let mut hash: u32 = 2_166_136_261;
        let text = format!("{}\n{}", self.selector, self.print.as_deref().unwrap_or(""));
        for b in text.bytes() {
            hash = (hash ^ b as u32).wrapping_mul(16_777_619);
        }
        format!("v{}", base36(hash))
    }

    /// What finds it on the page as hidden.
    pub fn target(&self) -> String {
        match self.print {
            None => self.selector.clone(),
            Some(_) => format!("[data-office-veiled~=\"{}\"]", self.key()),
        }
    }

    /// Its rule in the site's stylesheet; a checked one carries what to check
    /// in a comment the page script reads.
    pub fn rule(&self) -> String {
        let one = |sel: &str| match &self.shape {
            Some(s) => shape_rule(sel, s),
            None => rule(sel),
        };
        let Some(print) = &self.print else { return one(&self.selector) };
        let guarded = serde_json::json!({"k": self.key(), "s": self.selector, "p": print, "f": self.family.clone().unwrap_or_default()});
        // "/" written as "\/", as Swift's encoder does, so no "*/" ends it early.
        let json = guarded.to_string().replace('/', "\\/");
        format!("/*office-guard {json}*/\n{}", one(&self.target()))
    }
}

fn base36(mut n: u32) -> String {
    if n == 0 {
        return "0".into();
    }
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while n > 0 {
        out.push(digits[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

/// One thing taken off, raised above any rule a page is likely to write.
pub fn rule(selector: &str) -> String {
    format!(":is({selector}):not(#office-veiled):not(#office-veiled):not(#office-veiled) {{ display: none !important; }}")
}

pub fn shape_rule(selector: &str, s: &Shape) -> String {
    let px = |v: f64| format!("{}px", v.round() as i64);
    let mut parts: Vec<String> = Vec::new();
    if s.resized() {
        parts.push("box-sizing: border-box !important".into());
    }
    if let Some(w) = s.width {
        parts.extend([format!("width: {} !important", px(w)), "max-width: none !important".into(), "min-width: 0 !important".into(), "flex: none !important".into()]);
    }
    if let Some(h) = s.height {
        parts.extend([format!("height: {} !important", px(h)), "max-height: none !important".into(), "min-height: 0 !important".into()]);
    }
    if s.moved() {
        parts.push(format!("translate: {} {} !important", px(s.dx.unwrap_or(0.0)), px(s.dy.unwrap_or(0.0))));
    }
    format!(":is({selector}):not(#office-veiled):not(#office-veiled):not(#office-veiled) {{ {}; }}", parts.join("; "))
}

/// The site a page's things are kept under: its host, lowercased, without
/// a leading "www.".
pub fn host_of(url: &str) -> Option<String> {
    let p = crate::address::parts(url)?;
    if p.scheme != "http" && p.scheme != "https" {
        return None;
    }
    let host = p.host.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

#[derive(Default)]
pub struct Curtain {
    pub by_host: BTreeMap<String, Vec<Veil>>,
}

impl Curtain {
    pub fn load() -> Self {
        let by_host = crate::store::read_json(&crate::store::file("hidden.json")).unwrap_or_default();
        Curtain { by_host }
    }

    pub fn save(&self) {
        crate::store::write_json(&crate::store::file("hidden.json"), &self.by_host);
    }

    pub fn veils(&self, host: &str) -> &[Veil] {
        self.by_host.get(host).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn hide(&mut self, veil: Veil, host: &str) {
        let list = self.by_host.entry(host.to_string()).or_default();
        if !list.iter().any(|v| v.selector == veil.selector) {
            list.push(veil);
        }
    }

    /// Moved or resized: kept with what was done to it before, last in the
    /// list so Ctrl+Z takes it back first. False when it is hidden already.
    pub fn shape(&mut self, mut veil: Veil, host: &str) -> bool {
        let Some(shape) = veil.shape else { return false };
        let list = self.by_host.entry(host.to_string()).or_default();
        let old = list.iter().find(|v| v.selector == veil.selector).cloned();
        if let Some(o) = &old {
            if o.shape.is_none() {
                return false;
            }
        }
        let made = shape.over(old.and_then(|o| o.shape));
        veil.label = format!("{} · {}", made.done(), veil.label);
        veil.shape = Some(made);
        list.retain(|v| v.selector != veil.selector);
        list.push(veil);
        true
    }

    pub fn restore(&mut self, selector: &str, host: &str) -> Option<Veil> {
        let list = self.by_host.get_mut(host)?;
        let i = list.iter().position(|v| v.selector == selector)?;
        let gone = list.remove(i);
        if list.is_empty() {
            self.by_host.remove(host);
        }
        Some(gone)
    }

    pub fn undo(&mut self, host: &str) -> Option<Veil> {
        let list = self.by_host.get_mut(host)?;
        let last = list.pop();
        if list.is_empty() {
            self.by_host.remove(host);
        }
        last
    }

    pub fn restore_all(&mut self, host: &str) {
        self.by_host.remove(host);
    }

    /// A site's stylesheet, each selector in a rule of its own; `without`
    /// leaves one out (how a row in the list shows what it would bring back).
    pub fn css(&self, host: &str, without: Option<&str>) -> String {
        self.veils(host)
            .iter()
            .filter(|v| Some(v.selector.as_str()) != without)
            .map(Veil::rule)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The start of every page: the pointing mode, asleep, and the site's
    /// stylesheet, every site's being written in and the page's own picked.
    pub fn page_script(&self, extra: &BTreeMap<String, String>) -> String {
        let mut sheets: BTreeMap<String, String> = self.by_host.keys().map(|h| (h.clone(), self.css(h, None))).collect();
        for (h, css) in extra {
            let s = sheets.entry(h.clone()).or_default();
            s.push('\n');
            s.push_str(css);
        }
        format!(
            "(function () {{\n  if (window !== window.top) return;\n{}\n  var sheets = {};\n  var h = location.hostname.toLowerCase().replace(/^www\\./, '');\n  var css = sheets[h];\n  if (css) {{ window.__officeSheet('office-veil', css); window.__officeGuard(css); }}\n}})();",
            include_str!("page/veil.js"),
            serde_json::to_string(&sheets).unwrap_or_else(|_| "{}".into())
        )
    }
}

/// The script that puts a site's stylesheet on a page already open, and
/// answers whether what `target` names is still on screen afterwards.
pub fn apply_js(css: &str, target: Option<&str>) -> String {
    let css = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into());
    let check = match target {
        Some(t) => format!(
            "try {{ var el = document.querySelector({}); return !!el && getComputedStyle(el).display !== 'none'; }} catch (e) {{ return false; }}",
            serde_json::to_string(t).unwrap_or_else(|_| "\"\"".into())
        ),
        None => "return null;".into(),
    };
    format!("(function () {{ if (!window.__officeSheet) return null; window.__officeSheet('office-veil', {css}); window.__officeGuard({css}); {check} }})()")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn veil(sel: &str, print: Option<&str>) -> Veil {
        Veil { selector: sel.into(), label: "x".into(), note: None, date: 0.0, print: print.map(Into::into), family: None, shape: None }
    }

    #[test]
    fn keys_and_rules() {
        // FNV-1a of "#ad\n", as Search's Veil.key computes it.
        let v = veil("#ad", None);
        let mut h: u32 = 2_166_136_261;
        for b in "#ad\n".bytes() {
            h = (h ^ b as u32).wrapping_mul(16_777_619);
        }
        assert_eq!(v.key(), format!("v{}", base36(h)));
        assert_eq!(v.rule(), ":is(#ad):not(#office-veiled):not(#office-veiled):not(#office-veiled) { display: none !important; }");
        let p = veil("body > div:nth-of-type(2)", Some("div\n\nBuy now */"));
        let r = p.rule();
        assert!(r.starts_with("/*office-guard {"));
        assert_eq!(r.matches("*/").count(), 1, "the print can't end the comment");
        assert!(r.contains(&format!("[data-office-veiled~=\"{}\"]", p.key())));
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://WWW.Example.com:8080/x").as_deref(), Some("example.com"));
        assert_eq!(host_of("https://news.example.org/").as_deref(), Some("news.example.org"));
        assert_eq!(host_of("lull://memory"), None);
    }

    #[test]
    fn shapes_and_undo() {
        let mut c = Curtain::default();
        c.hide(veil("#a", None), "s");
        let mut moved = veil("#b", None);
        moved.shape = Some(Shape { dx: Some(10.4), dy: Some(-3.6), ..Default::default() });
        assert!(c.shape(moved, "s"));
        let mut hidden_moved = veil("#a", None);
        hidden_moved.shape = Some(Shape { width: Some(5.0), ..Default::default() });
        assert!(!c.shape(hidden_moved, "s"), "a hidden thing isn't moved");
        assert!(c.css("s", None).contains("translate: 10px -4px !important"));
        assert_eq!(c.veils("s")[1].label, "Moved · x");
        assert_eq!(c.undo("s").unwrap().selector, "#b");
        assert!(c.restore("#a", "s").is_some());
        assert!(c.by_host.is_empty());
    }
}
