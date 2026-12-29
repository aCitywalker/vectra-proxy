use crate::config::manager::ConfigManager;
use crate::core::sub_updater::{AutoUpdateStatusSnapshot, SubscriptionUpdateScheduler};
use crate::database::models::{AppSettings, BackupImportSummary};
use crate::utils::error::{AppError, AppResult};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

#[tauri::command]
pub fn get_settings(mgr: State<'_, Arc<ConfigManager>>) -> AppResult<AppSettings> {
    mgr.get_settings()
}

#[tauri::command]
pub fn update_settings(
    mgr: State<'_, Arc<ConfigManager>>,
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
    settings: AppSettings,
) -> AppResult<AppSettings> {
    let saved = mgr.update_settings(settings)?;
    scheduler.notify_settings_changed();
    Ok(saved)
}

#[tauri::command]
pub fn reset_settings(
    mgr: State<'_, Arc<ConfigManager>>,
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
) -> AppResult<AppSettings> {
    let defaults = mgr.reset_settings()?;
    scheduler.notify_settings_changed();
    Ok(defaults)
}

#[tauri::command]
pub fn get_auto_update_status(
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
) -> AutoUpdateStatusSnapshot {
    scheduler.get_status()
}

#[tauri::command]
pub fn export_settings_file(
    mgr: State<'_, Arc<ConfigManager>>,
    dest_path: String,
) -> AppResult<()> {
    mgr.export_settings_to_file(&PathBuf::from(dest_path))
}

#[tauri::command]
pub fn import_settings_file(
    mgr: State<'_, Arc<ConfigManager>>,
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
    src_path: String,
) -> AppResult<AppSettings> {
    let saved = mgr.import_settings_from_file(&PathBuf::from(src_path))?;
    scheduler.notify_settings_changed();
    Ok(saved)
}

#[tauri::command]
pub fn export_full_backup_file(
    mgr: State<'_, Arc<ConfigManager>>,
    dest_path: String,
) -> AppResult<usize> {
    mgr.export_full_backup_to_file(&PathBuf::from(dest_path))
}

#[tauri::command]
pub fn import_full_backup_file(
    mgr: State<'_, Arc<ConfigManager>>,
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
    src_path: String,
) -> AppResult<BackupImportSummary> {
    let summary = mgr.import_full_backup_from_file(&PathBuf::from(src_path))?;
    scheduler.notify_settings_changed();
    Ok(summary)
}

#[tauri::command]
pub fn get_data_dir(mgr: State<'_, Arc<ConfigManager>>) -> String {
    mgr.data_paths().root.to_string_lossy().to_string()
}

#[tauri::command]
pub fn open_data_dir(app: AppHandle, mgr: State<'_, Arc<ConfigManager>>) -> AppResult<()> {
    let dir = mgr.data_paths().root.to_string_lossy().to_string();
    app.opener()
        .open_path(dir, None::<&str>)
        .map_err(|e| AppError::with_detail("OPEN_DIR_FAILED", "无法打开本地数据目录", e.to_string()))
}
