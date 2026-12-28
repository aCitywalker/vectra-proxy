use crate::database::Database;
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::params;
use std::collections::HashMap;

pub fn save_selection(
    db: &Database,
    profile_id: &str,
    group_name: &str,
    selected_node: &str,
) -> AppResult<()> {
    let conn = db.lock()?;
    conn.execute(
        "INSERT INTO proxy_selections (profile_id, group_name, selected_node, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(profile_id, group_name)
         DO UPDATE SET selected_node = excluded.selected_node, updated_at = excluded.updated_at",
        params![
            profile_id,
            group_name,
            selected_node,
            Utc::now().timestamp_millis()
        ],
    )
    .map_err(|e| AppError::with_detail("DB_WRITE_FAILED", "保存节点选择记录失败", e.to_string()))?;
    Ok(())
}

pub fn get_selections(db: &Database, profile_id: &str) -> AppResult<HashMap<String, String>> {
    let conn = db.lock()?;
    let mut stmt = conn
        .prepare("SELECT group_name, selected_node FROM proxy_selections WHERE profile_id = ?1")
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "读取节点选择记录失败", e.to_string()))?;

    let rows = stmt
        .query_map(params![profile_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "查询节点选择记录失败", e.to_string()))?;

    let mut map = HashMap::new();
    for r in rows {
        let (group, node) = r.map_err(|e| {
            AppError::with_detail("DB_ROW_PARSE_FAILED", "解析节点选择记录失败", e.to_string())
        })?;
        map.insert(group, node);
    }
    Ok(map)
}
