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
