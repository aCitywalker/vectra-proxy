use crate::config::downloader::{SubscriptionDownloader, MAX_SUBSCRIPTION_BYTES};
use crate::config::yaml_parser::parse_and_validate_clash_yaml;
use crate::database::models::{
    AppSettings, BackupImportSummary, BackupProfileEntry, FullBackupBundle, OperationLogEntry,
    ParsedProxyGroup, ParsedProxyNode, ProfileDto, ProfileNodesPreview, ProfileRecord,
    SettingsExportBundle,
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

    pub fn db(&self) -> Arc<Database> {
        Arc::clone(&self.db)
    }

    pub fn get_profile_dto(&self, id: &str) -> AppResult<Option<ProfileDto>> {
        Ok(profiles_repo::get_profile(&self.db, id)?.map(|r| ProfileDto::from(&r)))
    }

    pub fn mark_profile_updating(&self, id: &str) -> AppResult<()> {
        profiles_repo::mark_profile_updating(&self.db, id)
    }

    pub fn reset_stale_updating_statuses(&self) -> AppResult<usize> {
        profiles_repo::reset_stale_updating_statuses(&self.db)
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
            last_attempt_at: Some(now),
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
            last_attempt_at: Some(now),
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
                // Re-verify profile still exists before writing to disk (handles profile deletion mid-fetch)
                if profiles_repo::get_profile(&self.db, id)?.is_none() {
                    return Err(AppError::new("PROFILE_NOT_FOUND", "订阅已被删除，已放弃写入更新结果"));
                }

                let yaml_path = self.paths.profile_yaml_path(&existing.file_name);
                let prev_yaml = fs::read(&yaml_path).ok();
                write_file_atomically(&yaml_path, content.as_bytes())?;

                let groups_json =
                    serde_json::to_string(&parsed.groups).unwrap_or_else(|_| "[]".into());
                let nodes_json =
                    serde_json::to_string(&parsed.nodes).unwrap_or_else(|_| "[]".into());
                let now = Utc::now().timestamp_millis();

                if let Err(db_err) = profiles_repo::commit_profile_refresh(
                    &self.db,
                    id,
                    parsed.nodes.len() as i64,
                    &groups_json,
                    &nodes_json,
                    now,
                ) {
                    // Roll back YAML file on DB commit failure (or remove if profile was deleted)
                    if db_err.code == "PROFILE_NOT_FOUND" {
                        let _ = fs::remove_file(&yaml_path);
                    } else if let Some(old_bytes) = prev_yaml {
                        let _ = write_file_atomically(&yaml_path, &old_bytes);
                    }
                    return Err(db_err);
                }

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
                // Preserve old YAML file & old node_count & last successful updated_at intact;
                // only record redacted error message and last_attempt_at if profile still exists.
                if profiles_repo::get_profile(&self.db, id)?.is_some() {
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
                }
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

    pub fn update_settings(&self, settings: AppSettings) -> AppResult<AppSettings> {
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
        let bundle: SettingsExportBundle = serde_json::from_str(&raw).map_err(|e| {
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
        bundle
            .settings
            .validate()
            .map_err(|msg| AppError::new("IMPORT_VALUES_INVALID", msg))?;

        settings_repo::save_settings(&self.db, &bundle.settings)?;
        let _ = logs_repo::append_log(&self.db, "info", "app", "已从备份文件恢复用户设置");
        Ok(bundle.settings)
    }

    /// Exports a full versioned Vectra backup bundle (settings + profiles + YAML + selections).
    /// Sensitive remote subscription URLs are NEVER written in plaintext; only Windows DPAPI
    /// ciphertext (hex) and redacted display URLs are stored.
    pub fn export_full_backup_to_file(&self, dest_path: &Path) -> AppResult<usize> {
        let settings = self.get_settings()?;
        let records = profiles_repo::list_profiles(&self.db)?;

        let mut backup_profiles = Vec::with_capacity(records.len());
        let mut selections_map = HashMap::new();

        for rec in &records {
            let yaml_path = self.paths.profile_yaml_path(&rec.file_name);
            let yaml_content = fs::read_to_string(&yaml_path).map_err(|e| {
                AppError::with_detail(
                    "BACKUP_YAML_READ_FAILED",
                    format!("导出订阅「{}」的配置文件失败", rec.name),
                    e.to_string(),
                )
            })?;

            let dpapi_hex = rec.url_encrypted.as_ref().map(|bytes| bytes_to_hex(bytes));
            backup_profiles.push(BackupProfileEntry {
                id: rec.id.clone(),
                name: rec.name.clone(),
                source_type: rec.source_type.clone(),
                url_masked: rec.url_masked.clone(),
                url_hash: rec.url_hash.clone(),
                url_protected_dpapi_hex: dpapi_hex,
                yaml_content,
                is_active: rec.is_active,
                updated_at: rec.updated_at,
                created_at: rec.created_at,
            });

            let sel = selections_repo::get_selections(&self.db, &rec.id)?;
            if !sel.is_empty() {
                selections_map.insert(rec.id.clone(), sel);
            }
        }

        let count = backup_profiles.len();
        let bundle = FullBackupBundle {
            format: "vectra-backup".to_string(),
            schema_version: 1,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at: Utc::now().timestamp_millis(),
            settings,
            profiles: backup_profiles,
            selections: selections_map,
        };

        let pretty = serde_json::to_string_pretty(&bundle).map_err(|e| {
            AppError::with_detail("BACKUP_SERIALIZE_FAILED", "序列化完整备份失败", e.to_string())
        })?;
        write_file_atomically(dest_path, pretty.as_bytes())?;
        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!("已导出 Vectra 完整配置备份（包含 {count} 个订阅，敏感地址已加密保护）"),
        );
        Ok(count)
    }

    /// Validates and atomically imports a full versioned Vectra backup bundle.
    /// Any validation or I/O error leaves all existing profiles, settings, and selections intact.
    pub fn import_full_backup_from_file(&self, src_path: &Path) -> AppResult<BackupImportSummary> {
        let raw = fs::read_to_string(src_path).map_err(|e| {
            AppError::with_detail("BACKUP_READ_FAILED", "无法读取完整备份文件", e.to_string())
        })?;
        if raw.len() > MAX_SUBSCRIPTION_BYTES * 8 {
            return Err(AppError::new(
                "BACKUP_TOO_LARGE",
                "备份文件体积超出安全限制，已中止导入（现有配置未受影响）",
            ));
        }

        let bundle: FullBackupBundle = serde_json::from_str(&raw).map_err(|e| {
            AppError::with_detail(
                "BACKUP_FORMAT_INVALID",
                "文件不是有效的 Vectra 完整备份格式（现有配置未受影响）",
                e.to_string(),
            )
        })?;

        if bundle.format != "vectra-backup" {
            return Err(AppError::new(
                "BACKUP_FORMAT_MISMATCH",
                "不支持的备份文件标识（现有配置未受影响）",
            ));
        }
        if bundle.schema_version != 1 {
            return Err(AppError::new(
                "BACKUP_VERSION_UNSUPPORTED",
                format!(
                    "不支持的备份格式版本 v{}（当前支持 v1，现有配置未受影响）",
                    bundle.schema_version
                ),
            ));
        }

        bundle
            .settings
            .validate()
            .map_err(|msg| AppError::new("BACKUP_SETTINGS_INVALID", format!("{msg}（现有配置未受影响）")))?;

        let mut seen_ids = std::collections::HashSet::new();
        let mut prepared_records: Vec<ProfileRecord> = Vec::with_capacity(bundle.profiles.len());
        let mut prepared_yamls: Vec<(String, String)> = Vec::with_capacity(bundle.profiles.len());
        let mut remote_fallback_to_local = 0usize;

        for entry in &bundle.profiles {
            let clean_id = entry.id.trim();
            let clean_name = entry.name.trim();
            if clean_id.is_empty()
                || clean_id.contains(['/', '\\', '.', ':'])
                || clean_name.is_empty()
            {
                return Err(AppError::new(
                    "BACKUP_PROFILE_INVALID",
                    "备份包含无效的订阅 ID 或名称，已取消导入（现有配置未受影响）",
                ));
            }
            if !seen_ids.insert(clean_id.to_string()) {
                return Err(AppError::new(
                    "BACKUP_DUPLICATE_ID",
                    "备份中存在重复的订阅 ID，已取消导入（现有配置未受影响）",
                ));
            }
            if !matches!(entry.source_type.as_str(), "remote" | "local") {
                return Err(AppError::new(
                    "BACKUP_SOURCE_TYPE_INVALID",
                    "备份包含未知的订阅来源类型，已取消导入（现有配置未受影响）",
                ));
            }
            if entry.yaml_content.trim().is_empty() {
                return Err(AppError::new(
                    "BACKUP_YAML_EMPTY",
                    format!("备份中订阅「{clean_name}」的配置内容为空，已取消导入（现有配置未受影响）"),
                ));
            }

            let parsed = parse_and_validate_clash_yaml(&entry.yaml_content).map_err(|e| {
                AppError::with_detail(
                    "BACKUP_YAML_INVALID",
                    format!("备份中订阅「{clean_name}」的 YAML 校验失败，已取消导入（现有配置未受影响）"),
                    e.message,
                )
            })?;

            let mut source_type = entry.source_type.clone();
            let mut url_encrypted: Option<Vec<u8>> = None;
            let mut url_hash = entry.url_hash.clone();
            let mut url_masked = entry.url_masked.clone();

            if source_type == "remote" {
                let decrypted_ok = match &entry.url_protected_dpapi_hex {
                    Some(hex_str) => {
                        let cipher = hex_to_bytes(hex_str).map_err(|_| {
                            AppError::new(
                                "BACKUP_CIPHER_CORRUPT",
                                format!("订阅「{clean_name}」的加密地址损坏，已取消导入（现有配置未受影响）"),
                            )
                        })?;
                        if self.secrets.decrypt(&cipher).is_ok() {
                            url_encrypted = Some(cipher);
                            true
                        } else {
                            false
                        }
                    }
                    None => false,
                };

                if !decrypted_ok {
                    // Cross-machine / different Windows account restore: preserve working YAML safely as local profile!
                    source_type = "local".to_string();
                    url_encrypted = None;
                    url_hash = None;
                    url_masked = None;
                    remote_fallback_to_local += 1;
                }
            } else {
                url_hash = None;
                url_masked = None;
            }

            let groups_json = serde_json::to_string(&parsed.groups).unwrap_or_else(|_| "[]".into());
            let nodes_json = serde_json::to_string(&parsed.nodes).unwrap_or_else(|_| "[]".into());
            let file_name = format!("{clean_id}.yaml");

            prepared_records.push(ProfileRecord {
                id: clean_id.to_string(),
                name: clean_name.to_string(),
                source_type,
                url_encrypted,
                url_hash,
                url_masked,
                file_name: file_name.clone(),
                node_count: parsed.nodes.len() as i64,
                proxy_groups_json: groups_json,
                nodes_json,
                is_active: entry.is_active,
                status: "success".to_string(),
                last_error: None,
                updated_at: entry.updated_at,
                last_attempt_at: Some(entry.updated_at),
                created_at: entry.created_at,
            });
            prepared_yamls.push((file_name, entry.yaml_content.clone()));
        }

        // Ensure at most one active profile (and at least one if non-empty)
        if !prepared_records.is_empty() {
            let mut saw_active = false;
            for rec in &mut prepared_records {
                if rec.is_active && !saw_active {
                    saw_active = true;
                } else {
                    rec.is_active = false;
                }
            }
            if !saw_active {
                prepared_records[0].is_active = true;
            }
        }

        // Filter and validate selections against imported profile IDs
        let mut valid_selections: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (pid, groups) in &bundle.selections {
            if !seen_ids.contains(pid) {
                continue;
            }
            let mut clean_groups = HashMap::new();
            for (g, n) in groups {
                if g.trim().is_empty() || n.trim().is_empty() {
                    return Err(AppError::new(
                        "BACKUP_SELECTION_INVALID",
                        "备份中的节点选择记录包含空字段，已取消导入（现有配置未受影响）",
                    ));
                }
                clean_groups.insert(g.clone(), n.clone());
            }
            if !clean_groups.is_empty() {
                valid_selections.insert(pid.clone(), clean_groups);
            }
        }

        // Capture existing YAML filenames before committing so obsolete ones can be pruned AFTER success
        let old_files: std::collections::HashSet<String> = profiles_repo::list_profiles(&self.db)?
            .into_iter()
            .map(|p| p.file_name)
            .collect();
        let new_files: std::collections::HashSet<String> =
            prepared_yamls.iter().map(|(f, _)| f.clone()).collect();

        // Stage every new YAML file to a temporary path FIRST to verify disk writability
        let mut staged: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(prepared_yamls.len());
        for (file_name, content) in &prepared_yamls {
            let dest = self.paths.profile_yaml_path(file_name);
            let tmp = dest.with_file_name(format!("{file_name}.{}.restore.tmp", Uuid::new_v4()));
            if let Err(e) = fs::write(&tmp, content.as_bytes()) {
                for (t, _) in &staged {
                    let _ = fs::remove_file(t);
                }
                return Err(AppError::with_detail(
                    "BACKUP_STAGE_WRITE_FAILED",
                    "写入临时恢复文件失败，现有配置未受影响",
                    e.to_string(),
                ));
            }
            staged.push((tmp, dest));
        }

        // Commit ALL DB changes inside ONE atomic SQLite transaction
        let selections_restored = match profiles_repo::replace_all_from_backup(
            &self.db,
            &bundle.settings,
            &prepared_records,
            &valid_selections,
        ) {
            Ok(n) => n,
            Err(e) => {
                for (t, _) in &staged {
                    let _ = fs::remove_file(t);
                }
                return Err(e);
            }
        };

        // Swap staged YAML files into place
        for (tmp, dest) in staged {
            if dest.exists() {
                let _ = fs::remove_file(&dest);
            }
            let _ = fs::rename(&tmp, &dest);
        }

        // Clean up obsolete old YAML files no longer referenced
        for old in old_files.difference(&new_files) {
            let _ = fs::remove_file(self.paths.profile_yaml_path(old));
        }

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已从完整备份恢复 {} 个订阅、{} 条节点选择与用户设置",
                prepared_records.len(),
                selections_restored
            ),
        );

        Ok(BackupImportSummary {
            profiles_restored: prepared_records.len(),
            selections_restored,
            remote_fallback_to_local,
            settings: bundle.settings,
        })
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

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, ()> {
    let s = hex.trim();
    if s.len() % 2 != 0 {
        return Err(());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let raw = s.as_bytes();
    for pair in raw.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16).ok_or(())?;
        let lo = (pair[1] as char).to_digit(16).ok_or(())?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}
