//! What the address field does with text, ported from Search's Address,
//! AtRest, Engine and CleanLink (MIT, see LICENSE-Search).

/// Schemes a tab can show itself.
const OURS: [&str; 6] = ["http", "https", "file", "about", "data", "lull"];

/// Search engines and their templates. `%s` is replaced with the words.
pub const ENGINES: [(&str, &str, &str); 8] = [
    ("google", "Google", "https://www.google.com/search?q=%s"),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("bing", "Bing", "https://www.bing.com/search?q=%s"),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q=%s"),
    ("startpage", "Startpage", "https://www.startpage.com/sp/search?query=%s"),
    ("kagi", "Kagi", "https://kagi.com/search?q=%s"),
    ("brave", "Brave Search", "https://search.brave.com/search?q=%s"),
    ("qwant", "Qwant", "https://www.qwant.com/?q=%s"),
];

/// The template for an engine key, or a custom template ("custom").
pub fn engine_template<'a>(key: &str, custom: &'a str) -> Option<&'a str> {
    if key == "custom" {
        return valid_custom(custom).then_some(custom);
    }
    ENGINES.iter().find(|e| e.0 == key).map(|e| e.2)
}

pub fn engine_name(key: &str) -> &'static str {
    ENGINES.iter().find(|e| e.0 == key).map(|e| e.1).unwrap_or("your search engine")
}

/// A custom template must be http(s) and say where the words go.
pub fn valid_custom(t: &str) -> bool {
    let t = t.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && t.contains("%s") && !t.contains(' ')
}

/// Accept the {searchTerms} form other browsers export.
pub fn normalize_template(t: &str) -> String {
    t.trim().replace("{searchTerms}", "%s")
}

/// Percent-encode everything but RFC 3986's unreserved characters.
pub fn encode(words: &str) -> String {
    let mut out = String::with_capacity(words.len() * 3);
    for b in words.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn search_url(template: &str, words: &str) -> String {
    template.replace("%s", &encode(words.trim()))
}

/// Typed text to an address, or None when it is a search.
pub fn url_from(typed: &str) -> Option<String> {
    let text = typed.trim();
    if text.is_empty() || text.contains(' ') {
        return None;
    }
    // Written with a scheme, it is taken at its word.
    if let Some(i) = text.find("://") {
        let scheme = text[..i].to_ascii_lowercase();
        return OURS.contains(&scheme.as_str()).then(|| text.to_string());
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("about:") || lower.starts_with("data:") {
        return Some(text.to_string());
    }
    // Everything else has to look like a host before it gets a scheme.
    let head: &str = text.split(['/', '?', '#']).next().unwrap_or("");
    if head.contains('@') {
        return None; // an email address
    }
    if head.starts_with("[::1]") {
        return Some(format!("http://{text}"));
    }
    let host = head.split(':').next().unwrap_or(head).to_ascii_lowercase();
    if !looks_like_host(&host) {
        return None;
    }
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || lan_name(&host)
        || host == "127.0.0.1"
        || host == "0.0.0.0"
        || private_range(&host);
    Some(format!("{}{}", if local { "http://" } else { "https://" }, text))
}

/// A path to an existing file typed as C:\... or C:/... becomes a file: URL.
/// Only checked when the address is committed.
pub fn file_url(typed: &str) -> Option<String> {
    let t = typed.trim().trim_matches('"');
    let b = t.as_bytes();
    let drive = b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    if !drive || !std::path::Path::new(t).is_file() {
        return None;
    }
    let mut url = String::from("file:///");
    for ch in t.chars() {
        match ch {
            '\\' => url.push('/'),
            ' ' => url.push_str("%20"),
            '#' => url.push_str("%23"),
            '%' => url.push_str("%25"),
            c => url.push(c),
        }
    }
    Some(url)
}

/// What the field leads to: an address, or a search with `template`.
pub fn resolve(typed: &str, template: &str) -> Option<String> {
    let t = typed.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(u) = file_url(t).or_else(|| url_from(t)) {
        return Some(reachable(&u));
    }
    Some(search_url(template, t))
}

/// Dev servers print 0.0.0.0 as their address; open it as localhost.
fn reachable(url: &str) -> String {
    for scheme in ["http://", "https://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            if rest == "0.0.0.0" || rest.starts_with("0.0.0.0:") || rest.starts_with("0.0.0.0/") {
                return format!("{scheme}localhost{}", &rest[7..]);
            }
        }
    }
    url.to_string()
}

pub fn lan_name(host: &str) -> bool {
    ["local", "lan", "home", "home.arpa", "localdomain", "internal"]
        .iter()
        .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

fn octets(host: &str) -> Option<[u8; 4]> {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut o = [0u8; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        o[i] = p.parse().ok()?;
    }
    Some(o)
}

fn private_range(host: &str) -> bool {
    match octets(host) {
        Some(o) => o[0] == 10 || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..=31).contains(&o[1])),
        None => false,
    }
}

fn looks_like_host(host: &str) -> bool {
    if host == "localhost" || octets(host).is_some() {
        return true;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let ok = labels.iter().all(|l| {
        !l.is_empty()
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_alphanumeric() || c == '-')
    });
    let tld = labels[labels.len() - 1];
    ok && tld.chars().count() >= 2 && tld.chars().all(|c| c.is_alphabetic())
}

/// The parts of an http(s)-like address Lull needs.
#[derive(Debug, PartialEq)]
pub struct Parts<'a> {
    pub scheme: &'a str,
    pub host: &'a str,
    pub port: Option<&'a str>,
    /// Path, query and fragment, starting with '/', '?' or '#' (or empty).
    pub rest: &'a str,
}

pub fn parts(url: &str) -> Option<Parts<'_>> {
    let i = url.find("://")?;
    let scheme = &url[..i];
    let after = &url[i + 3..];
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..end];
    let rest = &after[end..];
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if hostport.starts_with('[') {
        match hostport.find(']') {
            Some(j) => (&hostport[..=j], hostport[j + 1..].strip_prefix(':')),
            None => (hostport, None),
        }
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => (h, Some(p)),
            _ => (hostport, None),
        }
    };
    Some(Parts { scheme, host, port, rest })
}

/// The address as the field shows it for editing: the scheme and a lone "/"
/// are left off only when typing the result gives back the same address.
pub fn editable(url: &str) -> String {
    let Some(i) = url.find("://") else { return url.to_string() };
    let short = &url[i + 3..];
    let mut candidates = vec![short.to_string()];
    if let Some(p) = parts(url) {
        if p.rest == "/" {
            candidates.insert(0, short.trim_end_matches('/').to_string());
        }
    }
    for c in candidates {
        if let Some(back) = url_from(&c) {
            if back == url || format!("{back}/") == url {
                return c;
            }
        }
    }
    url.to_string()
}

/// What a tab says before the page gives its title: host without www. plus path.
pub fn pretty(url: &str) -> String {
    let Some(p) = parts(url) else { return url.to_string() };
    if p.host.is_empty() {
        return url.to_string();
    }
    let bare = p.host.strip_prefix("www.").unwrap_or(p.host);
    let path = p.rest.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() || path == "/" { bare.to_string() } else { format!("{bare}{path}") }
}

/// Suffixes under which anyone can register a name. A short list: Windows
/// has no public suffix list of its own, so the common multi-label ones are
/// here and everything else counts as a one-label suffix.
const SUFFIXES: [&str; 48] = [
    "co.uk", "org.uk", "ac.uk", "gov.uk", "me.uk", "ltd.uk", "plc.uk", "com.au", "net.au",
    "org.au", "edu.au", "gov.au", "co.nz", "org.nz", "co.jp", "ne.jp", "or.jp", "ac.jp",
    "co.kr", "or.kr", "com.sg", "edu.sg", "gov.sg", "org.sg", "com.my", "co.in", "org.in",
    "com.cn", "com.hk", "com.tw", "com.br", "com.mx", "com.ar", "co.za", "com.tr", "co.id",
    "com.ph", "com.vn", "github.io", "gitlab.io", "pages.dev", "vercel.app", "netlify.app",
    "herokuapp.com", "blogspot.com", "web.app", "firebaseapp.com", "azurewebsites.net",
];

pub fn registrable(host: &str) -> String {
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 {
        return host.to_string();
    }
    let last_two = labels[labels.len() - 2..].join(".");
    let take = if SUFFIXES.contains(&last_two.as_str()) { 3 } else { 2 };
    labels[labels.len().saturating_sub(take)..].join(".")
}

/// The live tab's address at rest: dim lead ("gist."), the registrable name,
/// a non-default port, and whether to say "Not secure".
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct AtRest {
    pub lead: String,
    pub name: String,
    pub tail: String,
    pub insecure: bool,
}

pub fn at_rest(url: &str) -> Option<AtRest> {
    let p = parts(url)?;
    let scheme = p.scheme.to_ascii_lowercase();
    match scheme.as_str() {
        "http" | "https" => {
            let host = p.host.to_ascii_lowercase();
            if host.is_empty() {
                return None;
            }
            let ip = host.contains(':') || octets(&host).is_some();
            let bare = if !ip && host.starts_with("www.") && host.split('.').count() > 2 {
                &host[4..]
            } else {
                &host
            };
            let (lead, name) = if ip {
                (String::new(), bare.to_string())
            } else {
                let name = registrable(bare);
                let lead = bare[..bare.len() - name.len()].to_string();
                (lead, name)
            };
            let standard = if scheme == "https" { "443" } else { "80" };
            let tail = match p.port {
                Some(port) if port != standard => format!(":{port}"),
                _ => String::new(),
            };
            let local = host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "[::1]";
            Some(AtRest { lead, name, tail, insecure: scheme == "http" && !local })
        }
        "file" => {
            let file = p.rest.rsplit('/').next().unwrap_or("");
            Some(AtRest {
                lead: String::new(),
                name: if file.is_empty() { "File".into() } else { file.replace("%20", " ") },
                tail: String::new(),
                insecure: false,
            })
        }
        _ => None,
    }
}

/// Copy Clean Link: drop parameters that only say where a click came from.
pub fn clean_link(url: &str) -> String {
    const TRACKING: [&str; 15] = [
        "fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "yclid", "twclid", "ttclid",
        "mc_eid", "igshid", "igsh", "_hsenc", "_hsmi", "mkt_tok",
    ];
    const SIGNATURES: [&str; 4] = ["x-amz-signature", "x-goog-signature", "signature", "sig"];
    let Some(p) = parts(url) else { return url.to_string() };
    let scheme = p.scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return url.to_string();
    }
    let Some(q) = url.find('?') else { return url.to_string() };
    let frag = url[q..].find('#').map(|f| q + f).unwrap_or(url.len());
    let query = &url[q + 1..frag];
    if query.is_empty() {
        return url.to_string();
    }
    let host = p.host.to_ascii_lowercase();
    let pieces: Vec<&str> = query.split('&').collect();
    let name = |piece: &str| piece.split('=').next().unwrap_or("").replace('+', " ").to_ascii_lowercase();
    if pieces.iter().any(|x| SIGNATURES.contains(&name(x).as_str())) {
        return url.to_string();
    }
    let tracks = |n: &str| {
        n.starts_with("utm_")
            || TRACKING.contains(&n)
            || (n == "si"
                && ["youtube.com", "youtu.be", "spotify.com"]
                    .iter()
                    .any(|s| host == *s || host.ends_with(&format!(".{s}"))))
    };
    let kept: Vec<&str> = pieces.iter().copied().filter(|x| !tracks(&name(x))).collect();
    if kept.len() == pieces.len() {
        return url.to_string();
    }
    let mut out = url[..q].to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    out.push_str(&url[frag..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: &str = "https://www.google.com/search?q=%s";

    #[test]
    fn classifies_like_search() {
        assert_eq!(url_from("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(url_from("github.com/rust-lang").as_deref(), Some("https://github.com/rust-lang"));
        assert_eq!(url_from("localhost:3000").as_deref(), Some("http://localhost:3000"));
        assert_eq!(url_from("192.168.1.1").as_deref(), Some("http://192.168.1.1"));
        assert_eq!(url_from("8.8.8.8").as_deref(), Some("https://8.8.8.8"));
        assert_eq!(url_from("printer.local").as_deref(), Some("http://printer.local"));
        assert_eq!(url_from("[::1]:8080").as_deref(), Some("http://[::1]:8080"));
        assert_eq!(url_from("http://x.y").as_deref(), Some("http://x.y"));
        assert_eq!(url_from("about:blank").as_deref(), Some("about:blank"));
        assert_eq!(url_from("todo"), None);
        assert_eq!(url_from("hello world.com"), None);
        assert_eq!(url_from("me@mail.com"), None);
        assert_eq!(url_from("v1.2"), None);
        assert_eq!(url_from("ftp://x.com"), None);
        assert_eq!(url_from("10.io").as_deref(), Some("https://10.io"));
    }

    #[test]
    fn resolves_searches() {
        assert_eq!(resolve("rust lang", G).unwrap(), "https://www.google.com/search?q=rust%20lang");
        assert_eq!(resolve("c++", G).unwrap(), "https://www.google.com/search?q=c%2B%2B");
        assert_eq!(resolve("0.0.0.0:5173", G).unwrap(), "http://localhost:5173");
        assert_eq!(resolve("   ", G), None);
    }

    #[test]
    fn editable_and_pretty() {
        assert_eq!(editable("https://example.com/"), "example.com");
        assert_eq!(editable("https://example.com/a?b=1"), "example.com/a?b=1");
        assert_eq!(editable("http://example.com/"), "http://example.com/");
        assert_eq!(editable("http://localhost:3000/"), "localhost:3000");
        assert_eq!(pretty("https://www.example.com/a/b?x#y"), "example.com/a/b");
        assert_eq!(pretty("https://example.com/"), "example.com");
    }

    #[test]
    fn at_rest_names() {
        let a = at_rest("https://gist.github.com/x").unwrap();
        assert_eq!((a.lead.as_str(), a.name.as_str(), a.insecure), ("gist.", "github.com", false));
        let b = at_rest("http://www.bbc.co.uk:8080/").unwrap();
        assert_eq!((b.lead.as_str(), b.name.as_str(), b.tail.as_str(), b.insecure), ("", "bbc.co.uk", ":8080", true));
        assert!(!at_rest("http://localhost:3000/").unwrap().insecure);
        assert_eq!(at_rest("about:blank"), None);
    }

    #[test]
    fn cleans_links() {
        assert_eq!(clean_link("https://a.com/p?utm_source=x&id=2&fbclid=9#top"), "https://a.com/p?id=2#top");
        assert_eq!(clean_link("https://a.com/p?utm_source=x"), "https://a.com/p");
        assert_eq!(clean_link("https://youtu.be/v?si=abc"), "https://youtu.be/v");
        assert_eq!(clean_link("https://other.com/v?si=abc"), "https://other.com/v?si=abc");
        assert_eq!(clean_link("https://s3.com/f?utm_x=1&X-Amz-Signature=z"), "https://s3.com/f?utm_x=1&X-Amz-Signature=z");
    }
}
