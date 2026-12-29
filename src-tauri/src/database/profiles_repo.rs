use crate::database::models::ProfileRecord;
use crate::database::Database;
use crate::utils::error::{AppError, AppResult};
use rusqlite::{params, OptionalExtension, Row};

fn map_profile_row(row: &Row<'_>) -> rusqlite::Result<ProfileRecord> {
    Ok(ProfileRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        source_type: row.get(2)?,
        url_encrypted: row.get(3)?,
        url_hash: row.get(4)?,
        url_masked: row.get(5)?,
        file_name: row.get(6)?,
        node_count: row.get(7)?,
        proxy_groups_json: row.get(8)?,
        nodes_json: row.get(9)?,
        is_active: row.get::<_, i64>(10)? != 0,
        status: row.get(11)?,
        last_error: row.get(12)?,
        updated_at: row.get(13)?,
        last_attempt_at: row.get(14)?,
        created_at: row.get(15)?,
    })
}

const SELECT_COLUMNS: &str = "id, name, source_type, url_encrypted, url_hash, url_masked,
    file_name, node_count, proxy_groups_json, nodes_json,
    is_active, status, last_error, updated_at, last_attempt_at, created_at";

pub fn list_profiles(db: &Database) -> AppResult<Vec<ProfileRecord>> {
    let conn = db.lock()?;
    let sql = format!("SELECT {SELECT_COLUMNS} FROM profiles ORDER BY created_at DESC");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "读取订阅列表失败", e.to_string()))?;

    let rows = stmt
        .query_map([], map_profile_row)
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "查询订阅列表失败", e.to_string()))?;

    let mut items = Vec::new();
    for r in rows {
        items.push(
            r.map_err(|e| AppError::with_detail("DB_ROW_PARSE_FAILED", "解析订阅记录失败", e.to_string()))?,
        );
    }
    Ok(items)
}

pub fn get_profile(db: &Database, id: &str) -> AppResult<Option<ProfileRecord>> {
    let conn = db.lock()?;
    let sql = format!("SELECT {SELECT_COLUMNS} FROM profiles WHERE id = ?1");
    conn.query_row(&sql, params![id], map_profile_row)
        .optional()
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "查询订阅详情失败", e.to_string()))
}

pub fn exists_by_url_hash(db: &Database, url_hash: &str, exclude_id: Option<&str>) -> AppResult<bool> {
    let conn = db.lock()?;
    let count: i64 = match exclude_id {
        Some(eid) => conn
            .query_row(
                "SELECT COUNT(1) FROM profiles WHERE url_hash = ?1 AND id != ?2",
                params![url_hash, eid],
                |r| r.get(0),
            )
            .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "校验重复订阅失败", e.to_string()))?,
        None => conn
            .query_row(
                "SELECT COUNT(1) FROM profiles WHERE url_hash = ?1",
                params![url_hash],
                |r| r.get(0),
            )
            .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "校验重复订阅失败", e.to_string()))?,
    };
    Ok(count > 0)
}

pub fn insert_profile(db: &Database, record: &ProfileRecord) -> AppResult<()> {
    let mut conn = db.lock()?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::with_detail("DB_TX_FAILED", "启动写入事务失败", e.to_string()))?;

    if record.is_active {
        tx.execute("UPDATE profiles SET is_active = 0", [])
            .map_err(|e| AppError::with_detail("DB_WRITE_FAILED", "更新激活状态失败", e.to_string()))?;
    }

    tx.execute(
        "INSERT INTO profiles (
            id, name, source_type, url_encrypted, url_hash, url_masked,
            file_name, node_count, proxy_groups_json, nodes_json,
            is_active, status, last_error, updated_at, last_attempt_at, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            record.id,
            record.name,
            record.source_type,
            record.url_encrypted,
            record.url_hash,
            record.url_masked,
            record.file_name,
            record.node_count,
            record.proxy_groups_json,
            record.nodes_json,
            if record.is_active { 1 } else { 0 },
            record.status,
            record.last_error,
            record.updated_at,
            record.last_attempt_at,
            record.created_at,
        ],
    )
    .map_err(|e| AppError::with_detail("DB_INSERT_FAILED", "保存新订阅到数据库失败", e.to_string()))?;

    tx.commit()
        .map_err(|e| AppError::with_detail("DB_TX_COMMIT_FAILED", "提交订阅写入事务失败", e.to_string()))?;
    Ok(())
}

pub fn update_profile_metadata(
    db: &Database,
    id: &str,
    name: &str,
    url_encrypted: Option<Vec<u8>>,
    url_hash: Option<String>,
    url_masked: Option<String>,
) -> AppResult<()> {
    let mut conn = db.lock()?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::with_detail("DB_TX_FAILED", "启动编辑事务失败", e.to_string()))?;

    let affected = if url_encrypted.is_some() {
        tx.execute(
            "UPDATE profiles
             SET name = ?1, url_encrypted = ?2, url_hash = ?3, url_masked = ?4
             WHERE id = ?5",
            params![name, url_encrypted, url_hash, url_masked, id],
        )
    } else {
        tx.execute(
            "UPDATE profiles SET name = ?1 WHERE id = ?2",
            params![name, id],
        )
    }
    .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "更新订阅信息失败", e.to_string()))?;

    if affected == 0 {
        return Err(AppError::new("PROFILE_NOT_FOUND", "未找到要编辑的订阅"));
    }

    tx.commit()
        .map_err(|e| AppError::with_detail("DB_TX_COMMIT_FAILED", "提交订阅编辑事务失败", e.to_string()))?;
    Ok(())
}

/// Commits refreshed subscription metadata inside a transaction only AFTER download,
/// YAML validation, and atomic file replacement have all succeeded.
pub fn commit_profile_refresh(
    db: &Database,
    id: &str,
    node_count: i64,
    proxy_groups_json: &str,
    nodes_json: &str,
    updated_at: i64,
) -> AppResult<()> {
    let mut conn = db.lock()?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::with_detail("DB_TX_FAILED", "启动订阅更新事务失败", e.to_string()))?;

    let affected = tx
        .execute(
            "UPDATE profiles
             SET node_count = ?1, proxy_groups_json = ?2, nodes_json = ?3,
                 status = 'success', last_error = NULL, updated_at = ?4, last_attempt_at = ?4
             WHERE id = ?5",
            params![node_count, proxy_groups_json, nodes_json, updated_at, id],
        )
        .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "写入订阅更新结果失败", e.to_string()))?;

    if affected == 0 {
        return Err(AppError::new("PROFILE_NOT_FOUND", "订阅不存在，无法更新"));
    }

    tx.commit()
        .map_err(|e| AppError::with_detail("DB_TX_COMMIT_FAILED", "提交订阅更新事务失败", e.to_string()))?;
    Ok(())
}

/// Marks a profile as currently updating without modifying its last successful `updated_at`
/// or existing valid config metadata.
pub fn mark_profile_updating(db: &Database, id: &str) -> AppResult<()> {
    let conn = db.lock()?;
    conn.execute(
        "UPDATE profiles SET status = 'updating' WHERE id = ?1",
        params![id],
    )
    .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "标记订阅更新中状态失败", e.to_string()))?;
    Ok(())
}

/// Resets any stale `updating` profile statuses left behind by an unexpected app crash or exit.
pub fn reset_stale_updating_statuses(db: &Database) -> AppResult<usize> {
    let conn = db.lock()?;
    let affected = conn
        .execute(
            "UPDATE profiles
             SET status = CASE WHEN last_error IS NOT NULL THEN 'error' ELSE 'idle' END
             WHERE status = 'updating'",
            [],
        )
        .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "清理遗留更新状态失败", e.to_string()))?;
    Ok(affected)
}

/// Records an update failure WITHOUT touching existing node_count, parsed groups,
/// last successful `updated_at`, or YAML file. Only updates `status`, `last_error`, and `last_attempt_at`.
pub fn mark_profile_error(db: &Database, id: &str, error_msg: &str) -> AppResult<()> {
    let conn = db.lock()?;
    let now = chrono::Utc::now().timestamp_millis();
    conn.execute(
        "UPDATE profiles SET status = 'error', last_error = ?1, last_attempt_at = ?2 WHERE id = ?3",
        params![error_msg, now, id],
    )
    .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "记录订阅错误状态失败", e.to_string()))?;
    Ok(())
}

pub fn set_active_profile(db: &Database, id: &str) -> AppResult<()> {
    let mut conn = db.lock()?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::with_detail("DB_TX_FAILED", "启动切换配置事务失败", e.to_string()))?;

    let exists: i64 = tx
        .query_row("SELECT COUNT(1) FROM profiles WHERE id = ?1", params![id], |r| r.get(0))
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "检查配置是否存在失败", e.to_string()))?;
    if exists == 0 {
        return Err(AppError::new("PROFILE_NOT_FOUND", "指定的订阅配置不存在"));
    }

    tx.execute("UPDATE profiles SET is_active = 0", [])
        .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "重置激活配置失败", e.to_string()))?;
    tx.execute("UPDATE profiles SET is_active = 1 WHERE id = ?1", params![id])
        .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "设置当前配置失败", e.to_string()))?;

    tx.commit()
        .map_err(|e| AppError::with_detail("DB_TX_COMMIT_FAILED", "提交配置切换事务失败", e.to_string()))?;
    Ok(())
}

/// Deletes a profile and automatically promotes the newest remaining profile if the deleted one was active.
/// Returns the deleted record so the caller can remove its archived YAML file.
pub fn delete_profile(db: &Database, id: &str) -> AppResult<ProfileRecord> {
    let mut conn = db.lock()?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::with_detail("DB_TX_FAILED", "启动删除订阅事务失败", e.to_string()))?;

    let sql = format!("SELECT {SELECT_COLUMNS} FROM profiles WHERE id = ?1");
    let existing = tx
        .query_row(&sql, params![id], map_profile_row)
        .optional()
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "查询待删除订阅失败", e.to_string()))?
        .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到要删除的订阅"))?;

    tx.execute("DELETE FROM profiles WHERE id = ?1", params![id])
        .map_err(|e| AppError::with_detail("DB_DELETE_FAILED", "删除订阅记录失败", e.to_string()))?;

    if existing.is_active {
        if let Some(next_id) = tx
            .query_row(
                "SELECT id FROM profiles ORDER BY created_at DESC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "查找备选配置失败", e.to_string()))?
        {
            tx.execute(
                "UPDATE profiles SET is_active = 1 WHERE id = ?1",
                params![next_id],
            )
            .map_err(|e| AppError::with_detail("DB_UPDATE_FAILED", "自动切换激活配置失败", e.to_string()))?;
        }
    }

    tx.commit()
        .map_err(|e| AppError::with_detail("DB_TX_COMMIT_FAILED", "提交删除订阅事务失败", e.to_string()))?;

    Ok(existing)
}

/// Atomically replaces settings, profiles, and proxy_selections inside ONE SQLite transaction.
/// If any statement fails, SQLite rolls back automatically leaving existing data untouched.
pub fn replace_all_from_backup(
    db: &Database,
    settings: &crate::database::models::AppSettings,
    profiles: &[ProfileRecord],
    selections: &std::collections::HashMap<String, std::collections::HashMap<String, String>>,
) -> AppResult<usize> {
    let settings_json = serde_json::to_string(settings).map_err(|e| {
        AppError::with_detail("BACKUP_SETTINGS_SER_FAILED", "序列化备份设置失败", e.to_string())
    })?;
    let now = chrono::Utc::now().timestamp_millis();

    let mut conn = db.lock()?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::with_detail("DB_TX_FAILED", "启动备份恢复事务失败", e.to_string()))?;

    tx.execute(
        "INSERT INTO settings (key, value_json, updated_at)
         VALUES ('app_settings', ?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![settings_json, now],
    )
    .map_err(|e| AppError::with_detail("DB_WRITE_FAILED", "恢复用户设置失败", e.to_string()))?;

    tx.execute("DELETE FROM proxy_selections", [])
        .map_err(|e| AppError::with_detail("DB_DELETE_FAILED", "清理旧节点选择记录失败", e.to_string()))?;
    tx.execute("DELETE FROM profiles", [])
        .map_err(|e| AppError::with_detail("DB_DELETE_FAILED", "清理旧订阅记录失败", e.to_string()))?;

    for record in profiles {
        tx.execute(
            "INSERT INTO profiles (
                id, name, source_type, url_encrypted, url_hash, url_masked,
                file_name, node_count, proxy_groups_json, nodes_json,
                is_active, status, last_error, updated_at, last_attempt_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                record.id,
                record.name,
                record.source_type,
                record.url_encrypted,
                record.url_hash,
                record.url_masked,
                record.file_name,
                record.node_count,
                record.proxy_groups_json,
                record.nodes_json,
                if record.is_active { 1 } else { 0 },
                record.status,
                record.last_error,
                record.updated_at,
                record.last_attempt_at,
                record.created_at,
            ],
        )
        .map_err(|e| AppError::with_detail("DB_INSERT_FAILED", "恢复订阅记录失败", e.to_string()))?;
    }

    let mut sel_count = 0usize;
    for (profile_id, group_map) in selections {
        for (group_name, selected_node) in group_map {
            tx.execute(
                "INSERT INTO proxy_selections (profile_id, group_name, selected_node, updated_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![profile_id, group_name, selected_node, now],
            )
            .map_err(|e| {
                AppError::with_detail("DB_INSERT_FAILED", "恢复节点选择记录失败", e.to_string())
            })?;
            sel_count += 1;
        }
    }

    tx.commit()
        .map_err(|e| AppError::with_detail("DB_TX_COMMIT_FAILED", "提交备份恢复事务失败", e.to_string()))?;
    Ok(sel_count)
}
