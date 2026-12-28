pub mod logs_repo;
pub mod migrations;
pub mod models;
pub mod profiles_repo;
pub mod runtime_state_repo;
pub mod selections_repo;
pub mod settings_repo;

use crate::utils::error::{AppError, AppResult};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Strict separation of local directories:
/// - `db_path`: User settings, profile metadata, selections, runtime recovery state (SQLite)
/// - `profiles_dir`: Read-only archived raw subscription YAML files (`<id>.yaml`)
/// - `runtime_dir`: Synthesized proxy-core runtime configs (`runtime.yaml`, never overwrites `profiles_dir`)
/// - `core_dir`: Independent external proxy core executable (`mihomo.exe`) & metadata
/// - `logs_dir`: Redacted rotating application & core logs
#[derive(Debug, Clone)]
pub struct DataPaths {
    pub root: PathBuf,
    pub db_path: PathBuf,
    pub profiles_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub core_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl DataPaths {
    pub fn from_root(root: impl AsRef<Path>) -> AppResult<Self> {
        let root = root.as_ref().to_path_buf();
        let profiles_dir = root.join("profiles");
        let runtime_dir = root.join("runtime");
        let core_dir = root.join("core");
        let logs_dir = root.join("logs");
        let db_path = root.join("vectra.db");

        for dir in [&root, &profiles_dir, &runtime_dir, &core_dir, &logs_dir] {
            fs::create_dir_all(dir).map_err(|e| {
                AppError::with_detail("DATA_DIR_CREATE_FAILED", "无法创建本地数据目录", e.to_string())
            })?;
        }

        Ok(Self {
            root,
            db_path,
            profiles_dir,
            runtime_dir,
            core_dir,
            logs_dir,
        })
    }

    pub fn profile_yaml_path(&self, file_name: &str) -> PathBuf {
        self.profiles_dir.join(file_name)
    }

    pub fn core_exe_path(&self) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            self.core_dir.join("mihomo.exe")
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.core_dir.join("mihomo")
        }
    }
}

/// Encapsulated SQLite database handle. Only Rust backend modules may touch SQLite.
pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(db_path: &Path) -> AppResult<Self> {
        let mut conn = Connection::open(db_path).map_err(|e| {
            AppError::with_detail("DB_OPEN_FAILED", "无法打开本地 SQLite 数据库", e.to_string())
        })?;

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| {
            AppError::with_detail("DB_PRAGMA_FAILED", "配置 SQLite 运行参数失败", e.to_string())
        })?;

        migrations::run_migrations(&mut conn)?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::new("DB_LOCK_POISONED", "本地数据库访问锁异常"))
    }
}
