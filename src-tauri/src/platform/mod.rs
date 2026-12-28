use crate::utils::error::AppResult;
use serde::Serialize;

#[cfg(target_os = "windows")]
pub mod windows;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilities {
    pub platform: &'static str,
    pub supports_system_proxy: bool,
    pub supports_tray: bool,
    pub supports_autostart: bool,
    pub supports_tun: bool,
    pub tun_ready: bool,
}

/// Platform-agnostic abstraction for protecting local secrets at rest.
/// Windows uses DPAPI (Scope::User); future Android can plug in Android Keystore.
pub trait SecretStore: Send + Sync {
    fn encrypt(&self, plaintext: &[u8]) -> AppResult<Vec<u8>>;
    fn decrypt(&self, ciphertext: &[u8]) -> AppResult<Vec<u8>>;
}

pub fn create_default_secret_store() -> Box<dyn SecretStore> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::dpapi::WindowsDpapiSecretStore)
    }
    #[cfg(not(target_os = "windows"))]
    {
        compile_error!("A platform SecretStore implementation is required for non-Windows targets")
    }
}

pub fn current_platform_capabilities() -> PlatformCapabilities {
    #[cfg(target_os = "windows")]
    {
        windows::capabilities()
    }
    #[cfg(not(target_os = "windows"))]
    {
        PlatformCapabilities {
            platform: std::env::consts::OS,
            supports_system_proxy: false,
            supports_tray: false,
            supports_autostart: false,
            supports_tun: false,
            tun_ready: false,
        }
    }
}
