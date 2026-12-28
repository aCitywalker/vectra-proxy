pub mod dpapi;
pub mod process_guard;

use super::PlatformCapabilities;

/// Windows-specific platform capabilities.
/// Note: TUN mode remains `tun_ready = false` until fully verified in Phase 4.
pub fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        platform: "windows",
        supports_system_proxy: true,
        supports_tray: true,
        supports_autostart: true,
        supports_tun: true,
        tun_ready: false,
    }
}
