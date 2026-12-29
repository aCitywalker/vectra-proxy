use crate::config::manager::{BatchUpdateSummary, ConfigManager};
use crate::core::proxy_core::ProxyCore;
use crate::core::sub_updater::SubscriptionUpdateScheduler;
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
    core: State<'_, Arc<ProxyCore>>,
    name: String,
    url: String,
) -> AppResult<ProfileDto> {
    let dto = mgr.add_remote_profile(&name, &url).await?;
    if dto.node_count > 0 {
        let _ = core.schedule_auto_delay_test(&dto.id);
    }
    Ok(dto)
}

#[tauri::command]
pub async fn import_local_profile(
    mgr: State<'_, Arc<ConfigManager>>,
    core: State<'_, Arc<ProxyCore>>,
    name: String,
    file_path: String,
) -> AppResult<ProfileDto> {
    let dto = mgr.import_local_profile(&name, &PathBuf::from(file_path))?;
    if dto.node_count > 0 {
        let _ = core.schedule_auto_delay_test(&dto.id);
    }
    Ok(dto)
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
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
    id: String,
) -> AppResult<ProfileDto> {
    scheduler.update_single_profile(&id, "manual").await
}

#[tauri::command]
pub async fn update_all_profiles(
    scheduler: State<'_, Arc<SubscriptionUpdateScheduler>>,
) -> AppResult<BatchUpdateSummary> {
    scheduler.update_all_remote_profiles("manual").await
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
    core: State<'_, Arc<ProxyCore>>,
    id: String,
) -> AppResult<Vec<ProfileDto>> {
    core.remove_profile_delay_state(&id);
    mgr.delete_profile(&id)
}

#[tauri::command]
pub fn get_profile_nodes_preview(
    mgr: State<'_, Arc<ConfigManager>>,
    id: String,
) -> AppResult<ProfileNodesPreview> {
    mgr.get_profile_nodes_preview(&id)
}
