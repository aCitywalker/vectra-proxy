use crate::config::manager::ConfigManager;
use crate::utils::error::AppResult;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn get_proxy_selections(
    mgr: State<'_, Arc<ConfigManager>>,
    profile_id: String,
) -> AppResult<HashMap<String, String>> {
    mgr.get_proxy_selections(&profile_id)
}

#[tauri::command]
pub fn save_proxy_selection(
    mgr: State<'_, Arc<ConfigManager>>,
    profile_id: String,
    group_name: String,
    selected_node: String,
) -> AppResult<()> {
    mgr.save_proxy_selection(&profile_id, &group_name, &selected_node)
}
