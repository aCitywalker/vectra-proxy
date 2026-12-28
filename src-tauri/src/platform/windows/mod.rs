pub mod dpapi;
pub mod process_guard;
pub mod sysproxy;
pub mod tray;
pub mod tun;

use super::PlatformCapabilities;

/// Windows-specific platform capabilities.
/// Phase 4 enables full System Proxy management, System Tray, Autostart, and verified TUN mode.
pub fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        platform: "windows",
        supports_system_proxy: true,
        supports_tray: true,
        supports_autostart: true,
        supports_tun: true,
        tun_ready: true,
    }
}
