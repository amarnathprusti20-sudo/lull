//! Updates, after Search's Updater.swift (MIT, see LICENSE-Search): the
//! newest release is looked for at launch and every hour, downloaded
//! quietly, checked, and swapped in; the new version runs the next time
//! Lull opens. Nothing restarts by itself.
//!
//! Releases are GitHub Releases of this repo. Each carries lull-x64.zip
//! (lull.exe inside) and lull-x64.zip.sig, an ECDSA P-256 signature of the
//! zip by the key whose public half is assets/update-key.pub. A zip whose
//! signature doesn't check is never opened. Windows lets a running exe be
//! renamed, not overwritten: the running one becomes lull.exe.old (removed
//! at the next start) and the new one takes its name.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;

pub const REPO: &str = "amarnathprusti20-sudo/lull";
pub const ASSET: &str = "lull-x64.zip";
/// The public key, x then y, as hex; empty: updates are off in this build.
const KEY_HEX: &str = include_str!("../assets/update-key.pub");

pub const WM_UPDATE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 12;

#[derive(Clone, Debug, Serialize, Default)]
pub struct Status {
    /// idle, checking, current, ready, failed or off.
    pub state: String,
    pub detail: String,
    /// The version waiting for the next start.
    pub ready: Option<String>,
    pub checked: f64,
}

pub static STATUS: Mutex<Option<Status>> = Mutex::new(None);

pub fn status() -> Status {
    STATUS.lock().unwrap().clone().unwrap_or_else(|| match why_off() {
        Some(why) => Status { state: "off".into(), detail: why, ..Default::default() },
        None => Status { state: "idle".into(), ..Default::default() },
    })
}

fn set(s: Status) {
    *STATUS.lock().unwrap() = Some(s);
}

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn key() -> Option<Vec<u8>> {
    let hex = KEY_HEX.trim();
    if hex.len() != 128 {
        return None;
    }
    (0..64).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect()
}

fn exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// Why this copy can't update itself, if it can't.
pub fn why_off() -> Option<String> {
    if cfg!(debug_assertions) {
        return Some("A development build doesn't update itself".into());
    }
    if key().is_none() {
        return Some("This build has no update key".into());
    }
    let exe = exe()?;
    let path = exe.to_string_lossy().to_ascii_lowercase();
    if path.contains("\\target\\") {
        return Some("Run from where it was built: updates come to installed copies".into());
    }
    let dir = exe.parent()?;
    let probe = dir.join(".lull-write-test");
    if std::fs::write(&probe, b"").is_err() {
        return Some("Lull's folder can't be written to: reinstall it for your account only".into());
    }
    let _ = std::fs::remove_file(probe);
    None
}

/// At start: what an earlier swap left is removed.
pub fn settle() {
    if let Some(exe) = exe() {
        let _ = std::fs::remove_file(exe.with_extension("exe.old"));
        let _ = std::fs::remove_file(exe.with_extension("exe.new"));
    }
}

/// "v1.2.3" or "1.2.3" as numbers, to compare.
pub fn parse(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let mut p = v.split(['.', '-', '+']).map(|x| x.parse::<u32>().ok());
    Some((p.next()??, p.next().flatten().unwrap_or(0), p.next().flatten().unwrap_or(0)))
}

/// Looks for a newer release and, if there is one, gets it ready; on a
/// thread. The window hears of it through WM_UPDATE.
pub fn check(hwnd: isize) {
    if let Some(why) = why_off() {
        set(Status { state: "off".into(), detail: why, ..Default::default() });
        return;
    }
    {
        let mut s = STATUS.lock().unwrap();
        if s.as_ref().is_some_and(|s| s.state == "checking" || s.state == "ready") {
            return;
        }
        *s = Some(Status { state: "checking".into(), ..Default::default() });
    }
    std::thread::spawn(move || {
        let result = run();
        let now = crate::sync::now();
        set(match result {
            Ok(None) => Status { state: "current".into(), detail: format!("Lull {} is the newest", version()), ready: None, checked: now },
            Ok(Some(v)) => Status { state: "ready".into(), detail: format!("Lull {v} starts the next time Lull opens"), ready: Some(v), checked: now },
            Err(why) => Status { state: "failed".into(), detail: why, ready: None, checked: now },
        });
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(windows::Win32::Foundation::HWND(hwnd as *mut _)),
                WM_UPDATE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    });
}

fn run() -> Result<Option<String>, String> {
    let fetch = crate::shield::custom::fetch;
    let answer = fetch(&format!("https://api.github.com/repos/{REPO}/releases/latest")).map_err(|e| format!("Couldn't check for updates ({e})"))?;
    let v: serde_json::Value = serde_json::from_slice(&answer).map_err(|_| "GitHub's answer didn't read".to_string())?;
    let tag = v["tag_name"].as_str().ok_or("No release found")?;
    let (Some(theirs), Some(mine)) = (parse(tag), parse(version())) else { return Err("A version didn't read".into()) };
    if theirs <= mine {
        return Ok(None);
    }
    let asset = |name: &str| -> Option<String> {
        v["assets"].as_array()?.iter().find(|a| a["name"] == name).and_then(|a| a["browser_download_url"].as_str()).map(str::to_string)
    };
    let zip_url = asset(ASSET).ok_or("The release has no Windows download")?;
    let sig_url = asset(&format!("{ASSET}.sig")).ok_or("The release isn't signed")?;
    if !zip_url.starts_with("https://") || !sig_url.starts_with("https://") {
        return Err("The download isn't on a secure address".into());
    }
    let zip = fetch(&zip_url).map_err(|e| format!("The download stopped ({e})"))?;
    let sig = fetch(&sig_url).map_err(|e| format!("The signature didn't download ({e})"))?;
    let sig = decode_sig(&sig).ok_or("The signature didn't read")?;
    let key = key().ok_or("No update key")?;
    if !crate::crypt::ecdsa_p256_verify(&key, &zip, &sig) {
        return Err("The download's signature doesn't match: it was not installed".into());
    }
    let exe_bytes = {
        use std::io::Read;
        let mut a = zip::ZipArchive::new(std::io::Cursor::new(&zip)).map_err(|_| "The download didn't open".to_string())?;
        let mut f = a.by_name("lull.exe").map_err(|_| "The download has no lull.exe".to_string())?;
        let mut b = Vec::new();
        f.read_to_end(&mut b).map_err(|_| "The download didn't open".to_string())?;
        b
    };
    if exe_bytes.len() < 100_000 || &exe_bytes[..2] != b"MZ" {
        return Err("The download isn't a program".into());
    }
    let exe = exe().ok_or("Lull's own place is unknown")?;
    let new = exe.with_extension("exe.new");
    let old = exe.with_extension("exe.old");
    std::fs::write(&new, &exe_bytes).map_err(|e| format!("Couldn't save the update ({e})"))?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("Couldn't make room for the update ({e})"))?;
    if let Err(e) = std::fs::rename(&new, &exe) {
        // Put the running one back where it was.
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("Couldn't put the update in place ({e})"));
    }
    Ok(Some(tag.trim_start_matches(['v', 'V']).to_string()))
}

/// The .sig file: 64 raw bytes, or the same as hex or base64 text.
fn decode_sig(b: &[u8]) -> Option<Vec<u8>> {
    if b.len() == 64 {
        return Some(b.to_vec());
    }
    let t = std::str::from_utf8(b).ok()?.trim();
    if t.len() == 128 && t.chars().all(|c| c.is_ascii_hexdigit()) {
        return (0..64).map(|i| u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).ok()).collect();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With LULL_SIGNCHECK naming a file and its .sig beside it: that the
    /// built-in key accepts it.
    #[test]
    #[ignore]
    fn signed_file() {
        let path = std::env::var("LULL_SIGNCHECK").unwrap();
        let data = std::fs::read(&path).unwrap();
        let sig = decode_sig(&std::fs::read(format!("{path}.sig")).unwrap()).unwrap();
        assert!(crate::crypt::ecdsa_p256_verify(&key().unwrap(), &data, &sig));
        let mut bad = data.clone();
        bad[0] ^= 1;
        assert!(!crate::crypt::ecdsa_p256_verify(&key().unwrap(), &bad, &sig));
    }

    #[test]
    fn versions() {
        assert!(parse("v0.2.0").unwrap() > parse("0.1.9").unwrap());
        assert_eq!(parse("1.2"), Some((1, 2, 0)));
        assert_eq!(parse("x"), None);
        assert_eq!(decode_sig(&[7u8; 64]).unwrap().len(), 64);
        assert_eq!(decode_sig("ab".repeat(64).as_bytes()).unwrap()[0], 0xab);
    }
}
