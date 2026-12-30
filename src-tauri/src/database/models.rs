use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedProxyNode {
    pub name: String,
    pub protocol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedProxyGroup {
    pub name: String,
    pub group_type: String,
    pub proxies: Vec<String>,
}

/// Internal database representation of a profile (includes encrypted URL blob).
#[derive(Debug, Clone)]
pub struct ProfileRecord {
    pub id: String,
    pub name: String,
    pub source_type: String,
    pub url_encrypted: Option<Vec<u8>>,
    pub url_hash: Option<String>,
    pub url_masked: Option<String>,
    pub file_name: String,
    pub node_count: i64,
    pub proxy_groups_json: String,
    pub nodes_json: String,
    pub is_active: bool,
    pub status: String,
    pub last_error: Option<String>,
    pub updated_at: i64,
    pub last_attempt_at: Option<i64>,
    pub created_at: i64,
}

/// Frontend-safe DTO (NEVER exposes encrypted bytes or plaintext subscription URL).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDto {
    pub id: String,
    pub name: String,
    pub source_type: String,
    pub url_masked: Option<String>,
    pub file_name: String,
    pub node_count: i64,
    pub is_active: bool,
    pub status: String,
    pub last_error: Option<String>,
    pub updated_at: i64,
    pub last_attempt_at: Option<i64>,
    pub created_at: i64,
}

impl From<&ProfileRecord> for ProfileDto {
    fn from(r: &ProfileRecord) -> Self {
        Self {
            id: r.id.clone(),
            name: r.name.clone(),
            source_type: r.source_type.clone(),
            url_masked: r
                .url_masked
                .as_deref()
                .map(crate::utils::redact::mask_url),
            file_name: r.file_name.clone(),
            node_count: r.node_count,
            is_active: r.is_active,
            status: r.status.clone(),
            last_error: r.last_error.clone(),
            updated_at: r.updated_at,
            last_attempt_at: r.last_attempt_at,
            created_at: r.created_at,
        }
    }
}

/// Read-only profile summary exposed for Phase 3 runtime synthesis and Proxies preview.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileNodesPreview {
    pub profile_id: String,
    pub nodes: Vec<ParsedProxyNode>,
    pub groups: Vec<ParsedProxyGroup>,
}

fn default_auto_update_enabled() -> bool {
    true
}

fn default_auto_update_interval_hours() -> u32 {
    6
}

fn default_auto_update_on_start() -> bool {
    true
}

/// Persistent user application settings (strictly separated from raw subscription YAML
/// and Phase 3 kernel runtime config).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub autostart: bool,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub auto_connect_on_start: bool,
    pub language: String,
    pub theme: String,
    pub system_proxy: bool,
    pub tun_mode: bool,
    pub mixed_port: u16,
    pub http_port: u16,
    pub socks_port: u16,
    pub proxy_mode: String,
    pub log_level: String,
    #[serde(default = "default_auto_update_enabled")]
    pub auto_update_enabled: bool,
    #[serde(default = "default_auto_update_interval_hours")]
    pub auto_update_interval_hours: u32,
    #[serde(default = "default_auto_update_on_start")]
    pub auto_update_on_start: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            autostart: false,
            minimize_to_tray: true,
            close_to_tray: true,
            auto_connect_on_start: false,
            language: "zh-CN".to_string(),
            theme: "system".to_string(),
            system_proxy: true,
            tun_mode: false,
            mixed_port: 7897,
            http_port: 7898,
            socks_port: 7899,
            proxy_mode: "rule".to_string(),
            log_level: "info".to_string(),
            auto_update_enabled: true,
            auto_update_interval_hours: 6,
            auto_update_on_start: true,
        }
    }
}

impl AppSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.mixed_port < 1024 || self.http_port < 1024 || self.socks_port < 1024 {
            return Err("代理端口号需在 1024 至 65535 之间".to_string());
        }
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            return Err("不支持的主题设置值".to_string());
        }
        if !matches!(self.language.as_str(), "zh-CN" | "en-US") {
            return Err("不支持的语言设置值".to_string());
        }
        if !matches!(self.proxy_mode.as_str(), "rule" | "global" | "direct") {
            return Err("不支持的代理模式".to_string());
        }
        if !matches!(self.log_level.as_str(), "debug" | "info" | "warning" | "error") {
            return Err("不支持的日志等级".to_string());
        }
        if !matches!(self.auto_update_interval_hours, 1 | 3 | 6 | 12 | 24) {
            return Err("自动更新间隔仅支持 1、3、6、12 或 24 小时".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsExportBundle {
    pub format: String,
    pub schema_version: u32,
    pub exported_at: i64,
    pub settings: AppSettings,
}

/// Full versioned Vectra backup bundle (profiles + settings + proxy selections).
/// Sensitive remote subscription URLs are NEVER exported in plaintext; they are exported
/// exclusively as DPAPI ciphertext hex (`urlProtectedDpapiHex`) plus redacted display URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupProfileEntry {
    pub id: String,
    pub name: String,
    pub source_type: String,
    #[serde(default)]
    pub url_masked: Option<String>,
    #[serde(default)]
    pub url_hash: Option<String>,
    #[serde(default)]
    pub url_protected_dpapi_hex: Option<String>,
    pub yaml_content: String,
    pub is_active: bool,
    pub updated_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullBackupBundle {
    pub format: String,
    pub schema_version: u32,
    pub app_version: String,
    pub exported_at: i64,
    pub settings: AppSettings,
    pub profiles: Vec<BackupProfileEntry>,
    pub selections: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupImportSummary {
    pub profiles_restored: usize,
    pub selections_restored: usize,
    pub remote_fallback_to_local: usize,
    pub settings: AppSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationLogEntry {
    pub id: i64,
    pub timestamp: String,
    pub level: String,
    pub source: String,
    pub message: String,
}
