//! Proving it is you before a saved password is shown or copied: Windows
//! Hello (face, fingerprint or PIN), as Search asks for Touch ID. Where
//! Windows Hello is not set up, the Windows sign-in alone protects them.

use std::sync::Mutex;

use windows::core::{factory, HSTRING};
use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_HELLO: u32 = WM_APP + 9;

/// Answers waiting for the window: (ticket, proved).
pub static ANSWERS: Mutex<Vec<(u64, bool)>> = Mutex::new(Vec::new());

/// The window-owned form of the call, its answer typed as the plain call's
/// (which a desktop app cannot use: it has no CoreWindow to show over).
fn for_window<T: windows::core::Interface>(_plain: fn(&HSTRING) -> windows::core::Result<T>, interop: &IUserConsentVerifierInterop, owner: HWND, why: &HSTRING) -> windows::core::Result<T> {
    unsafe { interop.RequestVerificationForWindowAsync::<T>(owner, why) }
}

/// Asks Windows Hello, over `owner`; the answer comes back to `main` (the
/// window whose procedure handles it) as WM_HELLO with `ticket` in ANSWERS.
pub fn ask(owner: HWND, main: HWND, why: &str, ticket: u64) {
    let hwnd = main.0 as isize;
    let done = move |ok: bool| {
        ANSWERS.lock().unwrap().push((ticket, ok));
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_HELLO, WPARAM(0), LPARAM(0));
        }
    };
    let available = UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.join());
    match available {
        Ok(UserConsentVerifierAvailability::Available) => {}
        // Not set up on this PC: nothing more to ask than the Windows sign-in.
        Ok(UserConsentVerifierAvailability::DeviceNotPresent) | Ok(UserConsentVerifierAvailability::NotConfiguredForUser) => return done(true),
        _ => return done(false),
    }
    let op = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
        .and_then(|interop| for_window(UserConsentVerifier::RequestVerificationAsync, &interop, owner, &HSTRING::from(why)));
    match op {
        Ok(op) => {
            std::thread::spawn(move || {
                let ok = matches!(op.join(), Ok(UserConsentVerificationResult::Verified));
                done(ok);
            });
        }
        Err(_) => done(false),
    }
}
