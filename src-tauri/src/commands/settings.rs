use crate::config::manager::ConfigManager;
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
    settings: AppSettings,
) -> AppResult<AppSettings> {
    mgr.update_settings(settings)
}

#[tauri::command]
pub fn reset_settings(mgr: State<'_, Arc<ConfigManager>>) -> AppResult<AppSettings> {
    mgr.reset_settings()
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
    src_path: String,
) -> AppResult<AppSettings> {
    mgr.import_settings_from_file(&PathBuf::from(src_path))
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
    src_path: String,
) -> AppResult<BackupImportSummary> {
    mgr.import_full_backup_from_file(&PathBuf::from(src_path))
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
