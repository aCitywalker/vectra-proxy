use crate::platform::{current_platform_capabilities, PlatformCapabilities};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMeta {
    pub name: &'static str,
    pub version: &'static str,
    pub phase: &'static str,
    pub data_mode: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub license: &'static str,
}

#[tauri::command]
pub fn get_app_meta() -> AppMeta {
    AppMeta {
        name: "Vectra",
        version: env!("CARGO_PKG_VERSION"),
        phase: "Phase 4 · Windows 系统集成",
        data_mode: "live",
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        license: "MIT",
    }
}

#[tauri::command]
pub fn get_platform_capabilities() -> PlatformCapabilities {
    current_platform_capabilities()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_meta_reports_vectra_mit_and_live_mode() {
        let meta = get_app_meta();
        assert_eq!(meta.name, "Vectra");
        assert_eq!(meta.license, "MIT");
        assert_eq!(meta.data_mode, "live");
        assert!(!meta.name.to_lowercase().contains("mihomo"));
    }

    #[test]
    fn platform_capabilities_enable_windows_system_features_in_phase4() {
        let caps = get_platform_capabilities();
        assert_eq!(caps.platform, "windows");
        assert!(caps.supports_system_proxy);
        assert!(caps.supports_tray);
        assert!(caps.supports_autostart);
        assert!(caps.tun_ready);
    }
}
