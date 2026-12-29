use crate::database::Database;
use crate::platform::SecretStore;
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const KEY_API_SECRET: &str = "core_api_secret_dpapi_hex";
const KEY_LAST_CORE_PROC: &str = "last_core_process";
const KEY_HISTORY_TRAFFIC: &str = "history_traffic_totals";
const KEY_CORE_FINGERPRINT: &str = "core_binary_fingerprint";
const KEY_SYSPROXY_BACKUP: &str = "system_proxy_backup";
const KEY_SELECTION_MODES: &str = "profile_selection_modes";
const KEY_AUTO_UPDATE_META: &str = "subscription_auto_update_meta";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedCoreProcess {
    pub pid: u32,
    pub exe_path: String,
    pub started_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoricalTrafficTotals {
    pub total_up: u64,
    pub total_down: u64,
}

/// Cached integrity fingerprint of the installed Mihomo binary.
/// Avoids synchronously re-hashing a ~64 MB executable on cold start while immediately
/// triggering full SHA-256 re-verification if file size or modified timestamp changes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoreFingerprintCache {
    pub exe_path: String,
    pub file_size: u64,
    pub modified_ms: i64,
    pub sha256: String,
    pub version: String,
    pub raw_version_output: String,
}

/// Complete snapshot of Windows Internet Settings before Vectra applies system proxy.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxySnapshot {
    pub proxy_enable: bool,
    pub proxy_server: Option<String>,
    pub proxy_override: Option<String>,
    pub auto_config_url: Option<String>,
}

/// Persisted ownership record so Vectra only restores proxy settings it actually wrote,
/// never silently overwriting changes made by the user or another program.
/// Per-profile persisted node selection mode (`auto` vs `manual`) and remembered nodes.
/// Stored cleanly inside existing `runtime_state` key-value table (zero destructive DB migration).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersistedProfileSelectionMode {
    /// `"auto"` or `"manual"`
    pub mode: String,
    #[serde(default)]
    pub target_group: Option<String>,
    #[serde(default)]
    pub manual_node: Option<String>,
    #[serde(default)]
    pub auto_node: Option<String>,
    #[serde(default)]
    pub last_auto_switch_at: Option<i64>,
    #[serde(default)]
    pub updated_at: i64,
}

fn get_raw(db: &Database, key: &str) -> AppResult<Option<String>> {
    let conn = db.lock()?;
    conn.query_row(
        "SELECT value_json FROM runtime_state WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "读取运行状态失败", e.to_string()))
}

fn set_raw(db: &Database, key: &str, value_json: &str) -> AppResult<()> {
    let conn = db.lock()?;
    conn.execute(
        "INSERT INTO runtime_state (key, value_json, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![key, value_json, Utc::now().timestamp_millis()],
    )
    .map_err(|e| AppError::with_detail("DB_WRITE_FAILED", "写入运行状态失败", e.to_string()))?;
    Ok(())
}

fn delete_raw(db: &Database, key: &str) -> AppResult<()> {
    let conn = db.lock()?;
    conn.execute("DELETE FROM runtime_state WHERE key = ?1", params![key])
        .map_err(|e| AppError::with_detail("DB_DELETE_FAILED", "清理运行状态失败", e.to_string()))?;
    Ok(())
}

/// Returns this Vectra installation's unique random 256-bit API secret.
/// Protected at rest with Windows DPAPI; never exposed to the Vue frontend or logs.
pub fn get_or_create_api_secret(db: &Database, secrets: &dyn SecretStore) -> AppResult<String> {
    if let Some(hex_blob) = get_raw(db, KEY_API_SECRET)? {
        if let Ok(enc_bytes) = decode_hex(&hex_blob) {
            if let Ok(plain) = secrets.decrypt(&enc_bytes) {
                if let Ok(secret) = String::from_utf8(plain) {
                    if secret.len() >= 32 {
                        return Ok(secret);
                    }
                }
            }
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(Uuid::new_v4().as_bytes());
    hasher.update(Uuid::new_v4().as_bytes());
    hasher.update(Utc::now().timestamp_nanos_opt().unwrap_or(0).to_le_bytes());
    let digest = hasher.finalize();
    let secret = encode_hex(&digest);

    let encrypted = secrets.encrypt(secret.as_bytes())?;
    set_raw(db, KEY_API_SECRET, &encode_hex(&encrypted))?;
    Ok(secret)
}

pub fn save_last_core_process(db: &Database, proc_info: &PersistedCoreProcess) -> AppResult<()> {
    let json = serde_json::to_string(proc_info).map_err(|e| {
        AppError::with_detail("STATE_SERIALIZE_FAILED", "序列化内核进程记录失败", e.to_string())
    })?;
    set_raw(db, KEY_LAST_CORE_PROC, &json)
}

pub fn load_last_core_process(db: &Database) -> AppResult<Option<PersistedCoreProcess>> {
    match get_raw(db, KEY_LAST_CORE_PROC)? {
        Some(json) => Ok(serde_json::from_str(&json).ok()),
        None => Ok(None),
    }
}

pub fn clear_last_core_process(db: &Database) -> AppResult<()> {
    delete_raw(db, KEY_LAST_CORE_PROC)
}

pub fn load_history_traffic(db: &Database) -> AppResult<HistoricalTrafficTotals> {
    match get_raw(db, KEY_HISTORY_TRAFFIC)? {
        Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
        None => Ok(HistoricalTrafficTotals::default()),
    }
}

pub fn add_history_traffic(
    db: &Database,
    delta_up: u64,
    delta_down: u64,
) -> AppResult<HistoricalTrafficTotals> {
    let mut current = load_history_traffic(db)?;
    current.total_up = current.total_up.saturating_add(delta_up);
    current.total_down = current.total_down.saturating_add(delta_down);
    let json = serde_json::to_string(&current).map_err(|e| {
        AppError::with_detail("STATE_SERIALIZE_FAILED", "序列化历史流量失败", e.to_string())
    })?;
    set_raw(db, KEY_HISTORY_TRAFFIC, &json)?;
    Ok(current)
}

pub fn save_core_fingerprint(db: &Database, cache: &CoreFingerprintCache) -> AppResult<()> {
    let json = serde_json::to_string(cache).map_err(|e| {
        AppError::with_detail("STATE_SERIALIZE_FAILED", "序列化内核指纹缓存失败", e.to_string())
    })?;
    set_raw(db, KEY_CORE_FINGERPRINT, &json)
}

pub fn load_core_fingerprint(db: &Database) -> AppResult<Option<CoreFingerprintCache>> {
    match get_raw(db, KEY_CORE_FINGERPRINT)? {
        Some(json) => Ok(serde_json::from_str(&json).ok()),
        None => Ok(None),
    }
}

pub fn clear_core_fingerprint(db: &Database) -> AppResult<()> {
    delete_raw(db, KEY_CORE_FINGERPRINT)
}

pub fn save_sysproxy_backup(db: &Database, backup: &SystemProxyBackup) -> AppResult<()> {
    let json = serde_json::to_string(backup).map_err(|e| {
        AppError::with_detail("STATE_SERIALIZE_FAILED", "序列化系统代理快照失败", e.to_string())
    })?;
    set_raw(db, KEY_SYSPROXY_BACKUP, &json)
}

pub fn load_sysproxy_backup(db: &Database) -> AppResult<Option<SystemProxyBackup>> {
    match get_raw(db, KEY_SYSPROXY_BACKUP)? {
        Some(json) => Ok(serde_json::from_str(&json).ok()),
        None => Ok(None),
    }
}

/// Persisted ownership record so Vectra only restores proxy settings it actually wrote,
/// never silently overwriting changes made by the user or another program.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyBackup {
    pub original: SystemProxySnapshot,
    pub vectra_applied_server: String,
    pub dirty: bool,
    pub updated_at: i64,
}

pub fn load_all_selection_modes(
    db: &Database,
) -> AppResult<std::collections::HashMap<String, PersistedProfileSelectionMode>> {
    match get_raw(db, KEY_SELECTION_MODES)? {
        Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
        None => Ok(std::collections::HashMap::new()),
    }
}

pub fn save_profile_selection_mode(
    db: &Database,
    profile_id: &str,
    record: &PersistedProfileSelectionMode,
) -> AppResult<()> {
    let mut map = load_all_selection_modes(db)?;
    map.insert(profile_id.to_string(), record.clone());
    let json = serde_json::to_string(&map).map_err(|e| {
        AppError::with_detail("STATE_SERIALIZE_FAILED", "序列化节点选择模式失败", e.to_string())
    })?;
    set_raw(db, KEY_SELECTION_MODES, &json)
}

pub fn remove_profile_selection_mode(db: &Database, profile_id: &str) -> AppResult<()> {
    let mut map = load_all_selection_modes(db)?;
    if map.remove(profile_id).is_some() {
        let json = serde_json::to_string(&map).map_err(|e| {
            AppError::with_detail("STATE_SERIALIZE_FAILED", "清理节点选择模式失败", e.to_string())
        })?;
        set_raw(db, KEY_SELECTION_MODES, &json)?;
    }
    Ok(())
}

/// Persisted metadata for the subscription auto-update scheduler.
/// `last_auto_update_at` stays `None` until an automatic update actually completes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAutoUpdateMeta {
    pub last_auto_update_at: Option<i64>,
    #[serde(default)]
    pub last_succeeded: usize,
    #[serde(default)]
    pub last_failed: usize,
}

pub fn load_auto_update_meta(db: &Database) -> AppResult<PersistedAutoUpdateMeta> {
    match get_raw(db, KEY_AUTO_UPDATE_META)? {
        Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
        None => Ok(PersistedAutoUpdateMeta::default()),
    }
}

pub fn save_auto_update_meta(db: &Database, meta: &PersistedAutoUpdateMeta) -> AppResult<()> {
    let json = serde_json::to_string(meta).map_err(|e| {
        AppError::with_detail("STATE_SERIALIZE_FAILED", "序列化自动更新状态失败", e.to_string())
    })?;
    set_raw(db, KEY_AUTO_UPDATE_META, &json)
}

pub fn clear_sysproxy_backup(db: &Database) -> AppResult<()> {
    delete_raw(db, KEY_SYSPROXY_BACKUP)
}

fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode_hex(s: &str) -> Result<Vec<u8>, ()> {
    if s.len() % 2 != 0 {
        return Err(());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).map_err(|_| ())?;
        let val = u8::from_str_radix(pair, 16).map_err(|_| ())?;
        out.push(val);
    }
    Ok(out)
}
