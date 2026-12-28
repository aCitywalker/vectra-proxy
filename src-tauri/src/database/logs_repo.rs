use crate::database::models::OperationLogEntry;
use crate::database::Database;
use crate::utils::error::{AppError, AppResult};
use crate::utils::redact::redact_sensitive_text;
use chrono::{Local, TimeZone, Utc};
use rusqlite::params;

const MAX_STORED_LOGS: i64 = 200;

/// Persists a redacted operational log entry and prunes oldest rows beyond MAX_STORED_LOGS.
pub fn append_log(db: &Database, level: &str, source: &str, raw_message: &str) -> AppResult<()> {
    let clean_message = redact_sensitive_text(raw_message);
    let now = Utc::now().timestamp_millis();
    let conn = db.lock()?;

    conn.execute(
        "INSERT INTO operation_logs (timestamp, level, source, message) VALUES (?1, ?2, ?3, ?4)",
        params![now, level, source, clean_message],
    )
    .map_err(|e| AppError::with_detail("DB_WRITE_FAILED", "写入操作日志失败", e.to_string()))?;

    // Keep table compact
    let _ = conn.execute(
        "DELETE FROM operation_logs WHERE id NOT IN (
            SELECT id FROM operation_logs ORDER BY id DESC LIMIT ?1
        )",
        params![MAX_STORED_LOGS],
    );

    Ok(())
}

pub fn list_logs(db: &Database, limit: i64) -> AppResult<Vec<OperationLogEntry>> {
    let conn = db.lock()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, timestamp, level, source, message
             FROM operation_logs
             ORDER BY id ASC
             LIMIT ?1",
        )
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "读取运行日志失败", e.to_string()))?;

    let rows = stmt
        .query_map(params![limit], |row| {
            let ts_ms: i64 = row.get(1)?;
            let formatted = Local
                .timestamp_millis_opt(ts_ms)
                .single()
                .map(|dt| dt.format("%H:%M:%S").to_string())
                .unwrap_or_else(|| "00:00:00".to_string());
            Ok(OperationLogEntry {
                id: row.get(0)?,
                timestamp: formatted,
                level: row.get(2)?,
                source: row.get(3)?,
                message: row.get(4)?,
            })
        })
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "查询运行日志失败", e.to_string()))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(
            r.map_err(|e| AppError::with_detail("DB_ROW_PARSE_FAILED", "解析日志记录失败", e.to_string()))?,
        );
    }
    Ok(out)
}

pub fn clear_logs(db: &Database) -> AppResult<()> {
    let conn = db.lock()?;
    conn.execute("DELETE FROM operation_logs", [])
        .map_err(|e| AppError::with_detail("DB_DELETE_FAILED", "清空运行日志失败", e.to_string()))?;
    Ok(())
}
