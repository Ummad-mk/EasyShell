//! User-scoped Windows DPAPI encryption for sensitive local data on disk (e.g., EasyClip history).
//! Plain legacy files without the magic prefix load transparently so upgrades never lose history.

use std::io::{self, ErrorKind};

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

const MAGIC_HEADER: &[u8] = b"EASYSHELL_DPAPI_V1\0";

/// Encrypts `plain` using the current Windows user's DPAPI key.
/// Returns `plain` unchanged only if DPAPI fails unexpectedly.
pub fn protect(plain: &[u8]) -> Vec<u8> {
    if let Some(cipher) = run_dpapi(plain, true) {
        let mut out = Vec::with_capacity(MAGIC_HEADER.len() + cipher.len());
        out.extend_from_slice(MAGIC_HEADER);
        out.extend_from_slice(&cipher);
        out
    } else {
        plain.to_vec()
    }
}

/// Decrypts bytes sealed by [`protect`]. Unsealed legacy bytes pass through unchanged.
pub fn unprotect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    match bytes.strip_prefix(MAGIC_HEADER) {
        Some(cipher) => run_dpapi(cipher, false)
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "DPAPI decryption failed")),
        None => Ok(bytes.to_vec()),
    }
}

fn run_dpapi(input: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    let len = u32::try_from(input.len()).ok()?;
    let in_blob = CRYPT_INTEGER_BLOB { cbData: len, pbData: input.as_ptr() as *mut u8 };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        if encrypt {
            CryptProtectData(&in_blob, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out_blob)
        } else {
            CryptUnprotectData(&in_blob, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out_blob)
        }
    };
    if res.is_err() || out_blob.pbData.is_null() {
        return None;
    }
    let out = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let copy = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as _)));
        copy
    };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trips_and_passes_legacy_plaintext() {
        let secret = b"EasyClip secret history payload";
        let sealed = protect(secret);
        assert!(sealed.starts_with(MAGIC_HEADER));
        assert!(!sealed.windows(6).any(|w| w == b"secret"));
        assert_eq!(unprotect(&sealed).unwrap(), secret);
        assert_eq!(unprotect(b"{\"entries\":[]}").unwrap(), b"{\"entries\":[]}");
        let mut corrupted = sealed.clone();
        corrupted.truncate(corrupted.len().saturating_sub(6));
        assert!(unprotect(&corrupted).is_err());
    }
}
