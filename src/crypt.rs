//! The arithmetic import needs to read other browsers' saved passwords,
//! with Windows' own cryptography (DPAPI and CNG); nothing kept or logged.

use windows::Win32::Foundation::HLOCAL;
use windows::Win32::Security::Cryptography::*;
use windows::core::{w, PCWSTR};

/// DPAPI: what the signed-in Windows account sealed.
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, None, None, None, 0, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = windows::Win32::Foundation::LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

fn provider(alg: PCWSTR, flags: BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS) -> Option<BCRYPT_ALG_HANDLE> {
    let mut h = BCRYPT_ALG_HANDLE::default();
    unsafe { BCryptOpenAlgorithmProvider(&mut h, alg, None, flags).ok().ok()? };
    Some(h)
}

struct Alg(BCRYPT_ALG_HANDLE);
impl Drop for Alg {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}
struct Key(BCRYPT_KEY_HANDLE);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyKey(self.0);
        }
    }
}

fn cipher(alg: PCWSTR, mode: PCWSTR, key: &[u8]) -> Option<(Alg, Key)> {
    let a = Alg(provider(alg, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))?);
    unsafe {
        let m: Vec<u16> = mode_bytes(mode);
        let bytes = std::slice::from_raw_parts(m.as_ptr() as *const u8, m.len() * 2);
        BCryptSetProperty(a.0.into(), BCRYPT_CHAINING_MODE, bytes, 0).ok().ok()?;
        let mut k = BCRYPT_KEY_HANDLE::default();
        BCryptGenerateSymmetricKey(a.0, &mut k, None, key, 0).ok().ok()?;
        Some((a, Key(k)))
    }
}

fn mode_bytes(mode: PCWSTR) -> Vec<u16> {
    unsafe { mode.as_wide().iter().copied().chain([0]).collect() }
}

/// AES-256-GCM: `sealed` is the ciphertext with its 16-byte tag at the end.
pub fn aes_gcm_open(key: &[u8], nonce: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 {
        return None;
    }
    let (ct, tag) = sealed.split_at(sealed.len() - 16);
    let (_a, k) = cipher(BCRYPT_AES_ALGORITHM, BCRYPT_CHAIN_MODE_GCM, key)?;
    let mut tag = tag.to_vec();
    let mut nonce = nonce.to_vec();
    let mut info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: 1,
        pbNonce: nonce.as_mut_ptr(),
        cbNonce: nonce.len() as u32,
        pbTag: tag.as_mut_ptr(),
        cbTag: tag.len() as u32,
        ..Default::default()
    };
    let mut out = vec![0u8; ct.len()];
    let mut n = 0u32;
    unsafe {
        BCryptDecrypt(k.0, Some(ct), Some(&mut info as *mut _ as *const _), None, Some(&mut out), &mut n, BCRYPT_FLAGS(0)).ok().ok()?;
    }
    out.truncate(n as usize);
    Some(out)
}

/// CBC with PKCS#7 padding taken off: AES (16-byte iv) or 3DES (8-byte iv).
pub fn cbc_open(triple_des: bool, key: &[u8], iv: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    let alg = if triple_des { BCRYPT_3DES_ALGORITHM } else { BCRYPT_AES_ALGORITHM };
    let (_a, k) = cipher(alg, BCRYPT_CHAIN_MODE_CBC, key)?;
    let mut iv = iv.to_vec();
    let mut out = vec![0u8; ct.len() + 16];
    let mut n = 0u32;
    unsafe {
        BCryptDecrypt(k.0, Some(ct), None, Some(&mut iv), Some(&mut out), &mut n, BCRYPT_BLOCK_PADDING).ok().ok()?;
    }
    out.truncate(n as usize);
    Some(out)
}

pub fn sha1(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 20];
    unsafe {
        let _ = BCryptHash(BCRYPT_SHA1_ALG_HANDLE, None, data, &mut out);
    }
    out
}

pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u64, len: usize) -> Option<Vec<u8>> {
    let a = Alg(provider(BCRYPT_SHA256_ALGORITHM, BCRYPT_ALG_HANDLE_HMAC_FLAG)?);
    let mut out = vec![0u8; len];
    unsafe { BCryptDeriveKeyPBKDF2(a.0, Some(password), Some(salt), rounds, &mut out, 0).ok().ok()? };
    Some(out)
}

pub fn sha256(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 32];
    unsafe {
        let _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out);
    }
    out
}

/// Whether `sig` (r and s, 32 bytes each) is the ECDSA P-256 signature of
/// `data`'s SHA-256 by the key whose public point is `xy` (x then y).
pub fn ecdsa_p256_verify(xy: &[u8], data: &[u8], sig: &[u8]) -> bool {
    if xy.len() != 64 || sig.len() != 64 {
        return false;
    }
    let mut blob = Vec::with_capacity(8 + 64);
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(xy);
    let hash = sha256(data);
    unsafe {
        let mut key = BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, &blob, 0).is_err() {
            return false;
        }
        let key = Key(key);
        BCryptVerifySignature(key.0, None, &hash, sig, BCRYPT_FLAGS(0)).is_ok()
    }
}

#[allow(dead_code)]
const _UNUSED: PCWSTR = w!("");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_answers() {
        // RFC 6070-style PBKDF2-HMAC-SHA256 vector.
        let k = pbkdf2_sha256(b"password", b"salt", 1, 32).unwrap();
        assert_eq!(k[..4], [0x12, 0x0f, 0xb6, 0xcf]);
        assert_eq!(sha1(b"abc")[..4], [0xa9, 0x99, 0x3e, 0x36]);
        // AES-256-GCM, NIST test case 13: zero key, zero iv, empty text.
        let tag = [0x53, 0x0f, 0x8a, 0xfb, 0xc7, 0x45, 0x36, 0xb9, 0xa9, 0x63, 0xb4, 0xf1, 0xc4, 0xcb, 0x73, 0x8b];
        assert_eq!(aes_gcm_open(&[0; 32], &[0; 12], &tag), Some(vec![]));
        assert_eq!(sha256(b"abc")[..4], [0xba, 0x78, 0x16, 0xbf]);
        // A key made here: its signature verifies, a changed byte doesn't.
        unsafe {
            let mut k = BCRYPT_KEY_HANDLE::default();
            BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut k, 256, 0).unwrap();
            BCryptFinalizeKeyPair(k, 0).unwrap();
            let mut blob = vec![0u8; 8 + 64];
            let mut n = 0u32;
            BCryptExportKey(k, None, BCRYPT_ECCPUBLIC_BLOB, Some(&mut blob), &mut n, 0).unwrap();
            let data = b"lull update";
            let hash = sha256(data);
            let mut sig = vec![0u8; 64];
            BCryptSignHash(k, None, &hash, Some(&mut sig), &mut n, BCRYPT_FLAGS(0)).unwrap();
            assert!(ecdsa_p256_verify(&blob[8..72], data, &sig));
            assert!(!ecdsa_p256_verify(&blob[8..72], b"lull updatf", &sig));
            let _ = BCryptDestroyKey(k);
        }
        let bad = [0u8; 16];
        assert_eq!(aes_gcm_open(&[0; 32], &[0; 12], &bad), None);
    }
}
