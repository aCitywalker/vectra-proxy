use crate::core::auto_selector::ProfileSelectionSnapshot;
use crate::core::delay_tester::ProfileDelayTaskSnapshot;
use crate::core::proxy_core::{
    ConnectionStateSnapshot, LiveConnectionsSnapshot, LiveProxyGroup, LiveRuleItem, ProxyCore,
    TrafficEventPayload,
};
use crate::proxy::api_client::DelayTestResult;
use crate::proxy::installer::CoreInstallInfo;
use crate::proxy::process::CoreLogLine;
use crate::utils::error::AppResult;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn get_core_install_info(core: State<'_, Arc<ProxyCore>>) -> CoreInstallInfo {
    core.get_core_install_info()
}

#[tauri::command]
pub async fn install_official_core(core: State<'_, Arc<ProxyCore>>) -> AppResult<CoreInstallInfo> {
    core.install_official_core().await
}

#[tauri::command]
pub async fn install_local_core(
    core: State<'_, Arc<ProxyCore>>,
    file_path: String,
) -> AppResult<CoreInstallInfo> {
    core.install_local_core(&PathBuf::from(file_path)).await
}

#[tauri::command]
pub fn check_active_config(core: State<'_, Arc<ProxyCore>>) -> AppResult<String> {
    core.check_active_config()
}

#[tauri::command]
pub async fn connect_proxy(core: State<'_, Arc<ProxyCore>>) -> AppResult<ConnectionStateSnapshot> {
    core.inner().connect().await
}

#[tauri::command]
pub async fn disconnect_proxy(
    core: State<'_, Arc<ProxyCore>>,
) -> AppResult<ConnectionStateSnapshot> {
    core.inner().disconnect().await
}

#[tauri::command]
pub async fn restart_proxy(core: State<'_, Arc<ProxyCore>>) -> AppResult<ConnectionStateSnapshot> {
    core.inner().restart().await
}

#[tauri::command]
pub fn get_connection_state(core: State<'_, Arc<ProxyCore>>) -> ConnectionStateSnapshot {
    core.get_state()
}

#[tauri::command]
pub fn get_traffic_snapshot(core: State<'_, Arc<ProxyCore>>) -> TrafficEventPayload {
    core.get_traffic_snapshot()
}

#[tauri::command]
pub async fn get_live_proxy_groups(
    core: State<'_, Arc<ProxyCore>>,
) -> AppResult<Vec<LiveProxyGroup>> {
    core.get_live_proxy_groups().await
}

#[tauri::command]
pub async fn select_live_proxy(
    core: State<'_, Arc<ProxyCore>>,
    group_name: String,
    node_name: String,
) -> AppResult<()> {
    core.select_live_proxy(&group_name, &node_name).await
}

#[tauri::command]
pub async fn test_live_node_delay(
    core: State<'_, Arc<ProxyCore>>,
    node_name: String,
    test_url: Option<String>,
    timeout_ms: Option<u32>,
) -> AppResult<DelayTestResult> {
    core.test_live_node_delay(&node_name, test_url.as_deref(), timeout_ms.unwrap_or(5000))
        .await
}

#[tauri::command]
pub async fn test_live_group_delays(
    core: State<'_, Arc<ProxyCore>>,
    group_name: String,
    test_url: Option<String>,
    timeout_ms: Option<u32>,
) -> AppResult<Vec<DelayTestResult>> {
    core.test_live_group_delays(&group_name, test_url.as_deref(), timeout_ms.unwrap_or(5000))
        .await
}

#[tauri::command]
pub async fn set_live_proxy_mode(core: State<'_, Arc<ProxyCore>>, mode: String) -> AppResult<()> {
    core.set_live_mode(&mode).await
}

#[tauri::command]
pub async fn get_live_connections(
    core: State<'_, Arc<ProxyCore>>,
) -> AppResult<LiveConnectionsSnapshot> {
    core.get_live_connections().await
}

#[tauri::command]
pub async fn close_live_connection(
    core: State<'_, Arc<ProxyCore>>,
    conn_id: String,
) -> AppResult<()> {
    core.close_live_connection(&conn_id).await
}

#[tauri::command]
pub async fn close_all_live_connections(core: State<'_, Arc<ProxyCore>>) -> AppResult<()> {
    core.close_all_live_connections().await
}

#[tauri::command]
pub async fn get_live_rules(core: State<'_, Arc<ProxyCore>>) -> AppResult<Vec<LiveRuleItem>> {
    core.get_live_rules().await
}

#[tauri::command]
pub fn get_core_logs(core: State<'_, Arc<ProxyCore>>) -> Vec<CoreLogLine> {
    core.get_core_logs()
}

#[tauri::command]
pub fn clear_core_logs(core: State<'_, Arc<ProxyCore>>) {
    core.clear_core_logs()
}

#[tauri::command]
pub fn get_delay_test_snapshots(core: State<'_, Arc<ProxyCore>>) -> Vec<ProfileDelayTaskSnapshot> {
    core.get_delay_test_snapshots()
}

#[tauri::command]
pub async fn start_profile_delay_test(
    core: State<'_, Arc<ProxyCore>>,
    profile_id: String,
    node_names: Option<Vec<String>>,
    timeout_ms: Option<u32>,
) -> AppResult<ProfileDelayTaskSnapshot> {
    core.start_profile_delay_test(&profile_id, node_names, timeout_ms.unwrap_or(5000))
}

#[tauri::command]
pub async fn test_profile_node_delay(
    core: State<'_, Arc<ProxyCore>>,
    profile_id: String,
    node_name: String,
    timeout_ms: Option<u32>,
) -> AppResult<DelayTestResult> {
    core.test_profile_node_delay(&profile_id, &node_name, timeout_ms.unwrap_or(5000))
        .await
}

#[tauri::command]
pub fn cancel_profile_delay_test(core: State<'_, Arc<ProxyCore>>, profile_id: String) {
    core.cancel_profile_delay_test(&profile_id);
}

#[tauri::command]
pub fn get_selection_states(core: State<'_, Arc<ProxyCore>>) -> Vec<ProfileSelectionSnapshot> {
    core.get_all_selection_states()
}

#[tauri::command]
pub async fn set_selection_mode(
    core: State<'_, Arc<ProxyCore>>,
    profile_id: String,
    mode: String,
) -> AppResult<ProfileSelectionSnapshot> {
    core.inner().set_selection_mode(&profile_id, &mode).await
}

#[tauri::command]
pub async fn trigger_auto_select_now(
    core: State<'_, Arc<ProxyCore>>,
    profile_id: String,
) -> AppResult<ProfileSelectionSnapshot> {
    core.inner()
        .evaluate_and_apply_auto_select(&profile_id, true, true)
        .await
}
