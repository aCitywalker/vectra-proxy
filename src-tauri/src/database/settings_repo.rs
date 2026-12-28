use crate::database::models::AppSettings;
use crate::database::Database;
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};

const SETTINGS_KEY: &str = "app_settings";

pub fn load_settings(db: &Database) -> AppResult<AppSettings> {
    let conn = db.lock()?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            params![SETTINGS_KEY],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| AppError::with_detail("DB_QUERY_FAILED", "读取用户设置失败", e.to_string()))?;

    match raw {
        Some(json) => serde_json::from_str(&json)
            .map_err(|e| AppError::with_detail("SETTINGS_PARSE_FAILED", "解析本地设置数据失败", e.to_string())),
        None => Ok(AppSettings::default()),
    }
}

pub fn save_settings(db: &Database, settings: &AppSettings) -> AppResult<()> {
    settings
        .validate()
        .map_err(|msg| AppError::new("SETTINGS_INVALID", msg))?;

    let json = serde_json::to_string(settings)
        .map_err(|e| AppError::with_detail("SETTINGS_SERIALIZE_FAILED", "序列化用户设置失败", e.to_string()))?;
    let now = Utc::now().timestamp_millis();

    let conn = db.lock()?;
    conn.execute(
        "INSERT INTO settings (key, value_json, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![SETTINGS_KEY, json, now],
    )
    .map_err(|e| AppError::with_detail("DB_WRITE_FAILED", "保存用户设置失败", e.to_string()))?;

    Ok(())
}

pub fn reset_settings(db: &Database) -> AppResult<AppSettings> {
    let defaults = AppSettings::default();
    save_settings(db, &defaults)?;
    Ok(defaults)
}
