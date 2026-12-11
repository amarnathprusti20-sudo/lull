//! Your own filters and filter list subscriptions (Search's CustomFilters,
//! MIT, see LICENSE-Search): rules in uBlock Origin or Adblock Plus syntax,
//! typed in Settings or fetched from HTTPS lists once a day. They are built
//! into an engine of their own, off the window's thread, so a big list never
//! holds the window up; exceptions in them apply to them only.

use adblock::{
    lists::{FilterSet, ParseOptions},
    Engine,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Networking::WinHttp::*,
        UI::WindowsAndMessaging::{PostMessageW, WM_APP},
    },
};

/// Posted to the window when a build or an update has finished.
pub const WM_FILTERS: u32 = WM_APP + 7;
const DAY: u64 = 24 * 60 * 60;
const SIZE_LIMIT: usize = 50_000_000;

/// What Settings shows about the filters.
#[derive(Clone, Default, serde::Serialize)]
pub struct Status {
    pub rules: usize,
    pub skipped: usize,
    pub refreshing: bool,
    pub compiling: bool,
    pub trouble: Option<String>,
    /// Per list: when its copy was last fetched (seconds since 1970), and
    /// what went wrong the last time, if anything.
    pub lists: HashMap<String, (Option<u64>, Option<String>)>,
}

/// A finished build, waiting for the window's thread.
struct Built {
    revision: u64,
    /// Some: the engine to use (None: no custom filters). None: keep the one in place.
    engine: Option<Option<Engine>>,
    status: Status,
}

static DONE: Mutex<Vec<Built>> = Mutex::new(Vec::new());
static REVISION: Mutex<u64> = Mutex::new(0);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn dir() -> PathBuf {
    crate::store::file("Filters")
}

/// FNV-1a: a stable name for a list's cached copy.
fn hash(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn cache_file(list: &str) -> PathBuf {
    dir().join(format!("{}.txt", hash(list)))
}

fn attempts_file() -> PathBuf {
    dir().join("attempts.json")
}

fn attempts() -> HashMap<String, u64> {
    crate::store::read_json(&attempts_file()).unwrap_or_default()
}

fn modified(list: &str) -> Option<u64> {
    let t = std::fs::metadata(cache_file(list)).ok()?.modified().ok()?;
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// A subscription address as kept: https only, no user or password, no
/// fragment, the host lowercased. None for anything else.
pub fn subscription_url(text: &str) -> Option<String> {
    let v = text.trim();
    let rest = v.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &v[8..])?;
    let rest = rest.split('#').next().unwrap_or("");
    let (host, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() || host.contains('@') || host.contains(char::is_whitespace) || path.contains(char::is_whitespace) {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix(":443").unwrap_or(&host);
    let path = if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    Some(format!("https://{host}{path}"))
}

/// What a build reads: your own filters and each list's cached copy.
pub struct Inputs {
    pub on: bool,
    pub mine: String,
    pub lists: Vec<String>,
}

/// Start again from `inputs`: build from what is on this PC at once, then
/// fetch the lists that are due (or all of them, with `force`) and build
/// again if any changed. An older run still going is left to finish
/// unheard.
pub fn start(inputs: Inputs, force: bool, hwnd: HWND) {
    let revision = {
        let mut r = REVISION.lock().unwrap();
        *r += 1;
        *r
    };
    if !inputs.on {
        finish(hwnd, Built { revision, engine: Some(None), status: Status::default() });
        return;
    }
    let hwnd = hwnd.0 as isize;
    std::thread::spawn(move || {
        let hwnd = HWND(hwnd as *mut _);
        let current = || *REVISION.lock().unwrap() == revision;
        let mut status = status_of(&inputs.lists, &HashMap::new());
        status.compiling = true;
        let due: Vec<String> = {
            let tried = attempts();
            let cutoff = now().saturating_sub(DAY);
            inputs
                .lists
                .iter()
                .filter(|l| force || tried.get(*l).copied().unwrap_or(0) <= cutoff || !cache_file(l).exists())
                .cloned()
                .collect()
        };
        status.refreshing = !due.is_empty();
        let built = build(&inputs);
        status.rules = built.1;
        status.skipped = built.2;
        status.compiling = false;
        finish(hwnd, Built { revision, engine: Some(Some(built.0)), status: status.clone() });
        if due.is_empty() || !current() {
            return;
        }
        let mut troubles = HashMap::new();
        let mut changed = false;
        for list in &due {
            if !current() {
                return;
            }
            let mut tried = attempts();
            tried.insert(list.clone(), now());
            let _ = std::fs::create_dir_all(dir());
            crate::store::write_json(&attempts_file(), &tried);
            match fetch(list).and_then(|b| {
                if std::str::from_utf8(&b).is_err() {
                    return Err("The list isn't text".to_string());
                }
                crate::store::write_atomic(&cache_file(list), &b).map_err(|e| e.to_string())
            }) {
                Ok(()) => {
                    dlog!("filters: fetched {list}");
                    changed = true
                }
                Err(e) => {
                    dlog!("filters: {list}: {e}");
                    troubles.insert(list.clone(), e);
                }
            }
        }
        if !current() {
            return;
        }
        let mut status = status_of(&inputs.lists, &troubles);
        if changed {
            let (engine, rules, skipped) = build(&inputs);
            status.rules = rules;
            status.skipped = skipped;
            finish(hwnd, Built { revision, engine: Some(Some(engine)), status });
        } else {
            status.rules = built.1;
            status.skipped = built.2;
            // Nothing new: the engine already in place stays.
            finish(hwnd, Built { revision, engine: None, status });
        }
    });
}

fn status_of(lists: &[String], troubles: &HashMap<String, String>) -> Status {
    Status {
        lists: lists.iter().map(|l| (l.clone(), (modified(l), troubles.get(l).cloned()))).collect(),
        ..Status::default()
    }
}

/// Your filters and the lists' copies, made into one engine: the engine,
/// the rules it took and the lines it couldn't read.
fn build(inputs: &Inputs) -> (Engine, usize, usize) {
    let started = std::time::Instant::now();
    let built = build_now(inputs);
    dlog!("filters built: {} rules, {} skipped, {} ms", built.1, built.2, started.elapsed().as_millis());
    built
}

fn build_now(inputs: &Inputs) -> (Engine, usize, usize) {
    let mut text = inputs.mine.clone();
    for list in &inputs.lists {
        if let Ok(b) = std::fs::read(cache_file(list)) {
            text.push('\n');
            text.push_str(&String::from_utf8_lossy(&b));
        }
    }
    let (mut rules, mut skipped) = (0, 0);
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('!') || l.starts_with('[') || (l.starts_with('#') && !l.starts_with("##") && !l.starts_with("#@#")) {
            continue;
        }
        match adblock::lists::parse_filter(l, false, ParseOptions::default()) {
            Ok(_) => rules += 1,
            Err(_) => skipped += 1,
        }
    }
    let mut set = FilterSet::new(false);
    set.add_filter_list(text, ParseOptions::default());
    (Engine::new_with_filter_set(set), rules, skipped)
}

fn finish(hwnd: HWND, built: Built) {
    DONE.lock().unwrap().push(built);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_FILTERS, WPARAM(0), LPARAM(0));
    }
}

/// On the window's thread, after WM_FILTERS: the newest build for the
/// current settings, as (Some(engine) to put in place, or None to keep the
/// one there; and the status), if one has come.
pub fn take() -> Option<(Option<Option<Engine>>, Status)> {
    let revision = *REVISION.lock().unwrap();
    let mut done = DONE.lock().unwrap();
    let mut out: Option<(Option<Option<Engine>>, Status)> = None;
    for b in done.drain(..).filter(|b| b.revision == revision) {
        // "Keep" after a new engine still puts that new engine in place.
        let engine = match b.engine {
            Some(e) => Some(e),
            None => out.take().and_then(|(e, _)| e),
        };
        out = Some((engine, b.status));
    }
    out
}

/// Whether any list is due for its daily fetch.
pub fn due(lists: &[String]) -> bool {
    let tried = attempts();
    let cutoff = now().saturating_sub(DAY);
    lists.iter().any(|l| tried.get(l).copied().unwrap_or(0) <= cutoff)
}

/// Forget a list's copy and when it was fetched.
pub fn forget(list: &str) {
    let _ = std::fs::remove_file(cache_file(list));
    let mut tried = attempts();
    if tried.remove(list).is_some() {
        crate::store::write_json(&attempts_file(), &tried);
    }
}

/// Fetch an https address with Windows' own WinHTTP (redirects followed,
/// gzip undone), up to SIZE_LIMIT bytes.
pub(crate) fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let rest = &url["https://".len()..];
    let (host_port, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h, p.parse::<u16>().unwrap()),
        _ => (host_port, 443),
    };
    unsafe {
        let session = WinHttpOpen(
            &HSTRING::from("Lull"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("Couldn't start a download".into());
        }
        let close = |h: *mut core::ffi::c_void| {
            let _ = WinHttpCloseHandle(h);
        };
        let decompress: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
        let _ = WinHttpSetOption(Some(session), WINHTTP_OPTION_DECOMPRESSION, Some(&decompress.to_ne_bytes()));
        let _ = WinHttpSetTimeouts(session, 10_000, 15_000, 30_000, 60_000);
        let connect = WinHttpConnect(session, &HSTRING::from(host), port, 0);
        if connect.is_null() {
            close(session);
            return Err("Couldn't reach the server".into());
        }
        let request = WinHttpOpenRequest(
            connect,
            &HSTRING::from("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        let result = (|| {
            if request.is_null() {
                return Err("Couldn't ask the server".to_string());
            }
            WinHttpSendRequest(request, None, None, 0, 0, 0).map_err(|_| "The server couldn't be reached".to_string())?;
            WinHttpReceiveResponse(request, std::ptr::null_mut()).map_err(|_| "The server didn't answer".to_string())?;
            let mut code: u32 = 0;
            let mut size = 4u32;
            let _ = WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut code as *mut u32 as *mut _),
                &mut size,
                std::ptr::null_mut(),
            );
            if code != 200 {
                return Err(format!("The server answered {code}"));
            }
            let mut body = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                WinHttpReadData(request, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read)
                    .map_err(|_| "The download stopped".to_string())?;
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..read as usize]);
                if body.len() > SIZE_LIMIT {
                    return Err("The list is too large".to_string());
                }
            }
            Ok(body)
        })();
        if !request.is_null() {
            close(request);
        }
        close(connect);
        close(session);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_addresses() {
        assert_eq!(subscription_url(" https://EasyList.to/easylist/easylist.txt#x ").as_deref(), Some("https://easylist.to/easylist/easylist.txt"));
        assert_eq!(subscription_url("https://example.com").as_deref(), Some("https://example.com/"));
        assert_eq!(subscription_url("https://example.com:443/a").as_deref(), Some("https://example.com/a"));
        assert_eq!(subscription_url("http://example.com/a"), None);
        assert_eq!(subscription_url("https://user@example.com/a"), None);
        assert_eq!(subscription_url("https:///a"), None);
    }
}
