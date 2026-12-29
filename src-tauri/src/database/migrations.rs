use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::Connection;

struct Migration {
    version: i64,
    description: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        description: "Initial Vectra schema: profiles, settings, proxy_selections, runtime_state, operation_logs",
        sql: r#"
            CREATE TABLE IF NOT EXISTS profiles (
                id                TEXT PRIMARY KEY,
                name              TEXT NOT NULL,
                source_type       TEXT NOT NULL CHECK(source_type IN ('remote', 'local')),
                url_encrypted     BLOB,
                url_hash          TEXT,
                url_masked        TEXT,
                file_name         TEXT NOT NULL,
                node_count        INTEGER NOT NULL DEFAULT 0,
                proxy_groups_json TEXT NOT NULL DEFAULT '[]',
                nodes_json        TEXT NOT NULL DEFAULT '[]',
                is_active         INTEGER NOT NULL DEFAULT 0,
                status            TEXT NOT NULL DEFAULT 'idle',
                last_error        TEXT,
                updated_at        INTEGER NOT NULL,
                created_at        INTEGER NOT NULL
            );

            CREATE UNIQUE INDEX IF NOT EXISTS idx_profiles_url_hash
                ON profiles(url_hash)
                WHERE url_hash IS NOT NULL;

            CREATE TABLE IF NOT EXISTS settings (
                key        TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS proxy_selections (
                profile_id    TEXT NOT NULL,
                group_name    TEXT NOT NULL,
                selected_node TEXT NOT NULL,
                updated_at    INTEGER NOT NULL,
                PRIMARY KEY (profile_id, group_name),
                FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS runtime_state (
                key        TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS operation_logs (
                id        INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp INTEGER NOT NULL,
                level     TEXT NOT NULL,
                source    TEXT NOT NULL,
                message   TEXT NOT NULL
            );
        "#,
    },
    Migration {
        version: 2,
        description: "Track last_attempt_at separately from last successful updated_at on profiles",
        sql: r#"
            ALTER TABLE profiles ADD COLUMN last_attempt_at INTEGER;
            UPDATE profiles SET last_attempt_at = updated_at WHERE last_attempt_at IS NULL;
        "#,
    },
];

pub fn run_migrations(conn: &mut Connection) -> AppResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version     INTEGER PRIMARY KEY,
            description TEXT NOT NULL,
            applied_at  INTEGER NOT NULL
        );",
    )
    .map_err(|e| AppError::with_detail("DB_MIGRATION_INIT_FAILED", "初始化数据库迁移表失败", e.to_string()))?;

    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(|e| AppError::with_detail("DB_MIGRATION_QUERY_FAILED", "查询数据库版本失败", e.to_string()))?;

    for migration in MIGRATIONS {
        if migration.version > current_version {
            let tx = conn.transaction().map_err(|e| {
                AppError::with_detail("DB_TX_FAILED", "启动数据库迁移事务失败", e.to_string())
            })?;
            tx.execute_batch(migration.sql).map_err(|e| {
                AppError::with_detail(
                    "DB_MIGRATION_EXEC_FAILED",
                    format!("执行数据库迁移 v{} 失败", migration.version),
                    e.to_string(),
                )
            })?;
            tx.execute(
                "INSERT INTO schema_migrations (version, description, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![migration.version, migration.description, Utc::now().timestamp_millis()],
            )
            .map_err(|e| {
                AppError::with_detail("DB_MIGRATION_RECORD_FAILED", "记录数据库迁移版本失败", e.to_string())
            })?;
            tx.commit().map_err(|e| {
                AppError::with_detail("DB_TX_COMMIT_FAILED", "提交数据库迁移失败", e.to_string())
            })?;
        }
    }

    Ok(())
}
