use crate::config::manager::{BatchUpdateSummary, ConfigManager};
use crate::database::models::{ProfileDto, ProfileNodesPreview};
use crate::utils::error::AppResult;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn list_profiles(mgr: State<'_, Arc<ConfigManager>>) -> AppResult<Vec<ProfileDto>> {
    mgr.list_profiles()
}

#[tauri::command]
pub async fn add_remote_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    name: String,
    url: String,
) -> AppResult<ProfileDto> {
    mgr.add_remote_profile(&name, &url).await
}

#[tauri::command]
pub fn import_local_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    name: String,
    file_path: String,
) -> AppResult<ProfileDto> {
    mgr.import_local_profile(&name, &PathBuf::from(file_path))
}

#[tauri::command]
pub fn edit_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    id: String,
    name: String,
    new_url: Option<String>,
) -> AppResult<ProfileDto> {
    mgr.edit_profile(&id, &name, new_url.as_deref())
}

#[tauri::command]
pub async fn update_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    id: String,
) -> AppResult<ProfileDto> {
    mgr.update_profile(&id).await
}

#[tauri::command]
pub async fn update_all_profiles(
    mgr: State<'_, Arc<ConfigManager>>,
) -> AppResult<BatchUpdateSummary> {
    mgr.update_all_profiles().await
}

#[tauri::command]
pub fn set_active_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    id: String,
) -> AppResult<Vec<ProfileDto>> {
    mgr.set_active_profile(&id)
}

#[tauri::command]
pub fn delete_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    id: String,
) -> AppResult<Vec<ProfileDto>> {
    mgr.delete_profile(&id)
}

#[tauri::command]
pub fn get_profile_nodes_preview(
    mgr: State<'_, Arc<ConfigManager>>,
    id: String,
) -> AppResult<ProfileNodesPreview> {
    mgr.get_profile_nodes_preview(&id)
}
