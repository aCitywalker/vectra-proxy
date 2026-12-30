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
/// - `core_dir`: User-data core directory (custom/manual core overrides & Wintun driver)
/// - `bundled_core_dir`: Application install directory (`<INSTALL_DIR>\core`), strictly separated from user data
/// - `logs_dir`: Redacted rotating application & core logs
#[derive(Debug, Clone)]
pub struct DataPaths {
    pub root: PathBuf,
    pub db_path: PathBuf,
    pub profiles_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub core_dir: PathBuf,
    pub bundled_core_dir: Option<PathBuf>,
    pub logs_dir: PathBuf,
}

impl DataPaths {
    pub fn from_root(root: impl AsRef<Path>) -> AppResult<Self> {
        Self::with_bundled_core_dir(root, None)
    }

    pub fn with_bundled_core_dir(
        root: impl AsRef<Path>,
        bundled_core_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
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
            bundled_core_dir,
            logs_dir,
        })
    }

    /// Discovers the application-managed bundled core directory next to the running executable
    /// (`<INSTALL_DIR>\core`, or dev `src-tauri/resources/core` fallback during `cargo/tauri dev`).
    pub fn detect_bundled_core_dir() -> Option<PathBuf> {
        let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let beside_exe = exe_dir.join("core");
        if beside_exe.exists() {
            return Some(beside_exe);
        }
        // Development tree fallback (`target/debug/vectra.exe` -> `src-tauri/resources/core`)
        let dev_res = exe_dir
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("resources").join("core"));
        if let Some(ref d) = dev_res {
            if d.exists() {
                return Some(d.clone());
            }
        }
        Some(beside_exe)
    }

    pub fn profile_yaml_path(&self, file_name: &str) -> PathBuf {
        self.profiles_dir.join(file_name)
    }

    fn core_binary_name() -> &'static str {
        #[cfg(target_os = "windows")]
        {
            "mihomo.exe"
        }
        #[cfg(not(target_os = "windows"))]
        {
            "mihomo"
        }
    }

    pub fn user_core_exe_path(&self) -> PathBuf {
        self.core_dir.join(Self::core_binary_name())
    }

    pub fn bundled_core_exe_path(&self) -> Option<PathBuf> {
        self.bundled_core_dir
            .as_ref()
            .map(|d| d.join(Self::core_binary_name()))
    }

    /// Resolves the active proxy core executable path and its source classification:
    /// 1. User-imported override in `%APPDATA%\app.vectra.proxy\core\mihomo.exe` (only if explicitly installed by user)
    ///    WAIT: bundled install-dir core is the primary managed default!
    ///    Specifically:
    ///    - If `<INSTALL_DIR>\core\mihomo.exe` exists -> `"bundled"` (primary managed core)
    ///    - Else if `%APPDATA%\app.vectra.proxy\core\mihomo.exe` exists -> `"user"` (fallback/manual import)
    ///    - Else -> `"missing"` (points to bundled path when configured, else user path)
    pub fn resolve_core_exe_path(&self) -> (PathBuf, &'static str) {
        if let Some(bundled) = self.bundled_core_exe_path() {
            if bundled.exists() {
                return (bundled, "bundled");
            }
            let user_exe = self.user_core_exe_path();
            if user_exe.exists() {
                return (user_exe, "user");
            }
            return (bundled, "missing");
        }
        let user_exe = self.user_core_exe_path();
        if user_exe.exists() {
            (user_exe, "user")
        } else {
            (user_exe, "missing")
        }
    }

    pub fn core_exe_path(&self) -> PathBuf {
        self.resolve_core_exe_path().0
    }

    pub fn bundled_geoip_path(&self) -> Option<PathBuf> {
        self.bundled_core_dir
            .as_ref()
            .map(|d| d.join("geoip.metadb"))
            .filter(|p| p.exists())
    }

    /// Ensures `geoip.metadb` exists in `target_dir` (e.g. `runtime/` or an ephemeral `probe-*` dir)
    /// by hard-linking or copying the bundled `geoip.metadb` so `GEOIP,CN,DIRECT` rules work
    /// completely offline on fresh Windows installations without hitting GitHub.
    pub fn ensure_geodata_in_dir(&self, target_dir: &Path) {
        let dest = target_dir.join("geoip.metadb");
        if fs::metadata(&dest).is_ok_and(|m| m.len() > 0) {
            return;
        }
        let runtime_cached = self.runtime_dir.join("geoip.metadb");
        let source = self
            .bundled_geoip_path()
            .or_else(|| {
                (target_dir != self.runtime_dir
                    && fs::metadata(&runtime_cached).is_ok_and(|m| m.len() > 0))
                .then_some(runtime_cached)
            });

        let Some(src) = source else {
            return;
        };
        let _ = fs::create_dir_all(target_dir);
        if fs::hard_link(&src, &dest).is_err() {
            let tmp = dest.with_extension("metadb.tmp");
            if fs::copy(&src, &tmp).is_ok() {
                if fs::rename(&tmp, &dest).is_err() {
                    let _ = fs::remove_file(&tmp);
                }
            }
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
