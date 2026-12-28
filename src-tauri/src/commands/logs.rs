use crate::config::manager::ConfigManager;
use crate::database::models::OperationLogEntry;
use crate::utils::error::AppResult;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn list_operation_logs(mgr: State<'_, Arc<ConfigManager>>) -> AppResult<Vec<OperationLogEntry>> {
    mgr.list_logs()
}

#[tauri::command]
pub fn clear_operation_logs(mgr: State<'_, Arc<ConfigManager>>) -> AppResult<()> {
    mgr.clear_logs()
}
