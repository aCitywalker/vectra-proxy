use crate::platform::SecretStore;
use crate::utils::error::{AppError, AppResult};
use std::ptr;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

/// Protects sensitive subscription URLs and local credentials using Windows DPAPI (Current User scope).
/// Only the logged-in Windows user account on this machine can decrypt stored blobs.
pub struct WindowsDpapiSecretStore;

impl SecretStore for WindowsDpapiSecretStore {
    fn encrypt(&self, plaintext: &[u8]) -> AppResult<Vec<u8>> {
        if plaintext.is_empty() {
            return Ok(Vec::new());
        }

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len() as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        // Scope defaults to Current User when CRYPTPROTECT_LOCAL_MACHINE is omitted.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };

        if ok == 0 || out_blob.pbData.is_null() {
            return Err(AppError::new(
                "SECRET_ENCRYPT_FAILED",
                "使用 Windows DPAPI 加密敏感配置失败",
            ));
        }

        let encrypted = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pbData as *mut _);
            vec
        };

        Ok(encrypted)
    }

    fn decrypt(&self, ciphertext: &[u8]) -> AppResult<Vec<u8>> {
        if ciphertext.is_empty() {
            return Ok(Vec::new());
        }

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len() as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };

        if ok == 0 || out_blob.pbData.is_null() {
            return Err(AppError::new(
                "SECRET_DECRYPT_FAILED",
                "使用 Windows DPAPI 解密敏感配置失败，请确认当前 Windows 用户账户未变更",
            ));
        }

        let decrypted = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pbData as *mut _);
            vec
        };

        Ok(decrypted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_encrypts_and_decrypts_subscription_url() {
        let store = WindowsDpapiSecretStore;
        let secret_url = b"https://sub.example.com/link?token=very-sensitive-token-123";

        let encrypted = store.encrypt(secret_url).expect("DPAPI encrypt should succeed");
        assert_ne!(encrypted.as_slice(), secret_url);
        // Plaintext token must not appear in encrypted bytes
        assert!(
            !String::from_utf8_lossy(&encrypted).contains("very-sensitive-token-123"),
            "DPAPI ciphertext must not leak plaintext"
        );

        let decrypted = store.decrypt(&encrypted).expect("DPAPI decrypt should succeed");
        assert_eq!(decrypted.as_slice(), secret_url);
    }
}
