//! Passwords: Lull's own vault in Windows Credential Manager, after
//! Search's Vault.swift (MIT, see LICENSE-Search), which keeps them in the
//! macOS keychain under the app's own name. Each password is a generic
//! credential named `Lull/<site>/<account>`, protected by the Windows
//! account; nothing of it is written anywhere else, and nothing is logged.
//! A list holds sites and accounts only: a secret is read one at a time,
//! when it is filled or shown.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_ENUMERATE_FLAGS, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

const PREFIX: &str = "Lull/";

#[derive(Clone, Debug, serde::Serialize, PartialEq)]
pub struct Entry {
    /// scheme://host[:port]
    pub site: String,
    pub account: String,
    /// Unix seconds it was last written.
    pub written: u64,
}

/// The site a page's address keeps its passwords under: its origin.
pub fn site_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let host = host.strip_suffix(":443").filter(|_| scheme == "https").or_else(|| host.strip_suffix(":80").filter(|_| scheme == "http")).unwrap_or(&host);
    Some(format!("{scheme}://{host}"))
}

fn target(site: &str, account: &str) -> String {
    format!("{PREFIX}{site}/{account}")
}

fn filetime_secs(ft: FILETIME) -> u64 {
    let t = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    (t / 10_000_000).saturating_sub(11_644_473_600)
}

/// Every kept password's site and account, never the secret.
pub fn list() -> Vec<Entry> {
    let mut out = Vec::new();
    unsafe {
        let mut count = 0u32;
        let mut creds: *mut *mut CREDENTIALW = std::ptr::null_mut();
        let filter = HSTRING::from(format!("{PREFIX}*"));
        if CredEnumerateW(&filter, Some(CRED_ENUMERATE_FLAGS(0)), &mut count, &mut creds).is_err() {
            return out;
        }
        for i in 0..count as usize {
            let c = &**creds.add(i);
            // A password saved without a user name has no UserName at all:
            // reading through that empty pointer is what crashed Lull.
            let text = |p: windows::core::PWSTR| if p.is_null() { String::new() } else { p.to_string().unwrap_or_default() };
            let name = text(c.TargetName);
            let account = text(c.UserName);
            let Some(rest) = name.strip_prefix(PREFIX) else { continue };
            let site = rest.strip_suffix(&format!("/{account}")).unwrap_or(rest).to_string();
            out.push(Entry { site, account, written: filetime_secs(c.LastWritten) });
        }
        CredFree(creds as *const _);
    }
    out.sort_by(|a, b| a.site.cmp(&b.site).then(a.account.cmp(&b.account)));
    out
}

#[cfg(test)]
mod probe {
    /// LULL_CSV: a password export; says for each row whether the vault has
    /// it already (never a password). With LULL_APPLY=new, saves the new ones.
    #[test]
    #[ignore]
    fn csv_against_vault() {
        let path = std::env::var("LULL_CSV").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let apply = std::env::var("LULL_APPLY").unwrap_or_default();
        let (mut new, mut same, mut diff, mut saved) = (0, 0, 0, 0);
        for (site, user, pass) in crate::import::passwords_csv(&text) {
            let state = match super::get(&site, &user) {
                None => { new += 1; "new" }
                Some(p) if p == pass => { same += 1; "same" }
                Some(_) => { diff += 1; "different" }
            };
            if apply == "new" && state == "new" && super::save(&site, &user, &pass) {
                saved += 1;
            }
            println!("{site} | {state}");
        }
        println!("new {new}, same {same}, different {diff}, saved {saved}");
    }

    #[test]
    #[ignore]
    fn sites_like() {
        let want = std::env::var("LULL_SITE").unwrap_or_default();
        for e in super::list().into_iter().filter(|e| e.site.contains(&want)) {
            println!("{} | account {}", e.site, if e.account.is_empty() { "(none)" } else { "set" });
        }
    }

    /// Lists this PC's saved passwords (counts only): must not crash on
    /// ones without a user name.
    #[test]
    #[ignore]
    fn list_this_pc() {
        let all = super::list();
        println!("{} saved, {} without a user name", all.len(), all.iter().filter(|e| e.account.is_empty()).count());
    }
}

/// The accounts kept for a site.
pub fn accounts(site: &str) -> Vec<Entry> {
    list().into_iter().filter(|e| e.site == site).collect()
}

/// The password for one account at a site.
pub fn get(site: &str, account: &str) -> Option<String> {
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        let name = HSTRING::from(target(site, account));
        CredReadW(&name, CRED_TYPE_GENERIC, None, &mut p).ok()?;
        let c = &*p;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
        CredFree(p as *const _);
        String::from_utf8(bytes).ok()
    }
}

/// Keeps (or replaces) a password. False if Windows refused it (a password
/// over 2560 bytes, which no site asks for).
pub fn save(site: &str, account: &str, password: &str) -> bool {
    if password.is_empty() || password.len() > 2560 {
        return false;
    }
    let name: Vec<u16> = target(site, account).encode_utf16().chain([0]).collect();
    let user: Vec<u16> = account.encode_utf16().chain([0]).collect();
    let comment: Vec<u16> = "Saved by Lull".encode_utf16().chain([0]).collect();
    let mut blob = password.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr() as *mut _),
        Comment: PWSTR(comment.as_ptr() as *mut _),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_ptr() as *mut _),
        ..Default::default()
    };
    let ok = unsafe { CredWriteW(&cred, 0).is_ok() };
    blob.iter_mut().for_each(|b| *b = 0);
    ok
}

pub fn delete(site: &str, account: &str) -> bool {
    unsafe { CredDeleteW(PCWSTR(HSTRING::from(target(site, account)).as_ptr()), CRED_TYPE_GENERIC, None).is_ok() }
}

/// Sites the user said never to offer saving for.
pub fn never() -> Vec<String> {
    crate::store::read_json(&crate::store::file("passwords-never.json")).unwrap_or_default()
}

pub fn set_never(list: &[String]) {
    crate::store::write_json(&crate::store::file("passwords-never.json"), &list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites() {
        assert_eq!(site_of("https://Accounts.Example.com:443/login?x").as_deref(), Some("https://accounts.example.com"));
        assert_eq!(site_of("http://localhost:8765/a").as_deref(), Some("http://localhost:8765"));
        assert_eq!(site_of("file:///c:/x"), None);
    }

    #[test]
    fn round_trip() {
        let site = "https://lull-vault-test.invalid";
        assert!(save(site, "me@example.com", "s3cret-ü"));
        assert!(accounts(site).iter().any(|e| e.account == "me@example.com"));
        assert_eq!(get(site, "me@example.com").as_deref(), Some("s3cret-ü"));
        assert!(delete(site, "me@example.com"));
        assert!(get(site, "me@example.com").is_none());
    }
}
