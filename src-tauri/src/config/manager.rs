use crate::config::downloader::{SubscriptionDownloader, MAX_SUBSCRIPTION_BYTES};
use crate::config::yaml_parser::parse_and_validate_clash_yaml;
use crate::database::models::{
    AppSettings, OperationLogEntry, ParsedProxyGroup, ParsedProxyNode, ProfileDto,
    ProfileNodesPreview, ProfileRecord, SettingsExportBundle,
};
use crate::database::{
    logs_repo, profiles_repo, selections_repo, settings_repo, DataPaths, Database,
};
use crate::platform::SecretStore;
use crate::utils::error::{AppError, AppResult};
use crate::utils::redact::{mask_url, url_fingerprint};
use chrono::Utc;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUpdateItemResult {
    pub profile_id: String,
    pub profile_name: String,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUpdateSummary {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub results: Vec<BatchUpdateItemResult>,
    pub profiles: Vec<ProfileDto>,
}

/// Stable read-only handoff structure reserved for Phase 3 Mihomo runtime config synthesis.
#[derive(Debug, Clone)]
pub struct ActiveRuntimeInputs {
    pub profile_id: String,
    pub profile_name: String,
    pub raw_yaml_path: PathBuf,
    pub runtime_yaml_path: PathBuf,
    pub settings: AppSettings,
    pub saved_selections: HashMap<String, String>,
}

/// Central Rust business service managing profiles, raw YAML archives, user settings,
/// and encrypted subscription credentials.
pub struct ConfigManager {
    db: Arc<Database>,
    paths: DataPaths,
    secrets: Arc<dyn SecretStore>,
    downloader: SubscriptionDownloader,
}

impl ConfigManager {
    pub fn new(
        db: Arc<Database>,
        paths: DataPaths,
        secrets: Arc<dyn SecretStore>,
        downloader: SubscriptionDownloader,
    ) -> Self {
        Self {
            db,
            paths,
            secrets,
            downloader,
        }
    }

    pub fn data_paths(&self) -> &DataPaths {
        &self.paths
    }

    pub fn list_profiles(&self) -> AppResult<Vec<ProfileDto>> {
        let records = profiles_repo::list_profiles(&self.db)?;
        Ok(records.iter().map(ProfileDto::from).collect())
    }

    pub async fn add_remote_profile(&self, name: &str, raw_url: &str) -> AppResult<ProfileDto> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(AppError::new("PROFILE_NAME_EMPTY", "请填写订阅名称"));
        }

        SubscriptionDownloader::validate_subscription_url(raw_url)?;
        let fingerprint = url_fingerprint(raw_url);
        if profiles_repo::exists_by_url_hash(&self.db, &fingerprint, None)? {
            return Err(AppError::new(
                "PROFILE_DUPLICATE",
                "已存在相同地址的订阅，请勿重复添加",
            ));
        }

        // Download & validate BEFORE creating any file or DB row
        let yaml_content = self.downloader.fetch(raw_url).await?;
        let parsed = parse_and_validate_clash_yaml(&yaml_content)?;

        // Encrypt raw URL with platform SecretStore (Windows DPAPI)
        let encrypted_url = self.secrets.encrypt(raw_url.trim().as_bytes())?;
        let masked_url = mask_url(raw_url);

        let id = Uuid::new_v4().to_string();
        let file_name = format!("{id}.yaml");
        let yaml_path = self.paths.profile_yaml_path(&file_name);
        write_file_atomically(&yaml_path, yaml_content.as_bytes())?;

        let existing_count = profiles_repo::list_profiles(&self.db)?.len();
        let now = Utc::now().timestamp_millis();

        let record = ProfileRecord {
            id: id.clone(),
            name: clean_name.to_string(),
            source_type: "remote".to_string(),
            url_encrypted: Some(encrypted_url),
            url_hash: Some(fingerprint),
            url_masked: Some(masked_url.clone()),
            file_name,
            node_count: parsed.nodes.len() as i64,
            proxy_groups_json: serde_json::to_string(&parsed.groups).unwrap_or_else(|_| "[]".into()),
            nodes_json: serde_json::to_string(&parsed.nodes).unwrap_or_else(|_| "[]".into()),
            is_active: existing_count == 0,
            status: "success".to_string(),
            last_error: None,
            updated_at: now,
            created_at: now,
        };

        if let Err(err) = profiles_repo::insert_profile(&self.db, &record) {
            let _ = fs::remove_file(&yaml_path);
            return Err(err);
        }

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已添加远程订阅「{}」（{}，共解析 {} 个节点）",
                clean_name,
                masked_url,
                parsed.nodes.len()
            ),
        );

        Ok(ProfileDto::from(&record))
    }

    pub fn import_local_profile(&self, name: &str, source_path: &Path) -> AppResult<ProfileDto> {
        if !source_path.exists() || !source_path.is_file() {
            return Err(AppError::new(
                "LOCAL_FILE_NOT_FOUND",
                "选择的本地配置文件不存在或无法读取",
            ));
        }

        let meta = fs::metadata(source_path).map_err(|e| {
            AppError::with_detail("LOCAL_FILE_STAT_FAILED", "无法读取本地文件信息", e.to_string())
        })?;
        if meta.len() as usize > MAX_SUBSCRIPTION_BYTES {
            return Err(AppError::new(
                "LOCAL_FILE_TOO_LARGE",
                "配置文件体积超过 20 MB 安全限制",
            ));
        }

        let yaml_content = fs::read_to_string(source_path).map_err(|e| {
            AppError::with_detail(
                "LOCAL_FILE_READ_FAILED",
                "读取本地 YAML 文件失败（请确认文件为 UTF-8 编码）",
                e.to_string(),
            )
        })?;

        let parsed = parse_and_validate_clash_yaml(&yaml_content)?;

        let clean_name = if name.trim().is_empty() {
            source_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("本地配置")
                .to_string()
        } else {
            name.trim().to_string()
        };

        let id = Uuid::new_v4().to_string();
        let file_name = format!("{id}.yaml");
        let dest_path = self.paths.profile_yaml_path(&file_name);
        write_file_atomically(&dest_path, yaml_content.as_bytes())?;

        let existing_count = profiles_repo::list_profiles(&self.db)?.len();
        let now = Utc::now().timestamp_millis();

        let record = ProfileRecord {
            id,
            name: clean_name.clone(),
            source_type: "local".to_string(),
            url_encrypted: None,
            url_hash: None,
            url_masked: None,
            file_name,
            node_count: parsed.nodes.len() as i64,
            proxy_groups_json: serde_json::to_string(&parsed.groups).unwrap_or_else(|_| "[]".into()),
            nodes_json: serde_json::to_string(&parsed.nodes).unwrap_or_else(|_| "[]".into()),
            is_active: existing_count == 0,
            status: "success".to_string(),
            last_error: None,
            updated_at: now,
            created_at: now,
        };

        if let Err(err) = profiles_repo::insert_profile(&self.db, &record) {
            let _ = fs::remove_file(&dest_path);
            return Err(err);
        }

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已导入本地配置「{}」（共解析 {} 个节点）",
                clean_name,
                parsed.nodes.len()
            ),
        );

        Ok(ProfileDto::from(&record))
    }

    pub fn edit_profile(
        &self,
        id: &str,
        new_name: &str,
        new_url: Option<&str>,
    ) -> AppResult<ProfileDto> {
        let clean_name = new_name.trim();
        if clean_name.is_empty() {
            return Err(AppError::new("PROFILE_NAME_EMPTY", "订阅名称不能为空"));
        }

        let existing = profiles_repo::get_profile(&self.db, id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到要编辑的订阅"))?;

        let (url_encrypted, url_hash, url_masked) = match new_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(url_str) if existing.source_type == "remote" => {
                SubscriptionDownloader::validate_subscription_url(url_str)?;
                let fp = url_fingerprint(url_str);
                if profiles_repo::exists_by_url_hash(&self.db, &fp, Some(id))? {
                    return Err(AppError::new(
                        "PROFILE_DUPLICATE",
                        "新的订阅地址与已有订阅重复",
                    ));
                }
                let enc = self.secrets.encrypt(url_str.as_bytes())?;
                let masked = mask_url(url_str);
                (Some(enc), Some(fp), Some(masked))
            }
            _ => (None, None, None),
        };

        profiles_repo::update_profile_metadata(
            &self.db,
            id,
            clean_name,
            url_encrypted,
            url_hash,
            url_masked,
        )?;

        let updated = profiles_repo::get_profile(&self.db, id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "订阅不存在"))?;

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!("已更新配置「{}」的基本信息", updated.name),
        );

        Ok(ProfileDto::from(&updated))
    }

    /// Updates a single remote profile safely:
    /// - Decrypts URL via DPAPI
    /// - Downloads & validates new YAML
    /// - On ANY failure, keeps existing YAML file and node_count completely intact
    /// - On success, atomically swaps YAML file and commits DB transaction
    pub async fn update_profile(&self, id: &str) -> AppResult<ProfileDto> {
        let existing = profiles_repo::get_profile(&self.db, id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到要更新的订阅"))?;

        if existing.source_type != "remote" {
            return Err(AppError::new(
                "PROFILE_NOT_REMOTE",
                "本地导入的配置不支持远程更新",
            ));
        }

        let enc_bytes = existing.url_encrypted.as_deref().ok_or_else(|| {
            AppError::new("PROFILE_MISSING_URL", "该订阅缺少加密后的订阅地址，请重新编辑")
        })?;

        let decrypted = self.secrets.decrypt(enc_bytes)?;
        let raw_url = String::from_utf8(decrypted).map_err(|_| {
            AppError::new("PROFILE_URL_CORRUPT", "解密后的订阅地址无效，请重新编辑")
        })?;

        let fetch_and_parse = async {
            let content = self.downloader.fetch(&raw_url).await?;
            let parsed = parse_and_validate_clash_yaml(&content)?;
            Ok::<_, AppError>((content, parsed))
        }
        .await;

        match fetch_and_parse {
            Ok((content, parsed)) => {
                let yaml_path = self.paths.profile_yaml_path(&existing.file_name);
                write_file_atomically(&yaml_path, content.as_bytes())?;

                let groups_json =
                    serde_json::to_string(&parsed.groups).unwrap_or_else(|_| "[]".into());
                let nodes_json =
                    serde_json::to_string(&parsed.nodes).unwrap_or_else(|_| "[]".into());
                let now = Utc::now().timestamp_millis();

                profiles_repo::commit_profile_refresh(
                    &self.db,
                    id,
                    parsed.nodes.len() as i64,
                    &groups_json,
                    &nodes_json,
                    now,
                )?;

                let refreshed = profiles_repo::get_profile(&self.db, id)?
                    .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "订阅不存在"))?;

                let _ = logs_repo::append_log(
                    &self.db,
                    "info",
                    "app",
                    &format!(
                        "订阅「{}」更新成功（共 {} 个节点）",
                        refreshed.name, refreshed.node_count
                    ),
                );

                Ok(ProfileDto::from(&refreshed))
            }
            Err(err) => {
                // Preserve old YAML file & old node_count intact; only record error message
                let _ = profiles_repo::mark_profile_error(&self.db, id, &err.message);
                let _ = logs_repo::append_log(
                    &self.db,
                    "error",
                    "app",
                    &format!(
                        "订阅「{}」更新失败（已保留旧配置）：{}",
                        existing.name, err.message
                    ),
                );
                Err(err)
            }
        }
    }

    pub async fn update_all_profiles(&self) -> AppResult<BatchUpdateSummary> {
        let all = profiles_repo::list_profiles(&self.db)?;
        let remotes: Vec<ProfileRecord> = all
            .into_iter()
            .filter(|p| p.source_type == "remote")
            .collect();

        let mut results = Vec::with_capacity(remotes.len());
        let mut succeeded = 0usize;
        let mut failed = 0usize;

        for profile in remotes {
            match self.update_profile(&profile.id).await {
                Ok(_) => {
                    succeeded += 1;
                    results.push(BatchUpdateItemResult {
                        profile_id: profile.id,
                        profile_name: profile.name,
                        success: true,
                        error: None,
                    });
                }
                Err(e) => {
                    failed += 1;
                    results.push(BatchUpdateItemResult {
                        profile_id: profile.id,
                        profile_name: profile.name,
                        success: false,
                        error: Some(e.message),
                    });
                }
            }
        }

        let profiles = self.list_profiles()?;
        Ok(BatchUpdateSummary {
            total: results.len(),
            succeeded,
            failed,
            results,
            profiles,
        })
    }

    pub fn set_active_profile(&self, id: &str) -> AppResult<Vec<ProfileDto>> {
        profiles_repo::set_active_profile(&self.db, id)?;
        if let Some(p) = profiles_repo::get_profile(&self.db, id)? {
            let _ = logs_repo::append_log(
                &self.db,
                "info",
                "app",
                &format!("已切换当前生效配置为「{}」", p.name),
            );
        }
        self.list_profiles()
    }

    pub fn delete_profile(&self, id: &str) -> AppResult<Vec<ProfileDto>> {
        let removed = profiles_repo::delete_profile(&self.db, id)?;
        let yaml_path = self.paths.profile_yaml_path(&removed.file_name);
        if yaml_path.exists() {
            let _ = fs::remove_file(&yaml_path);
        }
        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!("已删除配置「{}」", removed.name),
        );
        self.list_profiles()
    }

    pub fn get_profile_nodes_preview(&self, id: &str) -> AppResult<ProfileNodesPreview> {
        let rec = profiles_repo::get_profile(&self.db, id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到指定配置"))?;
        let nodes: Vec<ParsedProxyNode> =
            serde_json::from_str(&rec.nodes_json).unwrap_or_default();
        let groups: Vec<ParsedProxyGroup> =
            serde_json::from_str(&rec.proxy_groups_json).unwrap_or_default();
        Ok(ProfileNodesPreview {
            profile_id: rec.id,
            nodes,
            groups,
        })
    }

    // --- Settings & Config Import/Export ---

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        settings_repo::load_settings(&self.db)
    }

    pub fn update_settings(&self, mut settings: AppSettings) -> AppResult<AppSettings> {
        // Phase 2 safety guard: never persist TUN enabled before Phase 4 verification
        settings.tun_mode = false;
        settings_repo::save_settings(&self.db, &settings)?;
        let _ = logs_repo::append_log(&self.db, "info", "app", "已保存用户设置到本地数据库");
        Ok(settings)
    }

    pub fn reset_settings(&self) -> AppResult<AppSettings> {
        let defaults = settings_repo::reset_settings(&self.db)?;
        let _ = logs_repo::append_log(&self.db, "info", "app", "已恢复默认用户设置");
        Ok(defaults)
    }

    /// Exports user settings (NEVER includes decrypted subscription URLs or credentials).
    pub fn export_settings_to_file(&self, dest_path: &Path) -> AppResult<()> {
        let settings = self.get_settings()?;
        let bundle = SettingsExportBundle {
            format: "vectra-settings".to_string(),
            schema_version: 1,
            exported_at: Utc::now().timestamp_millis(),
            settings,
        };
        let pretty = serde_json::to_string_pretty(&bundle).map_err(|e| {
            AppError::with_detail("EXPORT_SERIALIZE_FAILED", "序列化导出配置失败", e.to_string())
        })?;
        write_file_atomically(dest_path, pretty.as_bytes())?;
        let _ = logs_repo::append_log(&self.db, "info", "app", "已导出用户配置备份文件");
        Ok(())
    }

    /// Imports user settings from a previously exported JSON bundle with full validation.
    /// Rejects invalid files without altering current settings.
    pub fn import_settings_from_file(&self, src_path: &Path) -> AppResult<AppSettings> {
        let raw = fs::read_to_string(src_path).map_err(|e| {
            AppError::with_detail("IMPORT_READ_FAILED", "无法读取导入配置文件", e.to_string())
        })?;
        let mut bundle: SettingsExportBundle = serde_json::from_str(&raw).map_err(|e| {
            AppError::with_detail(
                "IMPORT_FORMAT_INVALID",
                "导入文件不是有效的 Vectra 设置备份（原设置未受影响）",
                e.to_string(),
            )
        })?;
        if bundle.format != "vectra-settings" || bundle.schema_version != 1 {
            return Err(AppError::new(
                "IMPORT_VERSION_UNSUPPORTED",
                "不支持的配置备份版本或格式",
            ));
        }
        bundle.settings.tun_mode = false;
        bundle
            .settings
            .validate()
            .map_err(|msg| AppError::new("IMPORT_VALUES_INVALID", msg))?;

        settings_repo::save_settings(&self.db, &bundle.settings)?;
        let _ = logs_repo::append_log(&self.db, "info", "app", "已从备份文件恢复用户设置");
        Ok(bundle.settings)
    }

    // --- Proxy Selections (persisted for Phase 3 Mihomo sync) ---

    pub fn save_proxy_selection(
        &self,
        profile_id: &str,
        group_name: &str,
        selected_node: &str,
    ) -> AppResult<()> {
        selections_repo::save_selection(&self.db, profile_id, group_name, selected_node)
    }

    pub fn get_proxy_selections(&self, profile_id: &str) -> AppResult<HashMap<String, String>> {
        selections_repo::get_selections(&self.db, profile_id)
    }

    // --- Operation Logs ---

    pub fn list_logs(&self) -> AppResult<Vec<OperationLogEntry>> {
        logs_repo::list_logs(&self.db, 200)
    }

    pub fn clear_logs(&self) -> AppResult<()> {
        logs_repo::clear_logs(&self.db)
    }

    // --- Phase 3 Stable Interface Handoff ---

    pub fn get_active_runtime_inputs(&self) -> AppResult<ActiveRuntimeInputs> {
        let profiles = profiles_repo::list_profiles(&self.db)?;
        let active = profiles
            .into_iter()
            .find(|p| p.is_active)
            .ok_or_else(|| AppError::new("NO_ACTIVE_PROFILE", "当前未选中任何可用订阅配置"))?;

        let raw_yaml_path = self.paths.profile_yaml_path(&active.file_name);
        if !raw_yaml_path.exists() {
            return Err(AppError::new(
                "PROFILE_FILE_MISSING",
                "当前订阅对应的原始 YAML 文件丢失，请重新更新订阅",
            ));
        }

        let settings = self.get_settings()?;
        let saved_selections = self.get_proxy_selections(&active.id)?;

        Ok(ActiveRuntimeInputs {
            profile_id: active.id,
            profile_name: active.name,
            raw_yaml_path,
            runtime_yaml_path: self.paths.runtime_dir.join("runtime.yaml"),
            settings,
            saved_selections,
        })
    }
}

/// Writes bytes to a sibling `.tmp` file first and atomically replaces the target file
/// so crashes or interrupted writes never corrupt an existing valid config file.
fn write_file_atomically(dest: &Path, data: &[u8]) -> AppResult<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            AppError::with_detail("FILE_DIR_CREATE_FAILED", "创建目标目录失败", e.to_string())
        })?;
    }
    let tmp_name = format!(
        "{}.{}.tmp",
        dest.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("vectra"),
        Uuid::new_v4()
    );
    let tmp_path = dest.with_file_name(tmp_name);
    fs::write(&tmp_path, data).map_err(|e| {
        AppError::with_detail("FILE_WRITE_FAILED", "写入临时配置文件失败", e.to_string())
    })?;

    // On Windows, fs::rename fails if target exists in some cases; remove old or replace safely
    if dest.exists() {
        let backup_path = dest.with_extension("bak");
        let _ = fs::remove_file(&backup_path);
        fs::rename(dest, &backup_path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            AppError::with_detail("FILE_SWAP_FAILED", "替换配置文件时备份旧文件失败", e.to_string())
        })?;
        match fs::rename(&tmp_path, dest) {
            Ok(()) => {
                let _ = fs::remove_file(&backup_path);
                Ok(())
            }
            Err(e) => {
                // Roll back backup immediately
                let _ = fs::rename(&backup_path, dest);
                let _ = fs::remove_file(&tmp_path);
                Err(AppError::with_detail(
                    "FILE_SWAP_FAILED",
                    "原子替换配置文件失败，已自动回滚旧文件",
                    e.to_string(),
                ))
            }
        }
    } else {
        fs::rename(&tmp_path, dest).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            AppError::with_detail("FILE_RENAME_FAILED", "保存配置文件失败", e.to_string())
        })
    }
}
