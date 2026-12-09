//! Blocking ads and trackers, after Search's Shield (Shield.swift,
//! YouTubeAds.swift, SoundCloudAds.swift; see LICENSE-Search).
//!
//! Requests are checked as WebView2 makes them (the engine asks
//! [`blocks`] from its WebResourceRequested handler), against Search's own
//! short list written in the usual filter syntax and matched by Brave's
//! adblock crate. The few page boxes that are only ever ads are hidden by a
//! style sheet every page adopts at its start ([`page_script`]).
//!
//! Everything lives in a thread-local, so the engine's callbacks can ask
//! without borrowing the app.

use std::cell::RefCell;

use adblock::{
    Engine,
    lists::{FilterSet, ParseOptions},
    request::Request,
};

/// Third parties whose only job is to watch or to sell. First-party
/// requests are untouched: a site's own scripts are the site.
const UNWANTED: &[&str] = &[
    "doubleclick.net", "googlesyndication.com", "googleadservices.com",
    "googletagservices.com", "google-analytics.com", "googletagmanager.com",
    "adservice.google.com", "amazon-adsystem.com", "adnxs.com", "adsrvr.org",
    "criteo.com", "criteo.net", "taboola.com", "outbrain.com",
    "rubiconproject.com", "pubmatic.com", "openx.net", "casalemedia.com",
    "smartadserver.com", "sharethrough.com", "indexww.com", "bidswitch.net",
    "33across.com", "teads.tv", "moatads.com", "adroll.com",
    "scorecardresearch.com", "quantserve.com", "chartbeat.com",
    "hotjar.com", "mouseflow.com", "fullstory.com", "clarity.ms",
    "mixpanel.com", "amplitude.com", "segment.com", "segment.io",
    "branch.io", "appsflyer.com", "adjust.com", "analytics.tiktok.com",
    "connect.facebook.net", "ads-twitter.com", "analytics.twitter.com",
    // Playwire's ad stack and the scripts that bring ads back past a blocker.
    "intergient.com", "btloader.com", "ad-delivery.net", "mentorsticks.com",
    "dns-finder.com", "confiant-integrations.net", "cloudflareinsights.com",
    // RaiPlay's display and video ads, and Nielsen's audience measurement.
    "smartclip.net", "imrworldwide.com",
];

/// YouTube's own ad paths: its ad reports and ad breaks, served from YouTube.
const YOUTUBE_PATHS: &[&str] = &[
    "/api/stats/ads", "/pagead/", "/ptracking", "/get_midroll_info",
    "/youtubei/v1/player/ad_break", "/pcs/activeview",
];

/// Network rules beyond the third-party list, in filter syntax.
const EXTRA: &[&str] = &[
    // The player's quality reports for an ad, never the video's own.
    r"/^https?:\/\/([^\/]+\.)?youtube\.com\/api\/stats\/qoe\?.*adformat=/",
    // Google's ad paths and the video ads SDK, only from YouTube's pages:
    // other sites' players may need the SDK to play at all.
    "||google.com/pagead/$domain=youtube.com|youtube-nocookie.com",
    "||imasdk.googleapis.com^$domain=youtube.com|youtube-nocookie.com",
    // YouTube's own blocker test: let through on YouTube's pages only.
    "@@||static.doubleclick.net/instream/ad_status.js$domain=youtube.com|youtube-nocookie.com",
    // SoundCloud's audio ads between tracks, and the ad-only scripts on its
    // pages (podcast players elsewhere need AdsWizz to work).
    "||api-v2.soundcloud.com/audio-ads",
    "||adswizz.com^$domain=soundcloud.com",
    "||htlbid.com^$domain=soundcloud.com",
];

/// The few slots that are reliably an advertisement and nothing else; kept
/// short, as a long cosmetic list is how a blocker starts eating the page.
const SLOTS: &[&str] = &[
    ".adsbygoogle", "ins.adsbygoogle", "[id^=\"google_ads_\"]",
    "[id^=\"div-gpt-ad\"]", "[id^=\"taboola-\"]", "#taboola-below-article",
    "iframe[src*=\"doubleclick.net\"]", "iframe[src*=\"googlesyndication\"]",
    "iframe[src*=\"amazon-adsystem\"]",
    ".ad-slot", ".ad-slot-container", ".top-banner-ad-container",
    ".ad-leaderboard", ".ad-billboard", ".ad-giga", ".ad-mpu", ".ad-mrec",
    ".ad-unit", ".adunit", ".adslot", ".dfp-ad", ".gpt-ad", ".w_ad",
];

/// Slots too plainly named to hide everywhere, hidden only on the sites
/// EasyList's own site rules hide them on; and the sites' own ad elements.
const BY_SITE: &[(&[&str], &str)] = &[
    (&["as.com", "elpais.com"], ".ad"),
    (&["theguardian.com"], ".top-fronts-banner-ad-container"),
    (&["independent.co.uk", "the-independent.com"], "#billboard-wrapper"),
    (&["cnn.com"], ".ad-slot-header__wrapper"),
    (&["albumoftheyear.org"], ".headerAd, .homePageAdSquare"),
    // Reddit's promoted posts.
    (&["reddit.com"], "shreddit-ad-post, shreddit-comments-page-ad, shreddit-sidebar-ad, shreddit-dynamic-ad-link, comment-tree-ad, .promotedlink"),
    // SoundCloud's banner boxes around an ad slot.
    (&["soundcloud.com"], ".bannerAd"),
    // YouTube's sponsored tiles, banners and promoted cards.
    (&["youtube.com"], "ytd-rich-item-renderer:has(> #content > ytd-ad-slot-renderer), \
ytd-rich-item-renderer:has(ytd-ad-slot-renderer), \
ytd-rich-section-renderer:has(> #content > ytd-statement-banner-renderer), \
ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-display-ad-renderer, \
ytd-promoted-sparkles-web-renderer, ytd-promoted-video-renderer, \
ytd-compact-promoted-video-renderer, ytd-search-pyv-renderer, \
ytd-banner-promo-renderer, ytd-statement-banner-renderer, \
ytd-video-masthead-ad-v3-renderer, #masthead-ad, \
ytd-companion-slot-renderer, ytd-action-companion-ad-renderer, \
ytd-player-legacy-desktop-watch-ads-renderer, \
ytm-rich-item-renderer:has(> ad-slot-renderer), ad-slot-renderer, \
ytm-promoted-sparkles-web-renderer, ytm-companion-ad-renderer"),
];

/// The built-in list in filter syntax.
fn built_in() -> Vec<String> {
    let mut rules: Vec<String> = UNWANTED.iter().map(|d| format!("||{d}^$third-party")).collect();
    rules.extend(YOUTUBE_PATHS.iter().map(|p| format!("||youtube.com{p}")));
    rules.extend(EXTRA.iter().map(|r| r.to_string()));
    rules
}

pub mod custom;

pub struct Shield {
    /// Block Ads and Trackers, everywhere it isn't paused.
    pub on: bool,
    /// Sites it is off for, with their subdomains.
    paused: Vec<String>,
    engine: Engine,
    /// Your own filters and subscriptions, when turned on and built.
    custom: Option<Engine>,
}

impl Shield {
    fn new() -> Self {
        let mut set = FilterSet::new(false);
        set.add_filter_list(built_in().join("\n"), ParseOptions::default());
        Shield { on: true, paused: Vec::new(), engine: Engine::new_with_filter_set(set), custom: None }
    }
}

thread_local! {
    static SHIELD: RefCell<Shield> = RefCell::new(Shield::new());
}

/// The host of an address, lowercased, without a trailing dot.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?;
    let host = if let Some(v6) = hostport.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        hostport.split(':').next()?
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// A site as typed into "Sites it's off for" (an address or a bare host),
/// as Search keeps it: lowercased, without `*.`, `www.` or trailing dots.
pub fn site_of(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    if text.is_empty() {
        return None;
    }
    let url = if text.contains("://") { text } else { format!("http://{text}") };
    let mut host = host_of(&url)?;
    if let Some(h) = host.strip_prefix("*.") {
        host = h.to_string();
    }
    if host.starts_with("www.") && host[4..].contains('.') {
        host = host[4..].to_string();
    }
    let ok = host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c));
    (ok && !host.starts_with('.') && !host.contains("..")).then_some(host)
}

/// The site an address is on: its registrable domain (hark.com for
/// app.hark.com), for web pages only.
pub fn registrable(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    let parsed = adblock::url_parser::parse_url(url)?;
    let domain = parsed.domain().trim_matches('.').to_ascii_lowercase();
    (!domain.is_empty()).then_some(domain)
}

/// Search's PopUnders.refuses: a new tab asked for on a press of the mouse,
/// with no size, for a web page on another site than the tab's page, the
/// asking frame's and the pressed link's.
pub fn pop_under(target: &str, page: &str, frame: Option<&str>, link: Option<&str>, sized: bool) -> bool {
    if sized {
        return false;
    }
    let Some(site) = registrable(target) else { return false };
    let own = [Some(page), frame, link].into_iter().flatten().filter_map(registrable).any(|s| s == site);
    !own
}

/// Whether `site` (a paused entry) covers `host`: the site itself, or one of
/// its subdomains. A single-label site is matched exactly, never as a suffix.
fn covers(site: &str, host: &str) -> bool {
    host == site || (site.contains('.') && host.ends_with(&format!(".{site}")))
}

/// Set from Lull's preferences.
pub fn configure(on: bool, paused: &[String]) {
    SHIELD.with(|s| {
        let mut s = s.borrow_mut();
        s.on = on;
        s.paused = paused.iter().map(|p| p.to_ascii_lowercase()).collect();
    });
}

/// Whether blocking is at work on a page at `page_url`.
pub fn active_on(page_url: &str) -> bool {
    SHIELD.with(|s| {
        let s = s.borrow();
        s.on && !host_of(page_url).is_some_and(|h| s.paused.iter().any(|p| covers(p, &h)))
    })
}

/// Whether a request for `url`, made by the page at `page_url`, is stopped.
/// `kind` is the adblock request type ("script", "image", "subdocument"…).
pub fn blocks(url: &str, page_url: &str, kind: &str) -> bool {
    if !url.starts_with("http") || !active_on(page_url) {
        return false;
    }
    SHIELD.with(|s| {
        let s = s.borrow();
        Request::new(url, page_url, kind, "get")
            .map(|r| {
                s.engine.check_network_request(&r).should_block()
                    || s.custom.as_ref().is_some_and(|c| c.check_network_request(&r).should_block())
            })
            .unwrap_or(false)
    })
}

/// Put your own filters' engine in place (None: none).
pub fn set_custom(engine: Option<Engine>) {
    SHIELD.with(|s| s.borrow_mut().custom = engine);
}

/// The script a page runs as it starts, for your own filters' hide rules:
/// the rules for its site, and the generic ones for the class and id names
/// it uses, which it reports as they appear. None when there's nothing to do.
pub fn custom_cosmetics(page_url: &str) -> Option<String> {
    if !active_on(page_url) {
        return None;
    }
    SHIELD.with(|s| {
        let s = s.borrow();
        let c = s.custom.as_ref()?;
        let r = c.url_cosmetic_resources(page_url);
        let hide: Vec<&String> = r.hide_selectors.iter().collect();
        if hide.is_empty() && r.generichide {
            return None;
        }
        Some(format!(
            r#"(() => {{ try {{
  if (window.__lullHide) return;
  const sheet = new CSSStyleSheet();
  const seen = new Set();
  const hide = list => {{ for (const sel of list) if (!seen.has(sel)) {{
    seen.add(sel);
    try {{ sheet.insertRule(sel + ' {{ display: none !important; }}', sheet.cssRules.length); }} catch (e) {{}}
  }} }};
  Object.defineProperty(window, '__lullHide', {{ value: hide }});
  hide({hide});
  const put = () => {{ if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]; }};
  put();
  if ({generic}) {{
    const classes = new Set(), ids = new Set();
    let fresh = {{ c: [], i: [] }}, timer = 0;
    const note = n => {{
      if (n.nodeType !== 1) return;
      if (n.id && !ids.has(n.id)) {{ ids.add(n.id); fresh.i.push(n.id); }}
      for (const c of n.classList || []) if (!classes.has(c)) {{ classes.add(c); fresh.c.push(c); }}
    }};
    const send = () => {{
      timer = 0; put();
      if (!fresh.c.length && !fresh.i.length) return;
      try {{ chrome.webview.postMessage({{ t: 'cosmetic', c: fresh.c, i: fresh.i }}); }} catch (e) {{}}
      fresh = {{ c: [], i: [] }};
    }};
    const scan = root => {{ note(root); for (const n of root.querySelectorAll ? root.querySelectorAll('[id],[class]') : []) note(n); }};
    const later = () => {{ if (!timer) timer = setTimeout(send, 150); }};
    new MutationObserver(list => {{
      for (const m of list) {{
        if (m.type === 'attributes') note(m.target);
        else for (const n of m.addedNodes) if (n.nodeType === 1) scan(n);
      }}
      later();
    }}).observe(document, {{ subtree: true, childList: true, attributes: true, attributeFilter: ['id', 'class'] }});
    if (document.documentElement) scan(document.documentElement);
    later();
  }}
}} catch (e) {{}} }})();"#,
            hide = json(&hide),
            generic = !r.generichide,
        ))
    })
}

/// The generic hide rules of your own filters for class and id names a page
/// reported, as the call that adds them to its sheet; None for none.
pub fn custom_class_ids(page_url: &str, classes: &[String], ids: &[String]) -> Option<String> {
    if !active_on(page_url) {
        return None;
    }
    SHIELD.with(|s| {
        let s = s.borrow();
        let c = s.custom.as_ref()?;
        let r = c.url_cosmetic_resources(page_url);
        let sel = c.hidden_class_id_selectors(classes, ids, &r.exceptions);
        (!sel.is_empty()).then(|| format!("window.__lullHide && window.__lullHide({})", json(&sel)))
    })
}

/// YouTube's hosts, where its scripts work: exact, as accounts.youtube.com
/// and the like have no player.
const YOUTUBE_HOSTS: &[&str] = &[
    "youtube.com", "www.youtube.com", "m.youtube.com", "music.youtube.com",
    "youtube-nocookie.com", "www.youtube-nocookie.com",
];

/// The requests YouTube's pages make only to test for a blocker, answered in
/// the page with an empty 200 (Search's standInPattern).
const YOUTUBE_TESTED: &str = r"/^https?:\/\/(?:googleads\.g\.doubleclick\.net\/pagead\/id|(?:[^\/]+\.)?youtube\.com(?:\/api\/stats\/ads|\/pagead\/|\/ptracking|\/api\/stats\/qoe\?.*adformat=))/";

/// The player params asked with, which YouTube answers with no ad schedule.
const YOUTUBE_ASK: &str = "oAEBogYBLg";

/// Sites that put up a wall when their ad test fails: their hosts, the
/// test requests answered in the page, and whether googletag and
/// adsbygoogle are left as the blocked scripts would have left them.
const AD_WALLS: &[(&[&str], &[&str], bool)] = &[
    (
        &["youmath.it"],
        &[
            "https://htlb.casalemedia.com/openrtb/pbjs",
            "https://fastlane.rubiconproject.com/a/api/fastlane.json",
            "https://eus.rubiconproject.com/usync.html",
        ],
        true,
    ),
    (&["chimica-online.it"], &[], true),
];

fn json<T: serde::Serialize + ?Sized>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".into())
}

/// The script every page and frame runs at its start, unless blocking is off
/// or paused for the tab's site: a style sheet hiding the ad slots, YouTube's
/// ad handling on YouTube, and the ad-wall answers on the sites listed. The
/// paused list is written into it, so it is rebuilt when that changes.
pub fn page_script() -> String {
    let (on, paused) = SHIELD.with(|s| {
        let s = s.borrow();
        (s.on, s.paused.clone())
    });
    if !on {
        return String::new();
    }
    let by_site: Vec<serde_json::Value> = BY_SITE.iter().map(|(sites, sel)| serde_json::json!([sites, sel])).collect();
    let youtube = include_str!("youtube.js")
        .replace("__HOSTS__", &json(YOUTUBE_HOSTS))
        .replace("__TESTED__", YOUTUBE_TESTED)
        .replace("__ASK__", &json(YOUTUBE_ASK));
    let walls: String = AD_WALLS
        .iter()
        .map(|(hosts, answered, google)| {
            include_str!("adwalls.js")
                .replace("__HOSTS__", &json(hosts))
                .replace("__ANSWERED__", &json(answered))
                .replace("__GOOGLE__", if *google { "true" } else { "false" })
        })
        .collect();
    format!(
        r#"(() => {{
  // The tab's own site, also from inside a frame of another.
  const top = (() => {{
    try {{ return window.top.location.hostname; }} catch (e) {{}}
    try {{ const a = location.ancestorOrigins; if (a && a.length) return new URL(a[a.length - 1]).hostname; }} catch (e) {{}}
    return location.hostname;
  }})().toLowerCase().replace(/\.$/, '');
  const covers = (site, h) => h === site || (site.includes('.') && h.endsWith('.' + site));
  if ({paused}.some(p => covers(p, top))) return;
  try {{
    const rules = [{slots}];
    for (const [sites, sel] of {by_site}) if (sites.some(s => covers(s, top))) rules.push(sel);
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(rules.map(r => r + ' {{ display: none !important; }}').join(' '));
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  }} catch (e) {{}}
  // The link under the last press, for telling a pop-under from a link
  // to another site (Search's PopupGestureRelay).
  try {{
    if (window === window.top) {{
      // Told at once: while a new window is being asked for, the page
      // can't be asked anything.
      addEventListener('pointerdown', e => {{
        let h = '';
        try {{
          const a = e.composedPath().find(n => n instanceof HTMLAnchorElement || n instanceof SVGAElement);
          h = !a ? '' : String(a.href && a.href.baseVal !== undefined ? a.href.baseVal : a.href);
        }} catch (_) {{}}
        if (h) try {{ chrome.webview.postMessage({{ t: 'pressed', h }}); }} catch (_) {{}}
      }}, true);
    }}
  }} catch (e) {{}}
{youtube}
{walls}
}})();"#,
        paused = json(&paused),
        slots = json(&SLOTS.join(", ")),
        by_site = serde_json::Value::Array(by_site),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn third_parties_blocked_first_parties_kept() {
        configure(true, &[]);
        let page = "https://www.example.com/article";
        assert!(blocks("https://securepubads.g.doubleclick.net/tag/js/gpt.js", page, "script"));
        assert!(blocks("https://www.google-analytics.com/analytics.js", page, "script"));
        assert!(!blocks("https://www.example.com/app.js", page, "script"));
        assert!(!blocks("https://cdn.jsdelivr.net/npm/x.js", page, "script"));
        // Google's own pages may load Google's analytics: first party.
        assert!(!blocks("https://www.googletagmanager.com/gtm.js", "https://www.googletagmanager.com/", "script"));
    }

    #[test]
    fn youtube_rules() {
        configure(true, &[]);
        let yt = "https://www.youtube.com/watch?v=x";
        assert!(blocks("https://www.youtube.com/api/stats/ads?ver=2", yt, "xmlhttprequest"));
        assert!(blocks("https://www.youtube.com/api/stats/qoe?event=x&adformat=15", yt, "xmlhttprequest"));
        assert!(!blocks("https://www.youtube.com/api/stats/qoe?event=x", yt, "xmlhttprequest"));
        assert!(blocks("https://imasdk.googleapis.com/js/sdkloader/ima3.js", yt, "script"));
        assert!(!blocks("https://imasdk.googleapis.com/js/sdkloader/ima3.js", "https://news.example/", "script"));
        assert!(!blocks("https://static.doubleclick.net/instream/ad_status.js", yt, "script"));
    }

    #[test]
    fn paused_sites_and_off() {
        configure(true, &["example.com".into()]);
        let tracker = "https://www.google-analytics.com/analytics.js";
        assert!(!blocks(tracker, "https://news.example.com/", "script"));
        assert!(blocks(tracker, "https://notexample.com/", "script"));
        configure(false, &[]);
        assert!(!blocks(tracker, "https://notexample.com/", "script"));
        configure(true, &[]);
    }

    #[test]
    fn page_script_is_valid_js() {
        configure(true, &["paused.example".into()]);
        let js = page_script();
        assert!(js.contains("paused.example") && js.contains("adPlacements") && js.contains("youmath.it"));
        assert!(!js.contains("__HOSTS__") && !js.contains("__TESTED__"));
        std::fs::write(std::env::temp_dir().join("lull-page-script.js"), &js).unwrap();
        configure(false, &[]);
        assert!(page_script().is_empty());
        configure(true, &[]);
    }

    #[test]
    fn pop_unders() {
        let page = "https://stream.example.com/watch/1";
        // An ad for another site, from a press on the video.
        assert!(pop_under("https://casino.example.net/x", page, Some(page), None, false));
        // A link to another site, pressed: its own new tab.
        assert!(!pop_under("https://docs.other.org/a", page, Some(page), Some("https://docs.other.org/a"), false));
        // Same site, a sized window (sign-in), or not a web page: left alone.
        assert!(!pop_under("https://cdn.example.com/a", page, Some(page), None, false));
        assert!(!pop_under("https://accounts.google.com/x", page, Some(page), None, true));
        assert!(!pop_under("about:blank", page, Some(page), None, false));
        assert_eq!(registrable("https://a.b.example.co.uk/x").as_deref(), Some("example.co.uk"));
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://User@WWW.Example.com.:8080/x?y").as_deref(), Some("www.example.com"));
        assert_eq!(host_of("about:blank"), None);
        assert!(covers("example.com", "a.example.com"));
        assert!(!covers("localhost", "a.localhost"));
    }
}
