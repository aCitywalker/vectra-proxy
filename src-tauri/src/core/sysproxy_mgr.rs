use crate::database::logs_repo;
use crate::database::runtime_state_repo::{
    clear_sysproxy_backup, load_sysproxy_backup, save_sysproxy_backup, SystemProxyBackup,
    SystemProxySnapshot,
};
use crate::database::Database;
use crate::platform::windows::sysproxy::WindowsRegistryProxy;
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyStatus {
    pub enabled_by_vectra: bool,
    pub os_proxy_enabled: bool,
    pub os_proxy_server: Option<String>,
    pub os_auto_config_url: Option<String>,
    pub externally_modified: bool,
    pub has_backup: bool,
    pub backup_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RestoreOutcome {
    RestoredOriginal,
    PreservedExternalChange,
    NothingToRestore,
}

/// Manages Windows System Proxy safely with pre-modification snapshot backup,
/// strict ownership checks, WinINet instant refresh, and crash/restart recovery.
pub struct SystemProxyManager {
    db: Arc<Database>,
    reg: WindowsRegistryProxy,
    guard: Mutex<()>,
}

impl SystemProxyManager {
    pub fn new(db: Arc<Database>) -> Self {
        Self {
            db,
            reg: WindowsRegistryProxy::default(),
            guard: Mutex::new(()),
        }
    }

    pub fn with_registry(db: Arc<Database>, reg: WindowsRegistryProxy) -> Self {
        Self {
            db,
            reg,
            guard: Mutex::new(()),
        }
    }

    pub fn get_status(&self) -> AppResult<SystemProxyStatus> {
        let _lock = self.guard.lock().unwrap();
        self.inspect_status_locked()
    }

    fn inspect_status_locked(&self) -> AppResult<SystemProxyStatus> {
        let live = self.reg.read_snapshot()?;
        let backup = load_sysproxy_backup(&self.db)?;

        let (enabled_by_vectra, externally_modified, has_backup, backup_summary) = match backup {
            Some(ref b) if b.dirty => {
                let matches = live.proxy_enable
                    && live.proxy_server.as_deref() == Some(b.vectra_applied_server.as_str());
                (
                    matches,
                    !matches,
                    true,
                    Some(summarize_snapshot(&b.original)),
                )
            }
            Some(ref b) => (false, false, true, Some(summarize_snapshot(&b.original))),
            None => (false, false, false, None),
        };

        Ok(SystemProxyStatus {
            enabled_by_vectra,
            os_proxy_enabled: live.proxy_enable,
            os_proxy_server: live.proxy_server,
            os_auto_config_url: live.auto_config_url,
            externally_modified,
            has_backup,
            backup_summary,
        })
    }

    /// Enables Windows System Proxy pointing to `127.0.0.1:<port>`.
    /// Captures and persists the complete pre-Vectra snapshot before first modification,
    /// verifies read-back after writing, and rolls back automatically on failure.
    pub fn enable(&self, port: u16) -> AppResult<SystemProxyStatus> {
        let _lock = self.guard.lock().unwrap();
        let target_server = format!("127.0.0.1:{port}");
        let existing_backup = load_sysproxy_backup(&self.db)?;

        // Only capture original snapshot if Vectra does not already hold an active dirty session
        let original = match existing_backup {
            Some(ref b) if b.dirty => b.original.clone(),
            _ => self.reg.read_snapshot()?,
        };

        let backup = SystemProxyBackup {
            original: original.clone(),
            vectra_applied_server: target_server.clone(),
            dirty: true,
            updated_at: Utc::now().timestamp_millis(),
        };
        save_sysproxy_backup(&self.db, &backup)?;

        if let Err(err) = self.reg.apply_vectra_proxy(&target_server) {
            // Roll back registry & clear backup if we failed to apply
            let _ = self.reg.write_snapshot(&original);
            let _ = clear_sysproxy_backup(&self.db);
            return Err(err);
        }

        // Verify registry read-back actually reflects our setting
        let verified = self.reg.read_snapshot()?;
        if !verified.proxy_enable || verified.proxy_server.as_deref() != Some(target_server.as_str())
        {
            let _ = self.reg.write_snapshot(&original);
            let _ = clear_sysproxy_backup(&self.db);
            return Err(AppError::new(
                "SYSPROXY_VERIFY_FAILED",
                "Windows 系统代理写入校验未通过，已自动回滚原代理设置",
            ));
        }

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已开启 Windows 系统代理 ({target_server})，并备份原设置（{}）",
                summarize_snapshot(&original)
            ),
        );

        self.inspect_status_locked()
    }

    /// Restores the pre-Vectra Windows proxy snapshot ONLY if current Windows settings
    /// still match what Vectra wrote. Never clobbers user/third-party modifications.
    pub fn disable_if_owned(&self) -> AppResult<(RestoreOutcome, SystemProxyStatus)> {
        let _lock = self.guard.lock().unwrap();
        let outcome = self.restore_locked(false)?;
        let status = self.inspect_status_locked()?;
        Ok((outcome, status))
    }

    /// Explicit manual restoration triggered by the user ("恢复修改前的系统代理") or `--restore-proxy`.
    pub fn force_restore_manual(&self) -> AppResult<(RestoreOutcome, SystemProxyStatus)> {
        let _lock = self.guard.lock().unwrap();
        let outcome = self.restore_locked(true)?;
        let status = self.inspect_status_locked()?;
        Ok((outcome, status))
    }

    /// Invoked on application startup to auto-heal leftover system proxy settings from a crash
    /// or forced termination without touching externally changed settings.
    pub fn recover_on_startup(&self) -> Option<String> {
        let _lock = self.guard.lock().unwrap();
        let backup = load_sysproxy_backup(&self.db).ok()??;
        if !backup.dirty {
            return None;
        }
        match self.restore_locked(false) {
            Ok(RestoreOutcome::RestoredOriginal) => {
                let msg = format!(
                    "检测到上次异常退出遗留的系统代理配置，已自动恢复修改前的设置（{}）",
                    summarize_snapshot(&backup.original)
                );
                let _ = logs_repo::append_log(&self.db, "warning", "app", &msg);
                Some(msg)
            }
            Ok(RestoreOutcome::PreservedExternalChange) => {
                let msg = "检测到系统代理已被用户或其他软件修改，启动自愈已保留当前外部代理设置".to_string();
                let _ = logs_repo::append_log(&self.db, "info", "app", &msg);
                Some(msg)
            }
            _ => None,
        }
    }

    fn restore_locked(&self, force: bool) -> AppResult<RestoreOutcome> {
        let Some(backup) = load_sysproxy_backup(&self.db)? else {
            return Ok(RestoreOutcome::NothingToRestore);
        };

        let live = self.reg.read_snapshot()?;
        let owned_by_vectra = live.proxy_enable
            && live.proxy_server.as_deref() == Some(backup.vectra_applied_server.as_str());

        if !force && !owned_by_vectra {
            // Another app or the user modified Windows proxy during Vectra's session -> preserve it!
            clear_sysproxy_backup(&self.db)?;
            let _ = logs_repo::append_log(
                &self.db,
                "warning",
                "app",
                "检测到 Windows 系统代理已被其他程序或用户手动更改，Vectra 已放弃覆盖并保留当前系统设置",
            );
            return Ok(RestoreOutcome::PreservedExternalChange);
        }

        self.reg.write_snapshot(&backup.original)?;
        clear_sysproxy_backup(&self.db)?;

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已安全恢复修改前的 Windows 系统代理设置（{}）",
                summarize_snapshot(&backup.original)
            ),
        );

        Ok(RestoreOutcome::RestoredOriginal)
    }
}

fn summarize_snapshot(snap: &SystemProxySnapshot) -> String {
    if snap.proxy_enable {
        match &snap.proxy_server {
            Some(srv) => format!("原系统代理：{srv}"),
            None => "原系统代理：已开启".to_string(),
        }
    } else if let Some(pac) = &snap.auto_config_url {
        format!("原自动配置脚本 (PAC)：{pac}")
    } else {
        "原本未开启系统代理".to_string()
    }
}
