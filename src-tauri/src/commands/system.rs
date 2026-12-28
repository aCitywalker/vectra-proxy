use crate::config::manager::ConfigManager;
use crate::core::proxy_core::{ConnectionStateSnapshot, ProxyCore};
use crate::core::sysproxy_mgr::{RestoreOutcome, SystemProxyStatus};
use crate::utils::error::{AppError, AppResult};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

#[cfg(target_os = "windows")]
use crate::platform::windows::tun::TunEnvironmentInfo;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreProxyResponse {
    pub outcome: RestoreOutcome,
    pub status: SystemProxyStatus,
}

#[tauri::command]
pub fn get_system_proxy_status(core: State<'_, Arc<ProxyCore>>) -> AppResult<SystemProxyStatus> {
    core.get_system_proxy_status()
}

#[tauri::command]
pub async fn set_system_proxy_enabled(
    core: State<'_, Arc<ProxyCore>>,
    enabled: bool,
) -> AppResult<SystemProxyStatus> {
    core.set_system_proxy_enabled(enabled).await
}

#[tauri::command]
pub fn restore_system_proxy_manual(
    core: State<'_, Arc<ProxyCore>>,
) -> AppResult<RestoreProxyResponse> {
    let (outcome, status) = core.restore_system_proxy_manual()?;
    Ok(RestoreProxyResponse { outcome, status })
}

#[tauri::command]
pub fn get_autostart_enabled(app: AppHandle) -> AppResult<bool> {
    app.autolaunch().is_enabled().map_err(|e| {
        AppError::with_detail("AUTOSTART_QUERY_FAILED", "查询开机启动状态失败", e.to_string())
    })
}

#[tauri::command]
pub fn set_autostart_enabled(
    app: AppHandle,
    mgr: State<'_, Arc<ConfigManager>>,
    enabled: bool,
) -> AppResult<bool> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|e| {
            AppError::with_detail("AUTOSTART_ENABLE_FAILED", "开启 Windows 开机启动失败", e.to_string())
        })?;
    } else {
        manager.disable().map_err(|e| {
            AppError::with_detail("AUTOSTART_DISABLE_FAILED", "关闭 Windows 开机启动失败", e.to_string())
        })?;
    }

    let actual = manager.is_enabled().unwrap_or(enabled);
    let mut settings = mgr.get_settings()?;
    settings.autostart = actual;
    mgr.update_settings(settings)?;
    Ok(actual)
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub fn get_tun_environment(core: State<'_, Arc<ProxyCore>>) -> TunEnvironmentInfo {
    core.get_tun_environment()
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn install_wintun_driver(core: State<'_, Arc<ProxyCore>>) -> AppResult<TunEnvironmentInfo> {
    core.install_wintun().await
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn set_tun_mode_enabled(
    core: State<'_, Arc<ProxyCore>>,
    enabled: bool,
) -> AppResult<ConnectionStateSnapshot> {
    core.inner().set_tun_mode_enabled(enabled).await
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub fn relaunch_as_admin(app: AppHandle, core: State<'_, Arc<ProxyCore>>) -> AppResult<()> {
    // Gracefully release proxy & Mihomo before launching elevated instance
    core.shutdown_sync();
    core.request_admin_relaunch()?;
    app.exit(0);
    Ok(())
}
