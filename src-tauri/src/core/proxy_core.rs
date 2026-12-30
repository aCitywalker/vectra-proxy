use crate::config::manager::ConfigManager;
use crate::core::auto_selector::{
    evaluate_best_node, AutoSelectError, ProfileSelectionSnapshot, DELAY_EXPIRY_MS,
};
use crate::core::delay_tester::{
    DelayEventCallback, DelayTestManager, LiveApiLookup, ProfileDelayTaskSnapshot,
};
use crate::core::sysproxy_mgr::{RestoreOutcome, SystemProxyManager, SystemProxyStatus};
use crate::database::logs_repo;
use crate::database::runtime_state_repo::{
    add_history_traffic, get_or_create_api_secret, load_all_selection_modes, load_history_traffic,
    remove_profile_selection_mode, save_profile_selection_mode, PersistedProfileSelectionMode,
};
use crate::database::{DataPaths, Database};
use crate::platform::SecretStore;
use crate::proxy::api_client::{DelayTestResult, MihomoApiClient};
use crate::proxy::installer::{
    download_and_install_official, inspect_installed_core_fast, install_from_local_file,
    verify_and_cache_core, CoreInstallInfo,
};
use crate::proxy::process::{CoreLogLine, LogCallback, MihomoProcessManager};
use crate::proxy::runtime_config::RuntimeConfigBuilder;
use crate::utils::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{watch, Mutex as AsyncMutex};

#[cfg(target_os = "windows")]
use crate::platform::windows::tun::{
    cleanup_stale_vectra_tun_phantom, detect_conflicting_vpn_adapters, download_and_install_wintun,
    inspect_tun_environment, is_elevated_admin, relaunch_as_admin, stage_wintun_for_runtime,
    verify_vectra_tun_adapter_exists, TunEnvironmentInfo,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConnectionStatus {
    Disconnected,
    Starting,
    Connected,
    Stopping,
    Error,
}

/// Complete, real-source-of-truth runtime snapshot clearly separating:
/// 1. `core_running` (Mihomo process alive)
/// 2. `local_proxy_ready` (local 127.0.0.1:<mixed_port> verified listening)
/// 3. `system_proxy_enabled` (Windows registry Internet Settings owned by Vectra)
/// 4. `tun_enabled` (Wintun virtual adapter `Vectra` verified created & active)
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionStateSnapshot {
    pub status: ConnectionStatus,
    pub core_running: bool,
    pub local_proxy_ready: bool,
    pub system_proxy_enabled: bool,
    pub system_proxy_external: bool,
    pub tun_enabled: bool,
    pub core_pid: Option<u32>,
    pub core_version: Option<String>,
    pub mixed_port: Option<u16>,
    pub controller_port: Option<u16>,
    pub active_profile_id: Option<String>,
    pub active_profile_name: Option<String>,
    pub active_node: Option<String>,
    pub active_node_delay_ms: Option<u32>,
    pub selection_mode: String,
    pub mode: String,
    pub connected_since: Option<i64>,
    pub error: Option<String>,
    pub recovery_notice: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficEventPayload {
    pub up_speed: u64,
    pub down_speed: u64,
    pub session_up: u64,
    pub session_down: u64,
    pub history_up: u64,
    pub history_down: u64,
    pub ws_connected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveProxyNode {
    pub name: String,
    pub protocol: String,
    pub alive: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveProxyGroup {
    pub name: String,
    pub group_type: String,
    pub selected: String,
    pub nodes: Vec<LiveProxyNode>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveConnectionItem {
    pub id: String,
    pub target: String,
    pub network: String,
    pub chains: Vec<String>,
    pub proxy_node: String,
    pub rule: String,
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub started_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveConnectionsSnapshot {
    pub download_total: u64,
    pub upload_total: u64,
    pub connections: Vec<LiveConnectionItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRuleItem {
    pub id: usize,
    pub rule_type: String,
    pub payload: String,
    pub target: String,
}

pub trait CoreEventSink: Send + Sync {
    fn emit_state(&self, state: &ConnectionStateSnapshot);
    fn emit_traffic(&self, traffic: &TrafficEventPayload);
    fn emit_log(&self, log: &CoreLogLine);
    fn emit_delay_update(&self, _snapshot: &ProfileDelayTaskSnapshot) {}
    fn emit_selection_changed(&self, _snapshot: &ProfileSelectionSnapshot) {}
}

pub struct NoopEventSink;
impl CoreEventSink for NoopEventSink {
    fn emit_state(&self, _state: &ConnectionStateSnapshot) {}
    fn emit_traffic(&self, _traffic: &TrafficEventPayload) {}
    fn emit_log(&self, _log: &CoreLogLine) {}
}

struct ActiveSession {
    api: MihomoApiClient,
    controller_port: u16,
    mixed_port: u16,
    profile_id: String,
    tun_active: bool,
    bg_cancel_tx: watch::Sender<bool>,
    bg_task: Option<tokio::task::JoinHandle<()>>,
}

/// Central runtime orchestrator coordinating `ConfigManager`, `RuntimeConfigBuilder`,
/// `MihomoProcessManager`, `MihomoApiClient`, `SystemProxyManager`, and verified TUN mode.
pub struct ProxyCore {
    db: Arc<Database>,
    paths: DataPaths,
    secrets: Arc<dyn SecretStore>,
    config_mgr: Arc<ConfigManager>,
    process_mgr: Arc<MihomoProcessManager>,
    sysproxy_mgr: Arc<SystemProxyManager>,
    delay_tester: Arc<DelayTestManager>,
    selection_modes: Arc<Mutex<HashMap<String, PersistedProfileSelectionMode>>>,
    selection_runtime: Arc<Mutex<HashMap<String, ProfileSelectionSnapshot>>>,
    selection_generations: Arc<Mutex<HashMap<String, u64>>>,
    sink: Arc<dyn CoreEventSink>,
    state: Arc<Mutex<ConnectionStateSnapshot>>,
    session_traffic: Arc<Mutex<(u64, u64)>>,
    session: Arc<AsyncMutex<Option<ActiveSession>>>,
    op_lock: AsyncMutex<()>,
}

impl ProxyCore {
    pub fn new(
        db: Arc<Database>,
        paths: DataPaths,
        secrets: Arc<dyn SecretStore>,
        config_mgr: Arc<ConfigManager>,
        sink: Arc<dyn CoreEventSink>,
    ) -> Arc<Self> {
        let sysproxy_mgr = Arc::new(SystemProxyManager::new(Arc::clone(&db)));
        Self::with_sysproxy_manager(db, paths, secrets, config_mgr, sysproxy_mgr, sink)
    }

    pub fn with_sysproxy_manager(
        db: Arc<Database>,
        paths: DataPaths,
        secrets: Arc<dyn SecretStore>,
        config_mgr: Arc<ConfigManager>,
        sysproxy_mgr: Arc<SystemProxyManager>,
        sink: Arc<dyn CoreEventSink>,
    ) -> Arc<Self> {
        let process_mgr = Arc::new(MihomoProcessManager::new(Arc::clone(&db), paths.clone()));
        let sink_for_log = Arc::clone(&sink);
        let log_cb: LogCallback = Arc::new(move |entry| {
            sink_for_log.emit_log(&entry);
        });
        process_mgr.set_log_callback(log_cb);

        // 1. Safe stale-process cleanup (strictly scoped to Vectra's own exe path)
        process_mgr.cleanup_stale_process();

        // 2. Startup system proxy auto-healing for previous abnormal exits
        let recovery_notice = sysproxy_mgr.recover_on_startup();

        // 3. Fast (<1ms) startup fingerprint check — NEVER blocks cold startup hashing 64MB synchronously!
        let (fast_core_info, needs_reverify) = inspect_installed_core_fast(&db, &paths);
        let sysproxy_status = sysproxy_mgr.get_status().ok();

        let initial_mode = config_mgr
            .get_settings()
            .map(|s| s.proxy_mode)
            .unwrap_or_else(|_| "rule".to_string());

        let persisted_modes = load_all_selection_modes(&db).unwrap_or_default();
        let initial_selection_mode = config_mgr
            .list_profiles()
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.is_active))
            .map(|p| {
                if let Some(m) = persisted_modes.get(&p.id) {
                    m.mode.clone()
                } else if config_mgr
                    .get_proxy_selections(&p.id)
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
                {
                    "manual".to_string()
                } else {
                    "auto".to_string()
                }
            })
            .unwrap_or_else(|| "auto".to_string());

        let initial_state = ConnectionStateSnapshot {
            status: ConnectionStatus::Disconnected,
            core_running: false,
            local_proxy_ready: false,
            system_proxy_enabled: sysproxy_status
                .as_ref()
                .map(|s| s.enabled_by_vectra)
                .unwrap_or(false),
            system_proxy_external: sysproxy_status
                .as_ref()
                .map(|s| s.externally_modified)
                .unwrap_or(false),
            tun_enabled: false,
            core_pid: None,
            core_version: fast_core_info.version,
            mixed_port: None,
            controller_port: None,
            active_profile_id: None,
            active_profile_name: None,
            active_node: None,
            active_node_delay_ms: None,
            selection_mode: initial_selection_mode,
            mode: initial_mode,
            connected_since: None,
            error: None,
            recovery_notice,
        };

        let session = Arc::new(AsyncMutex::new(None::<ActiveSession>));
        let sink_for_delay = Arc::clone(&sink);
        let delay_cb: DelayEventCallback = Arc::new(move |snap| {
            sink_for_delay.emit_delay_update(snap);
        });
        let session_for_delay = Arc::clone(&session);
        let lookup_live_api: LiveApiLookup = Arc::new(move |profile_id: &str| {
            let sess = Arc::clone(&session_for_delay);
            let pid = profile_id.to_string();
            Box::pin(async move {
                let guard = sess.lock().await;
                guard
                    .as_ref()
                    .filter(|s| s.profile_id == pid)
                    .map(|s| s.api.clone())
            })
        });
        let delay_tester =
            DelayTestManager::new(Arc::clone(&db), paths.clone(), delay_cb, lookup_live_api);

        let core = Arc::new(Self {
            db,
            paths,
            secrets,
            config_mgr,
            process_mgr,
            sysproxy_mgr,
            delay_tester: Arc::clone(&delay_tester),
            selection_modes: Arc::new(Mutex::new(persisted_modes)),
            selection_runtime: Arc::new(Mutex::new(HashMap::new())),
            selection_generations: Arc::new(Mutex::new(HashMap::new())),
            sink,
            state: Arc::new(Mutex::new(initial_state)),
            session_traffic: Arc::new(Mutex::new((0, 0))),
            session,
            op_lock: AsyncMutex::new(()),
        });

        // Wire once-per-batch auto-selection evaluation (using Weak<ProxyCore> to avoid ref cycles)
        let weak_core = Arc::downgrade(&core);
        delay_tester.set_batch_complete_callback(Arc::new(move |profile_id: String| {
            if let Some(strong_core) = weak_core.upgrade() {
                tokio::spawn(async move {
                    let _ = strong_core.on_delay_batch_completed(&profile_id).await;
                });
            }
        }));

        // If binary exists without a matching cached fingerprint (first run or file changed),
        // trigger non-blocking asynchronous SHA-256 verification right away!
        if needs_reverify {
            let core_bg = Arc::clone(&core);
            std::thread::spawn(move || {
                if let Ok(verified) = verify_and_cache_core(&core_bg.db, &core_bg.paths) {
                    core_bg.update_state(|s| {
                        s.core_version = verified.version.clone();
                    });
                }
            });
        }

        core
    }

    pub fn get_state(&self) -> ConnectionStateSnapshot {
        // Refresh live Windows system proxy status cleanly on read
        if let Ok(sp) = self.sysproxy_mgr.get_status() {
            let mut guard = self.state.lock().unwrap();
            guard.system_proxy_enabled = sp.enabled_by_vectra;
            guard.system_proxy_external = sp.externally_modified;
            return guard.clone();
        }
        self.state.lock().unwrap().clone()
    }

    pub fn get_core_install_info(&self) -> CoreInstallInfo {
        // Full verified lookup when user explicitly opens Settings / checks core info
        match verify_and_cache_core(&self.db, &self.paths) {
            Ok(info) => info,
            Err(err) => {
                let mut fallback = inspect_installed_core_fast(&self.db, &self.paths).0;
                fallback.integrity_verified = false;
                fallback.integrity_error = Some(err.message);
                fallback
            }
        }
    }

    pub async fn install_official_core(&self) -> AppResult<CoreInstallInfo> {
        if self.process_mgr.is_running().await {
            return Err(AppError::new(
                "CORE_BUSY",
                "请先断开代理并停止当前内核运行，再安装或更新内核",
            ));
        }
        let info = download_and_install_official(&self.db, &self.paths).await?;
        self.update_state(|s| {
            s.core_version = info.version.clone();
        });
        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已下载并通过 SHA-256 校验安装官方代理内核 {}",
                info.version.as_deref().unwrap_or("unknown")
            ),
        );
        Ok(info)
    }

    pub async fn install_local_core(&self, src_path: &Path) -> AppResult<CoreInstallInfo> {
        if self.process_mgr.is_running().await {
            return Err(AppError::new(
                "CORE_BUSY",
                "请先断开代理并停止当前内核运行，再替换内核文件",
            ));
        }
        let info = install_from_local_file(&self.db, &self.paths, src_path)?;
        self.update_state(|s| {
            s.core_version = info.version.clone();
        });
        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "已手动导入并验证代理内核 {}",
                info.version.as_deref().unwrap_or("unknown")
            ),
        );
        Ok(info)
    }

    pub fn get_core_logs(&self) -> Vec<CoreLogLine> {
        self.process_mgr.get_logs()
    }

    pub fn clear_core_logs(&self) {
        self.process_mgr.clear_logs();
    }

    pub fn get_traffic_snapshot(&self) -> TrafficEventPayload {
        let (session_up, session_down) = *self.session_traffic.lock().unwrap();
        let hist = load_history_traffic(&self.db).unwrap_or_default();
        TrafficEventPayload {
            up_speed: 0,
            down_speed: 0,
            session_up,
            session_down,
            history_up: hist.total_up.saturating_add(session_up),
            history_down: hist.total_down.saturating_add(session_down),
            ws_connected: self.get_state().status == ConnectionStatus::Connected,
        }
    }

    pub fn check_active_config(&self) -> AppResult<String> {
        let inputs = self.config_mgr.get_active_runtime_inputs()?;
        let secret = get_or_create_api_secret(&self.db, self.secrets.as_ref())?;
        let controller_port = find_free_loopback_port(19090)?;
        self.paths.ensure_geodata_in_dir(&self.paths.runtime_dir);
        let built = RuntimeConfigBuilder::build(&inputs, controller_port, &secret, false)?;
        RuntimeConfigBuilder::validate_with_mihomo(
            &self.paths.core_exe_path(),
            &self.paths.runtime_dir,
            &built.runtime_yaml_path,
        )
    }

    // --- System Proxy Independent Controls (Phase 4 Part 1) ---

    pub fn get_system_proxy_status(&self) -> AppResult<SystemProxyStatus> {
        self.sysproxy_mgr.get_status()
    }

    pub async fn set_system_proxy_enabled(&self, enabled: bool) -> AppResult<SystemProxyStatus> {
        // Persist user's preference in SQLite settings
        let mut settings = self.config_mgr.get_settings()?;
        settings.system_proxy = enabled;
        self.config_mgr.update_settings(settings.clone())?;

        if enabled {
            let mixed_port = self
                .session
                .lock()
                .await
                .as_ref()
                .map(|s| s.mixed_port)
                .ok_or_else(|| {
                    AppError::new(
                        "SYSPROXY_REQUIRES_CORE",
                        "请先在首页启动代理内核，再开启 Windows 系统代理（避免指向未监听端口导致断网）",
                    )
                })?;
            let status = self.sysproxy_mgr.enable(mixed_port)?;
            self.update_state(|s| {
                s.system_proxy_enabled = status.enabled_by_vectra;
                s.system_proxy_external = status.externally_modified;
            });
            Ok(status)
        } else {
            let (_outcome, status) = self.sysproxy_mgr.disable_if_owned()?;
            self.update_state(|s| {
                s.system_proxy_enabled = status.enabled_by_vectra;
                s.system_proxy_external = status.externally_modified;
            });
            Ok(status)
        }
    }

    pub fn restore_system_proxy_manual(&self) -> AppResult<(RestoreOutcome, SystemProxyStatus)> {
        let (outcome, status) = self.sysproxy_mgr.force_restore_manual()?;
        self.update_state(|s| {
            s.system_proxy_enabled = status.enabled_by_vectra;
            s.system_proxy_external = status.externally_modified;
        });
        Ok((outcome, status))
    }

    // --- TUN Mode Controls (Phase 4 Part 4) ---

    #[cfg(target_os = "windows")]
    pub fn get_tun_environment(&self) -> TunEnvironmentInfo {
        inspect_tun_environment(&self.paths)
    }

    #[cfg(target_os = "windows")]
    pub async fn install_wintun(&self) -> AppResult<TunEnvironmentInfo> {
        let info = download_and_install_wintun(&self.paths).await?;
        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!("已下载并通过 SHA-256 校验安装官方 Wintun {} 驱动库", info.wintun_version),
        );
        Ok(info)
    }

    #[cfg(target_os = "windows")]
    pub fn request_admin_relaunch(&self) -> AppResult<()> {
        relaunch_as_admin()
    }

    /// Toggles TUN mode with strict prerequisite verification (Admin + Wintun + Conflict Check)
    /// and automatic rollback to previous non-TUN state if virtual adapter creation fails.
    pub async fn set_tun_mode_enabled(
        self: &Arc<Self>,
        enabled: bool,
    ) -> AppResult<ConnectionStateSnapshot> {
        if !enabled {
            let mut settings = self.config_mgr.get_settings()?;
            settings.tun_mode = false;
            self.config_mgr.update_settings(settings)?;

            if self.get_state().status == ConnectionStatus::Connected {
                return self.restart().await;
            }
            self.update_state(|s| s.tun_enabled = false);
            return Ok(self.get_state());
        }

        // Strict pre-checks BEFORE persisting or claiming TUN enabled
        #[cfg(target_os = "windows")]
        {
            if !is_elevated_admin() {
                return Err(AppError::new(
                    "TUN_REQUIRES_ADMIN",
                    "开启 TUN 虚拟网卡模式需要 Windows 管理员权限，请点击「以管理员身份重启」后再试",
                ));
            }
            stage_wintun_for_runtime(&self.paths)?;
            let conflicts = detect_conflicting_vpn_adapters();
            if !conflicts.is_empty() {
                return Err(AppError::with_detail(
                    "TUN_VPN_CONFLICT",
                    format!(
                        "检测到可能冲突的 VPN/虚拟网卡（{}），请先关闭其他 VPN 客户端后再开启 TUN 模式",
                        conflicts.join(", ")
                    ),
                    conflicts.join(", "),
                ));
            }
        }

        let mut settings = self.config_mgr.get_settings()?;
        let prev_tun = settings.tun_mode;
        settings.tun_mode = true;
        self.config_mgr.update_settings(settings)?;

        if self.get_state().status == ConnectionStatus::Connected {
            match self.restart().await {
                Ok(snap) if snap.tun_enabled => Ok(snap),
                Ok(_) => {
                    // Roll back cleanly if TUN adapter did not come online
                    let mut revert = self.config_mgr.get_settings()?;
                    revert.tun_mode = prev_tun;
                    let _ = self.config_mgr.update_settings(revert);
                    let _ = self.restart().await;
                    Err(AppError::new(
                        "TUN_ADAPTER_VERIFY_FAILED",
                        "未检测到 Vectra TUN 虚拟网卡生效，已自动回滚关闭 TUN 模式",
                    ))
                }
                Err(e) => {
                    // Roll back cleanly on startup failure
                    let mut revert = self.config_mgr.get_settings()?;
                    revert.tun_mode = prev_tun;
                    let _ = self.config_mgr.update_settings(revert);
                    let _ = self.connect().await;
                    Err(AppError::with_detail(
                        "TUN_ENABLE_ROLLBACK",
                        format!("开启 TUN 模式失败，已自动回滚：{}", e.message),
                        e.detail.unwrap_or_default(),
                    ))
                }
            }
        } else {
            Ok(self.get_state())
        }
    }

    // --- Full Verified Connection Flow ---

    pub async fn connect(self: &Arc<Self>) -> AppResult<ConnectionStateSnapshot> {
        let _op = self.op_lock.lock().await;
        self.connect_inner().await
    }

    async fn connect_inner(self: &Arc<Self>) -> AppResult<ConnectionStateSnapshot> {
        if self.get_state().status == ConnectionStatus::Connected
            && self.process_mgr.is_running().await
        {
            return Ok(self.get_state());
        }

        // 1. Verify Mihomo binary integrity (fast cache hit if unchanged; full SHA-256 if changed)
        let core_info = match verify_and_cache_core(&self.db, &self.paths) {
            Ok(info) => info,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };
        if !core_info.installed || !core_info.integrity_verified {
            let err = AppError::new(
                "CORE_NOT_INSTALLED",
                core_info.integrity_error.unwrap_or_else(|| {
                    "未找到可用的内置代理内核（mihomo.exe 可能缺失或损坏），请重新安装 Vectra 或在设置页手动导入内核".to_string()
                }),
            );
            self.set_error(&err.message);
            return Err(err);
        }

        // 2. Fetch active profile & settings
        let inputs = match self.config_mgr.get_active_runtime_inputs() {
            Ok(v) => v,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        // 3. Determine whether TUN should be enabled (strictly gated by Admin + Wintun + no conflicts)
        let mut requested_tun = inputs.settings.tun_mode;
        if requested_tun {
            #[cfg(target_os = "windows")]
            {
                if !is_elevated_admin() {
                    let mut revert = inputs.settings.clone();
                    revert.tun_mode = false;
                    let _ = self.config_mgr.update_settings(revert);
                    requested_tun = false;
                    let _ = logs_repo::append_log(
                        &self.db,
                        "warning",
                        "app",
                        "当前非管理员权限，已自动回退关闭 TUN 模式并以标准代理模式启动",
                    );
                } else if let Err(e) = stage_wintun_for_runtime(&self.paths) {
                    let mut revert = inputs.settings.clone();
                    revert.tun_mode = false;
                    let _ = self.config_mgr.update_settings(revert);
                    self.set_error(&e.message);
                    return Err(e);
                } else {
                    let conflicts = detect_conflicting_vpn_adapters();
                    if !conflicts.is_empty() {
                        let msg = format!(
                            "检测到冲突的 VPN 网卡（{}），已阻止开启 TUN 并自动回滚",
                            conflicts.join(", ")
                        );
                        let mut revert = inputs.settings.clone();
                        revert.tun_mode = false;
                        let _ = self.config_mgr.update_settings(revert);
                        self.set_error(&msg);
                        return Err(AppError::new("TUN_VPN_CONFLICT", msg));
                    }
                }
            }
        }

        // 4. Check local proxy port availability
        let mixed_port = inputs.settings.mixed_port;
        if let Err(e) = ensure_loopback_port_available(mixed_port) {
            self.set_error(&e.message);
            return Err(e);
        }

        let controller_port = match find_free_loopback_port(19090) {
            Ok(p) => p,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        self.update_state(|s| {
            s.status = ConnectionStatus::Starting;
            s.error = None;
            s.active_profile_id = Some(inputs.profile_id.clone());
            s.active_profile_name = Some(inputs.profile_name.clone());
            s.mode = inputs.settings.proxy_mode.clone();
        });

        // 5. Build isolated runtime.yaml
        let api_secret = match get_or_create_api_secret(&self.db, self.secrets.as_ref()) {
            Ok(sec) => sec,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        let built =
            match RuntimeConfigBuilder::build(&inputs, controller_port, &api_secret, requested_tun)
            {
                Ok(b) => b,
                Err(e) => {
                    self.set_error(&e.message);
                    return Err(e);
                }
            };

        for notice in &built.conflict_notices {
            let _ = logs_repo::append_log(&self.db, "info", "app", notice);
        }

        // 6. Ensure bundled geoip.metadb is present offline & run Mihomo pre-flight check (`-t`)
        self.paths.ensure_geodata_in_dir(&self.paths.runtime_dir);
        if let Err(e) = RuntimeConfigBuilder::validate_with_mihomo(
            &self.paths.core_exe_path(),
            &self.paths.runtime_dir,
            &built.runtime_yaml_path,
        ) {
            self.set_error(&e.message);
            return Err(e);
        }

        // 6.5 Clean any stale Vectra phantom Wintun PnP devnode before starting TUN
        if requested_tun {
            #[cfg(target_os = "windows")]
            {
                let cleaned = cleanup_stale_vectra_tun_phantom();
                if cleaned > 0 {
                    let _ = logs_repo::append_log(
                        &self.db,
                        "info",
                        "app",
                        &format!("已清理 {cleaned} 个上次遗留的 Vectra 虚拟网卡幽灵设备节点"),
                    );
                }
            }
        }

        // 7. Start Mihomo independent process
        let pid = match self.process_mgr.start(&built.runtime_yaml_path, None).await {
            Ok(p) => p,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        // 8. Wait for API readiness
        let api = match MihomoApiClient::new(controller_port, api_secret) {
            Ok(c) => c,
            Err(e) => {
                let _ = self.process_mgr.stop().await;
                self.set_error(&e.message);
                return Err(e);
            }
        };

        let version_info =
            match wait_for_api_ready(&api, &self.process_mgr, Duration::from_secs(6)).await {
                Ok(v) => v,
                Err(e) => {
                    let _ = self.process_mgr.stop().await;
                    self.set_error(&e.message);
                    return Err(e);
                }
            };

        // 9. Verify local proxy port listening
        if let Err(e) = wait_for_proxy_port_ready(mixed_port, Duration::from_secs(3)).await {
            let _ = self.process_mgr.stop().await;
            self.set_error(&e.message);
            return Err(e);
        }

        // 10. If TUN was requested, verify BOTH Mihomo API (`tun.enable == true`) AND the live
        //     `Up` Windows `Vectra` Wintun adapter came online!
        let mut tun_verified = false;
        if requested_tun {
            #[cfg(target_os = "windows")]
            {
                for _ in 0..25 {
                    let api_tun_on = api
                        .get_configs()
                        .await
                        .ok()
                        .and_then(|c| c.tun)
                        .map(|t| t.enable)
                        .unwrap_or(false);
                    if api_tun_on && verify_vectra_tun_adapter_exists() {
                        tun_verified = true;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
            if !tun_verified {
                let _ = self.process_mgr.stop().await;
                #[cfg(target_os = "windows")]
                {
                    let _ = cleanup_stale_vectra_tun_phantom();
                }
                let mut revert = inputs.settings.clone();
                revert.tun_mode = false;
                let _ = self.config_mgr.update_settings(revert);
                let err = AppError::new(
                    "TUN_ADAPTER_VERIFY_FAILED",
                    "代理内核未能成功创建 Vectra TUN 虚拟网卡，已自动停止并回滚 TUN 开关",
                );
                self.set_error(&err.message);
                return Err(err);
            }
        }

        // 11. Apply node selection respecting `auto` vs `manual` mode strictly
        let persisted_sel_mode = self.ensure_profile_selection_record(&inputs.profile_id);
        let mut need_fresh_auto_test = false;
        let mut resolved_auto_delay: Option<u32> = None;

        if persisted_sel_mode.mode == "auto" {
            if let Ok((target_group, eligible_nodes)) =
                self.resolve_profile_selector_target(&inputs.profile_id)
            {
                let metrics = self.delay_tester.get_candidate_metrics(&inputs.profile_id);
                let now_ms = Utc::now().timestamp_millis();
                match evaluate_best_node(
                    &eligible_nodes,
                    &metrics,
                    persisted_sel_mode.auto_node.as_deref(),
                    persisted_sel_mode.last_auto_switch_at,
                    now_ms,
                ) {
                    Ok(decision) => {
                        if api.select_proxy(&target_group, &decision.selected_node).await.is_ok() {
                            sync_global_group(&api, &target_group, &decision.selected_node).await;
                            resolved_auto_delay = Some(decision.delay_ms);
                            let mut updated = persisted_sel_mode.clone();
                            updated.target_group = Some(target_group.clone());
                            updated.auto_node = Some(decision.selected_node.clone());
                            updated.last_auto_switch_at = Some(now_ms);
                            updated.updated_at = now_ms;
                            self.persist_selection_record(&inputs.profile_id, updated);
                            self.publish_selection_snapshot(ProfileSelectionSnapshot {
                                profile_id: inputs.profile_id.clone(),
                                mode: "auto".to_string(),
                                auto_status: "selected".to_string(),
                                target_group: Some(target_group),
                                active_node: Some(decision.selected_node.clone()),
                                active_node_delay_ms: Some(decision.delay_ms),
                                manual_node: persisted_sel_mode.manual_node.clone(),
                                auto_node: Some(decision.selected_node.clone()),
                                message: Some(format!("已选择 {}", decision.selected_node)),
                                last_switched_at: Some(now_ms),
                            });
                        }
                    }
                    Err(_) => {
                        // No fresh/valid measurements yet (e.g., right after app restart):
                        // do NOT trust stale measurements; trigger a fresh delay test on the live API!
                        sync_global_group(&api, &target_group, &target_group).await;
                        need_fresh_auto_test = true;
                    }
                }
            }
        } else {
            // Manual mode: strictly apply user's persisted manual selections
            let primary_target = self
                .resolve_profile_selector_target(&inputs.profile_id)
                .ok()
                .map(|(g, _)| g);
            let mut global_synced = false;
            for (group_name, selected_node) in &inputs.saved_selections {
                if api.select_proxy(group_name, selected_node).await.is_ok()
                    && primary_target.as_deref() == Some(group_name.as_str())
                {
                    sync_global_group(&api, group_name, selected_node).await;
                    global_synced = true;
                }
            }
            if !global_synced {
                if let Some((grp, node)) = inputs.saved_selections.iter().next() {
                    sync_global_group(&api, grp, node).await;
                } else if let Some(ref primary) = primary_target {
                    sync_global_group(&api, primary, primary).await;
                }
            }
        }

        let groups = build_live_groups(&api, &inputs.profile_id, &self.config_mgr)
            .await
            .unwrap_or_default();
        let active_node = resolve_active_node_label(&inputs.settings.proxy_mode, &groups);
        let active_node_delay_ms = resolved_auto_delay.or_else(|| {
            active_node
                .as_deref()
                .and_then(|n| self.lookup_fresh_node_delay(&inputs.profile_id, n))
        });

        // 12. If user enabled System Proxy preference (and not strictly TUN-only error), apply safely with snapshot!
        let mut sysproxy_enabled = false;
        let mut sysproxy_external = false;
        if inputs.settings.system_proxy {
            match self.sysproxy_mgr.enable(mixed_port) {
                Ok(sp) => {
                    sysproxy_enabled = sp.enabled_by_vectra;
                    sysproxy_external = sp.externally_modified;
                }
                Err(e) => {
                    let _ = logs_repo::append_log(
                        &self.db,
                        "warning",
                        "app",
                        &format!("代理内核已就绪，但自动开启系统代理失败：{}", e.message),
                    );
                }
            }
        } else if let Ok(sp) = self.sysproxy_mgr.get_status() {
            sysproxy_enabled = sp.enabled_by_vectra;
            sysproxy_external = sp.externally_modified;
        }

        {
            let mut tr = self.session_traffic.lock().unwrap();
            *tr = (0, 0);
        }

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let bg_task = self.spawn_session_watcher(api.clone(), cancel_rx);

        {
            let mut sess = self.session.lock().await;
            if let Some(prev) = sess.take() {
                let _ = prev.bg_cancel_tx.send(true);
                if let Some(h) = prev.bg_task {
                    h.abort();
                }
            }
            *sess = Some(ActiveSession {
                api,
                controller_port,
                mixed_port,
                profile_id: inputs.profile_id.clone(),
                tun_active: tun_verified,
                bg_cancel_tx: cancel_tx,
                bg_task: Some(bg_task),
            });
        }

        let connected_at = Utc::now().timestamp_millis();
        self.update_state(|s| {
            s.status = ConnectionStatus::Connected;
            s.core_running = true;
            s.local_proxy_ready = true;
            s.system_proxy_enabled = sysproxy_enabled;
            s.system_proxy_external = sysproxy_external;
            s.tun_enabled = tun_verified;
            s.core_pid = Some(pid);
            s.core_version = Some(version_info.version.clone());
            s.mixed_port = Some(mixed_port);
            s.controller_port = Some(controller_port);
            s.active_profile_id = Some(inputs.profile_id.clone());
            s.active_profile_name = Some(inputs.profile_name.clone());
            s.active_node = active_node;
            s.active_node_delay_ms = active_node_delay_ms;
            s.selection_mode = persisted_sel_mode.mode.clone();
            s.mode = inputs.settings.proxy_mode.clone();
            s.connected_since = Some(connected_at);
            s.error = None;
        });

        if need_fresh_auto_test && !self.delay_tester.is_profile_testing(&inputs.profile_id) {
            let _ = self.delay_tester.schedule_auto_test(&inputs.profile_id, 5000);
            self.publish_selection_snapshot(ProfileSelectionSnapshot {
                profile_id: inputs.profile_id.clone(),
                mode: "auto".to_string(),
                auto_status: "waiting_for_test".to_string(),
                target_group: persisted_sel_mode.target_group.clone(),
                active_node: self.get_state().active_node,
                active_node_delay_ms: None,
                manual_node: persisted_sel_mode.manual_node.clone(),
                auto_node: persisted_sel_mode.auto_node.clone(),
                message: Some("正在测速，完成后将自动选择".to_string()),
                last_switched_at: persisted_sel_mode.last_auto_switch_at,
            });
        }

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "代理已连接（Mihomo {}，本地端口 127.0.0.1:{}，系统代理：{}，TUN：{}）",
                version_info.version,
                mixed_port,
                if sysproxy_enabled { "已开启" } else { "未开启" },
                if tun_verified { "已开启" } else { "未开启" }
            ),
        );

        Ok(self.get_state())
    }

    pub async fn disconnect(self: &Arc<Self>) -> AppResult<ConnectionStateSnapshot> {
        let _op = self.op_lock.lock().await;
        self.disconnect_inner().await
    }

    async fn disconnect_inner(&self) -> AppResult<ConnectionStateSnapshot> {
        self.update_state(|s| {
            s.status = ConnectionStatus::Stopping;
        });

        // 1. Restore pre-Vectra Windows system proxy FIRST (only if owned by Vectra!)
        let sp_after = match self.sysproxy_mgr.disable_if_owned() {
            Ok((_, sp)) => Some(sp),
            Err(e) => {
                let _ = logs_repo::append_log(
                    &self.db,
                    "warning",
                    "app",
                    &format!("恢复系统代理时发生警告：{}", e.message),
                );
                None
            }
        };

        // 2. Cancel any active session-triggered delay-test/auto-select BEFORE dropping `session`
        //    so workers never fall back to spawning an ephemeral probe core during disconnect!
        let active_pid_for_cancel = {
            self.session
                .lock()
                .await
                .as_ref()
                .map(|s| s.profile_id.clone())
        };
        if let Some(pid) = active_pid_for_cancel {
            self.bump_selection_generation(&pid);
            self.delay_tester.cancel_profile_task_and_wait_probe(&pid).await;
        }

        let mut was_tun_active = false;
        if let Some(sess) = self.session.lock().await.take() {
            was_tun_active = sess.tun_active;
            let _ = sess.bg_cancel_tx.send(true);
            if let Some(handle) = sess.bg_task {
                let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
            }
            if sess.tun_active {
                let _ = sess.api.patch_tun_enabled(false).await;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }

        // 3. Persist current-session traffic into historical totals
        let (session_up, session_down) = {
            let mut tr = self.session_traffic.lock().unwrap();
            let pair = *tr;
            *tr = (0, 0);
            pair
        };
        if session_up > 0 || session_down > 0 {
            let _ = add_history_traffic(&self.db, session_up, session_down);
        }

        // 4. Stop Mihomo child process (also cleans up Wintun adapter & routes if TUN was active)
        self.process_mgr.stop().await?;
        if was_tun_active {
            #[cfg(target_os = "windows")]
            {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let _ = cleanup_stale_vectra_tun_phantom();
            }
        }

        let hist = load_history_traffic(&self.db).unwrap_or_default();
        self.sink.emit_traffic(&TrafficEventPayload {
            up_speed: 0,
            down_speed: 0,
            session_up: 0,
            session_down: 0,
            history_up: hist.total_up,
            history_down: hist.total_down,
            ws_connected: false,
        });

        self.update_state(|s| {
            s.status = ConnectionStatus::Disconnected;
            s.core_running = false;
            s.local_proxy_ready = false;
            s.system_proxy_enabled = sp_after.as_ref().map(|x| x.enabled_by_vectra).unwrap_or(false);
            s.system_proxy_external = sp_after
                .as_ref()
                .map(|x| x.externally_modified)
                .unwrap_or(false);
            s.tun_enabled = false;
            s.core_pid = None;
            s.mixed_port = None;
            s.controller_port = None;
            s.connected_since = None;
            s.error = None;
        });

        let _ = logs_repo::append_log(&self.db, "info", "app", "已安全断开代理并清理运行状态");
        Ok(self.get_state())
    }

    pub async fn restart(self: &Arc<Self>) -> AppResult<ConnectionStateSnapshot> {
        let _op = self.op_lock.lock().await;
        self.disconnect_inner().await?;
        self.connect_inner().await
    }

    /// Synchronous shutdown hook invoked on app exit: cancels delay tests, restores owned system
    /// proxy, and stops Mihomo (including any ephemeral probe process).
    pub fn shutdown_sync(&self) {
        self.delay_tester.shutdown_sync();
        let _ = self.sysproxy_mgr.disable_if_owned();
        let (session_up, session_down) = *self.session_traffic.lock().unwrap();
        if session_up > 0 || session_down > 0 {
            let _ = add_history_traffic(&self.db, session_up, session_down);
        }
        self.process_mgr.stop_blocking();
    }

    // --- Unified Auto & Manual Delay Testing (Decoupled from Formal Proxy Connection) ---

    pub fn schedule_auto_delay_test(
        &self,
        profile_id: &str,
    ) -> AppResult<Option<ProfileDelayTaskSnapshot>> {
        self.delay_tester.schedule_auto_test(profile_id, 5000)
    }

    pub fn start_profile_delay_test(
        &self,
        profile_id: &str,
        node_names: Option<Vec<String>>,
        timeout_ms: u32,
    ) -> AppResult<ProfileDelayTaskSnapshot> {
        self.delay_tester
            .start_manual_batch_test(profile_id, node_names, timeout_ms)
    }

    pub async fn test_profile_node_delay(
        &self,
        profile_id: &str,
        node_name: &str,
        timeout_ms: u32,
    ) -> AppResult<DelayTestResult> {
        self.delay_tester
            .test_single_node(profile_id, node_name, timeout_ms)
            .await
    }

    pub fn get_delay_test_snapshots(&self) -> Vec<ProfileDelayTaskSnapshot> {
        self.delay_tester.list_snapshots()
    }

    pub fn get_profile_delay_snapshot(&self, profile_id: &str) -> Option<ProfileDelayTaskSnapshot> {
        self.delay_tester.get_snapshot(profile_id)
    }

    pub fn cancel_profile_delay_test(&self, profile_id: &str) {
        self.delay_tester.cancel_profile_task(profile_id);
    }

    pub fn remove_profile_delay_state(&self, profile_id: &str) {
        self.delay_tester.cancel_and_remove_profile(profile_id);
        self.bump_selection_generation(profile_id);
        self.selection_modes.lock().unwrap().remove(profile_id);
        self.selection_runtime.lock().unwrap().remove(profile_id);
        let _ = remove_profile_selection_mode(&self.db, profile_id);
    }

    /// Exposes the underlying `DelayTestManager` for deterministic integration testing.
    pub fn delay_tester(&self) -> &Arc<DelayTestManager> {
        &self.delay_tester
    }

    // --- Auto-Select Best Node & Manual Override State Machine ---

    fn bump_selection_generation(&self, profile_id: &str) -> u64 {
        let mut gens = self.selection_generations.lock().unwrap();
        let next = gens.get(profile_id).copied().unwrap_or(0).wrapping_add(1);
        gens.insert(profile_id.to_string(), next);
        next
    }

    fn current_selection_generation(&self, profile_id: &str) -> u64 {
        self.selection_generations
            .lock()
            .unwrap()
            .get(profile_id)
            .copied()
            .unwrap_or(0)
    }

    /// Resolves the primary Mihomo `Selector` group and its eligible physical nodes for `profile_id`.
    /// Never modifies raw subscription YAML and never injects cyclic proxy groups.
    pub fn resolve_profile_selector_target(
        &self,
        profile_id: &str,
    ) -> AppResult<(String, Vec<String>)> {
        let preview = self.config_mgr.get_profile_nodes_preview(profile_id)?;
        let physical_set: std::collections::HashSet<&str> = preview
            .nodes
            .iter()
            .map(|n| n.name.as_str())
            .filter(|name| {
                !matches!(
                    name.to_ascii_uppercase().as_str(),
                    "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE"
                )
            })
            .collect();

        // 1. Prefer the first Selector (`select`) group whose members include physical nodes
        for group in &preview.groups {
            if group.group_type.eq_ignore_ascii_case("select")
                || group.group_type.eq_ignore_ascii_case("selector")
            {
                let mut seen = std::collections::HashSet::new();
                let eligible: Vec<String> = group
                    .proxies
                    .iter()
                    .filter(|p| physical_set.contains(p.as_str()) && seen.insert((*p).clone()))
                    .cloned()
                    .collect();
                if !eligible.is_empty() {
                    return Ok((group.name.clone(), eligible));
                }
            }
        }

        // 2. Fallback for flat profiles without custom `select` groups -> Mihomo built-in GLOBAL
        let mut seen = std::collections::HashSet::new();
        let fallback_nodes: Vec<String> = preview
            .nodes
            .iter()
            .filter(|n| physical_set.contains(n.name.as_str()) && seen.insert(n.name.clone()))
            .map(|n| n.name.clone())
            .collect();
        Ok(("GLOBAL".to_string(), fallback_nodes))
    }

    fn ensure_profile_selection_record(&self, profile_id: &str) -> PersistedProfileSelectionMode {
        if let Some(existing) = self.selection_modes.lock().unwrap().get(profile_id).cloned() {
            return existing;
        }
        // Backwards compatibility: existing profiles that already have saved manual selections
        // start in `manual` mode so upgrades never override user choices; newly imported profiles
        // default to `auto` mode.
        let saved_manual = self
            .config_mgr
            .get_proxy_selections(profile_id)
            .ok()
            .and_then(|map| {
                self.resolve_profile_selector_target(profile_id)
                    .ok()
                    .and_then(|(grp, _)| map.get(&grp).cloned().map(|n| (grp, n)))
                    .or_else(|| map.into_iter().next())
            });
        let target_group = self
            .resolve_profile_selector_target(profile_id)
            .ok()
            .map(|(g, _)| g);

        let (mode, grp, manual_node) = match saved_manual {
            Some((g, n)) => ("manual".to_string(), Some(g), Some(n)),
            None => ("auto".to_string(), target_group, None),
        };
        let rec = PersistedProfileSelectionMode {
            mode,
            target_group: grp,
            manual_node,
            auto_node: None,
            last_auto_switch_at: None,
            updated_at: Utc::now().timestamp_millis(),
        };
        self.selection_modes
            .lock()
            .unwrap()
            .insert(profile_id.to_string(), rec.clone());
        rec
    }

    fn persist_selection_record(&self, profile_id: &str, rec: PersistedProfileSelectionMode) {
        self.selection_modes
            .lock()
            .unwrap()
            .insert(profile_id.to_string(), rec.clone());
        let _ = save_profile_selection_mode(&self.db, profile_id, &rec);
    }

    fn lookup_fresh_node_delay(&self, profile_id: &str, node_name: &str) -> Option<u32> {
        let metrics = self.delay_tester.get_candidate_metrics(profile_id);
        let m = metrics.get(node_name)?;
        if m.latest_status != "ok" {
            return None;
        }
        let now = Utc::now().timestamp_millis();
        if now.saturating_sub(m.latest_updated_at) > DELAY_EXPIRY_MS {
            return None;
        }
        m.latest_delay_ms.filter(|&d| d > 0)
    }

    fn publish_selection_snapshot(&self, snap: ProfileSelectionSnapshot) {
        self.selection_runtime
            .lock()
            .unwrap()
            .insert(snap.profile_id.clone(), snap.clone());
        self.sink.emit_selection_changed(&snap);

        // Keep Overview state synchronized when this profile is currently active/running
        let is_current_active = {
            let st = self.state.lock().unwrap();
            st.active_profile_id.as_deref() == Some(snap.profile_id.as_str())
                || (st.active_profile_id.is_none()
                    && self
                        .config_mgr
                        .list_profiles()
                        .ok()
                        .and_then(|l| l.into_iter().find(|p| p.is_active))
                        .is_some_and(|p| p.id == snap.profile_id))
        };
        if is_current_active {
            self.update_state(|s| {
                s.selection_mode = snap.mode.clone();
                if snap.active_node.is_some() && !s.mode.eq_ignore_ascii_case("direct") {
                    s.active_node = snap.active_node.clone();
                }
                s.active_node_delay_ms = snap.active_node_delay_ms;
            });
        }
    }

    pub fn get_profile_selection_state(&self, profile_id: &str) -> ProfileSelectionSnapshot {
        let rec = self.ensure_profile_selection_record(profile_id);
        if let Some(mut cached) = self
            .selection_runtime
            .lock()
            .unwrap()
            .get(profile_id)
            .cloned()
        {
            cached.mode = rec.mode.clone();
            cached.manual_node = rec.manual_node.clone();
            cached.auto_node = rec.auto_node.clone();
            if let Some(ref node) = cached.active_node {
                cached.active_node_delay_ms = self.lookup_fresh_node_delay(profile_id, node);
            }
            return cached;
        }

        let active_node = if rec.mode == "manual" {
            rec.manual_node.clone()
        } else {
            rec.auto_node.clone()
        };
        let delay = active_node
            .as_deref()
            .and_then(|n| self.lookup_fresh_node_delay(profile_id, n));
        let (auto_status, message) = if rec.mode == "manual" {
            ("manual".to_string(), Some("当前使用手动选择".to_string()))
        } else if self.delay_tester.is_profile_testing(profile_id) {
            (
                "waiting_for_test".to_string(),
                Some("正在测速，完成后将自动选择".to_string()),
            )
        } else if let Some(ref n) = active_node {
            if delay.is_some() {
                ("selected".to_string(), Some(format!("已选择 {n}")))
            } else {
                (
                    "idle".to_string(),
                    Some("测速结果已过期或尚未测速，建议重新测速确认".to_string()),
                )
            }
        } else {
            ("idle".to_string(), None)
        };

        ProfileSelectionSnapshot {
            profile_id: profile_id.to_string(),
            mode: rec.mode,
            auto_status,
            target_group: rec.target_group,
            active_node,
            active_node_delay_ms: delay,
            manual_node: rec.manual_node,
            auto_node: rec.auto_node,
            message,
            last_switched_at: rec.last_auto_switch_at,
        }
    }

    pub fn get_all_selection_states(&self) -> Vec<ProfileSelectionSnapshot> {
        let Ok(profiles) = self.config_mgr.list_profiles() else {
            return Vec::new();
        };
        profiles
            .into_iter()
            .map(|p| self.get_profile_selection_state(&p.id))
            .collect()
    }

    /// Switches a profile explicitly between `"auto"` and `"manual"` selection mode.
    /// Enabling `"auto"` immediately evaluates fresh measurements or triggers a background delay test
    /// (never picks a random node when no valid measurements exist).
    pub async fn set_selection_mode(
        self: &Arc<Self>,
        profile_id: &str,
        mode: &str,
    ) -> AppResult<ProfileSelectionSnapshot> {
        if !matches!(mode, "auto" | "manual") {
            return Err(AppError::new("INVALID_SELECTION_MODE", "不支持的节点选择模式"));
        }

        let mut rec = self.ensure_profile_selection_record(profile_id);
        let target_group = self
            .resolve_profile_selector_target(profile_id)
            .ok()
            .map(|(g, _)| g)
            .or_else(|| rec.target_group.clone());

        self.bump_selection_generation(profile_id);
        rec.mode = mode.to_string();
        rec.target_group = target_group.clone();
        rec.updated_at = Utc::now().timestamp_millis();
        self.persist_selection_record(profile_id, rec.clone());

        if mode == "manual" {
            let active_node = rec.manual_node.clone().or_else(|| rec.auto_node.clone());
            // If connected on this profile and user has a remembered manual node, apply it cleanly
            if let Some(ref manual_n) = rec.manual_node {
                if let Some(ref grp) = target_group {
                    let live_api = {
                        let guard = self.session.lock().await;
                        guard
                            .as_ref()
                            .filter(|s| s.profile_id == profile_id)
                            .map(|s| s.api.clone())
                    };
                    if let Some(api) = live_api {
                        let _ = api.select_proxy(grp, manual_n).await;
                    }
                }
            }
            let delay = active_node
                .as_deref()
                .and_then(|n| self.lookup_fresh_node_delay(profile_id, n));
            let snap = ProfileSelectionSnapshot {
                profile_id: profile_id.to_string(),
                mode: "manual".to_string(),
                auto_status: "manual".to_string(),
                target_group,
                active_node,
                active_node_delay_ms: delay,
                manual_node: rec.manual_node,
                auto_node: rec.auto_node,
                message: Some("当前使用手动选择".to_string()),
                last_switched_at: rec.last_auto_switch_at,
            };
            self.publish_selection_snapshot(snap.clone());
            return Ok(snap);
        }

        // Switching to `auto` mode
        self.evaluate_and_apply_auto_select(profile_id, true, true)
            .await
    }

    /// Invoked once per completed delay-test round by `DelayTestManager`.
    /// Strict no-op when the profile is in `manual` mode!
    pub async fn on_delay_batch_completed(
        self: &Arc<Self>,
        profile_id: &str,
    ) -> AppResult<Option<ProfileSelectionSnapshot>> {
        let rec = self.ensure_profile_selection_record(profile_id);
        if rec.mode != "auto" {
            // Manual mode: update active node delay display if needed, NEVER change selected node!
            let snap = self.get_profile_selection_state(profile_id);
            self.publish_selection_snapshot(snap.clone());
            return Ok(Some(snap));
        }
        let snap = self
            .evaluate_and_apply_auto_select(profile_id, false, false)
            .await?;
        Ok(Some(snap))
    }

    /// Evaluates candidate nodes for `profile_id` in `auto` mode and applies the chosen node
    /// via Mihomo API (if currently connected to `profile_id`) or persists it for next connect.
    ///
    /// - `ignore_cooldown`: true when user explicitly clicks "Auto Select"
    /// - `trigger_test_if_missing`: true when user explicitly enables "Auto Select" with stale/empty data
    pub async fn evaluate_and_apply_auto_select(
        self: &Arc<Self>,
        profile_id: &str,
        ignore_cooldown: bool,
        trigger_test_if_missing: bool,
    ) -> AppResult<ProfileSelectionSnapshot> {
        let rec = self.ensure_profile_selection_record(profile_id);
        if rec.mode != "auto" {
            return Ok(self.get_profile_selection_state(profile_id));
        }

        let start_gen = self.current_selection_generation(profile_id);
        let (target_group, eligible_nodes) = self.resolve_profile_selector_target(profile_id)?;

        // If a delay test is actively running and user just clicked Auto, wait cleanly for batch finish
        if trigger_test_if_missing && self.delay_tester.is_profile_testing(profile_id) {
            let snap = ProfileSelectionSnapshot {
                profile_id: profile_id.to_string(),
                mode: "auto".to_string(),
                auto_status: "waiting_for_test".to_string(),
                target_group: Some(target_group),
                active_node: rec.auto_node.clone(),
                active_node_delay_ms: rec
                    .auto_node
                    .as_deref()
                    .and_then(|n| self.lookup_fresh_node_delay(profile_id, n)),
                manual_node: rec.manual_node.clone(),
                auto_node: rec.auto_node.clone(),
                message: Some("正在测速，完成后将自动选择".to_string()),
                last_switched_at: rec.last_auto_switch_at,
            };
            self.publish_selection_snapshot(snap.clone());
            return Ok(snap);
        }

        self.publish_selection_snapshot(ProfileSelectionSnapshot {
            profile_id: profile_id.to_string(),
            mode: "auto".to_string(),
            auto_status: "selecting".to_string(),
            target_group: Some(target_group.clone()),
            active_node: rec.auto_node.clone(),
            active_node_delay_ms: rec
                .auto_node
                .as_deref()
                .and_then(|n| self.lookup_fresh_node_delay(profile_id, n)),
            manual_node: rec.manual_node.clone(),
            auto_node: rec.auto_node.clone(),
            message: Some("正在为你选择合适的节点".to_string()),
            last_switched_at: rec.last_auto_switch_at,
        });

        let metrics = self.delay_tester.get_candidate_metrics(profile_id);
        let now_ms = Utc::now().timestamp_millis();
        let cooldown_ref = if ignore_cooldown {
            None
        } else {
            rec.last_auto_switch_at
        };

        let decision = match evaluate_best_node(
            &eligible_nodes,
            &metrics,
            rec.auto_node.as_deref(),
            cooldown_ref,
            now_ms,
        ) {
            Ok(d) => d,
            Err(err) => {
                if trigger_test_if_missing
                    && matches!(
                        err,
                        AutoSelectError::NoValidMeasurements | AutoSelectError::AllMeasurementsExpired
                    )
                    && !eligible_nodes.is_empty()
                {
                    let _ = self.delay_tester.schedule_auto_test(profile_id, 5000);
                    let snap = ProfileSelectionSnapshot {
                        profile_id: profile_id.to_string(),
                        mode: "auto".to_string(),
                        auto_status: "waiting_for_test".to_string(),
                        target_group: Some(target_group),
                        active_node: rec.auto_node.clone(),
                        active_node_delay_ms: None,
                        manual_node: rec.manual_node.clone(),
                        auto_node: rec.auto_node.clone(),
                        message: Some("正在测速，完成后将自动选择".to_string()),
                        last_switched_at: rec.last_auto_switch_at,
                    };
                    self.publish_selection_snapshot(snap.clone());
                    return Ok(snap);
                }

                let snap = ProfileSelectionSnapshot {
                    profile_id: profile_id.to_string(),
                    mode: "auto".to_string(),
                    auto_status: "no_available".to_string(),
                    target_group: Some(target_group),
                    active_node: rec.auto_node.clone(),
                    active_node_delay_ms: None,
                    manual_node: rec.manual_node.clone(),
                    auto_node: rec.auto_node.clone(),
                    message: Some("当前没有可用节点，请检查订阅或测速结果".to_string()),
                    last_switched_at: rec.last_auto_switch_at,
                };
                self.publish_selection_snapshot(snap.clone());
                return Ok(snap);
            }
        };

        // Guard: if user switched to manual, deleted profile, or changed mode during evaluation, abort!
        if self.current_selection_generation(profile_id) != start_gen
            || self.ensure_profile_selection_record(profile_id).mode != "auto"
        {
            return Ok(self.get_profile_selection_state(profile_id));
        }

        // Apply to Mihomo API if currently connected to this exact profile
        let live_api = {
            let guard = self.session.lock().await;
            guard
                .as_ref()
                .filter(|s| s.profile_id == profile_id)
                .map(|s| s.api.clone())
        };

        if let Some(api) = live_api {
            let needs_api_switch = if decision.kept_current {
                // Verify Mihomo actually has `decision.selected_node` active right now
                api.get_single_proxy(&target_group)
                    .await
                    .ok()
                    .and_then(|g| g.now)
                    .as_deref()
                    != Some(decision.selected_node.as_str())
            } else {
                true
            };

            if needs_api_switch {
                if let Err(err) = api.select_proxy(&target_group, &decision.selected_node).await {
                    let _ = logs_repo::append_log(
                        &self.db,
                        "warning",
                        "core",
                        &format!(
                            "自动切换节点至「{}」失败（已保留当前连接）：{}",
                            decision.selected_node, err.message
                        ),
                    );
                    let snap = ProfileSelectionSnapshot {
                        profile_id: profile_id.to_string(),
                        mode: "auto".to_string(),
                        auto_status: "switch_failed".to_string(),
                        target_group: Some(target_group),
                        active_node: rec.auto_node.clone(),
                        active_node_delay_ms: rec
                            .auto_node
                            .as_deref()
                            .and_then(|n| self.lookup_fresh_node_delay(profile_id, n)),
                        manual_node: rec.manual_node.clone(),
                        auto_node: rec.auto_node.clone(),
                        message: Some("节点切换失败，已保留当前连接".to_string()),
                        last_switched_at: rec.last_auto_switch_at,
                    };
                    self.publish_selection_snapshot(snap.clone());
                    return Ok(snap);
                }
                sync_global_group(&api, &target_group, &decision.selected_node).await;
            } else {
                sync_global_group(&api, &target_group, &decision.selected_node).await;
            }
        }

        // Final generation guard after async API call: manual override ALWAYS wins!
        if self.current_selection_generation(profile_id) != start_gen
            || self.ensure_profile_selection_record(profile_id).mode != "auto"
        {
            return Ok(self.get_profile_selection_state(profile_id));
        }

        let switched_ts = if decision.kept_current {
            rec.last_auto_switch_at.unwrap_or(now_ms)
        } else {
            now_ms
        };
        let updated_rec = PersistedProfileSelectionMode {
            mode: "auto".to_string(),
            target_group: Some(target_group.clone()),
            manual_node: rec.manual_node.clone(),
            auto_node: Some(decision.selected_node.clone()),
            last_auto_switch_at: Some(switched_ts),
            updated_at: now_ms,
        };
        self.persist_selection_record(profile_id, updated_rec);

        if !decision.kept_current {
            let _ = logs_repo::append_log(
                &self.db,
                "info",
                "core",
                &format!("自动选择最优节点：{}", decision.reason),
            );
        }

        let snap = ProfileSelectionSnapshot {
            profile_id: profile_id.to_string(),
            mode: "auto".to_string(),
            auto_status: "selected".to_string(),
            target_group: Some(target_group),
            active_node: Some(decision.selected_node.clone()),
            active_node_delay_ms: Some(decision.delay_ms),
            manual_node: rec.manual_node,
            auto_node: Some(decision.selected_node.clone()),
            message: Some(format!("已选择 {}", decision.selected_node)),
            last_switched_at: Some(switched_ts),
        };
        self.publish_selection_snapshot(snap.clone());
        Ok(snap)
    }

    /// Marks a profile as explicitly `manual` when user picks a node offline (disconnected).
    pub fn record_manual_offline_selection(
        &self,
        profile_id: &str,
        group_name: &str,
        selected_node: &str,
    ) -> AppResult<ProfileSelectionSnapshot> {
        self.config_mgr
            .save_proxy_selection(profile_id, group_name, selected_node)?;
        self.bump_selection_generation(profile_id);
        let mut rec = self.ensure_profile_selection_record(profile_id);
        rec.mode = "manual".to_string();
        rec.target_group = Some(group_name.to_string());
        rec.manual_node = Some(selected_node.to_string());
        rec.updated_at = Utc::now().timestamp_millis();
        self.persist_selection_record(profile_id, rec.clone());

        let delay = self.lookup_fresh_node_delay(profile_id, selected_node);
        let snap = ProfileSelectionSnapshot {
            profile_id: profile_id.to_string(),
            mode: "manual".to_string(),
            auto_status: "manual".to_string(),
            target_group: Some(group_name.to_string()),
            active_node: Some(selected_node.to_string()),
            active_node_delay_ms: delay,
            manual_node: Some(selected_node.to_string()),
            auto_node: rec.auto_node,
            message: Some("当前使用手动选择".to_string()),
            last_switched_at: rec.last_auto_switch_at,
        };
        self.publish_selection_snapshot(snap.clone());
        Ok(snap)
    }

    // --- Live Proxy Control Methods ---

    pub async fn get_live_proxy_groups(&self) -> AppResult<Vec<LiveProxyGroup>> {
        let (api, profile_id) = self.require_active_api().await?;
        build_live_groups(&api, &profile_id, &self.config_mgr).await
    }

    pub async fn select_live_proxy(&self, group_name: &str, node_name: &str) -> AppResult<()> {
        let (api, profile_id) = self.require_active_api().await?;
        // User manual selection immediately takes priority over auto-select!
        self.bump_selection_generation(&profile_id);
        api.select_proxy(group_name, node_name).await?;
        sync_global_group(&api, group_name, node_name).await;

        self.config_mgr
            .save_proxy_selection(&profile_id, group_name, node_name)?;

        let mut rec = self.ensure_profile_selection_record(&profile_id);
        rec.mode = "manual".to_string();
        rec.target_group = Some(group_name.to_string());
        rec.manual_node = Some(node_name.to_string());
        rec.updated_at = Utc::now().timestamp_millis();
        self.persist_selection_record(&profile_id, rec.clone());

        let groups = build_live_groups(&api, &profile_id, &self.config_mgr)
            .await
            .unwrap_or_default();
        let mode = self.get_state().mode;
        let active_node = resolve_active_node_label(&mode, &groups);
        let active_delay = self.lookup_fresh_node_delay(&profile_id, node_name);
        self.update_state(|s| {
            s.active_node = active_node;
            s.active_node_delay_ms = active_delay;
            s.selection_mode = "manual".to_string();
        });

        self.publish_selection_snapshot(ProfileSelectionSnapshot {
            profile_id: profile_id.clone(),
            mode: "manual".to_string(),
            auto_status: "manual".to_string(),
            target_group: Some(group_name.to_string()),
            active_node: Some(node_name.to_string()),
            active_node_delay_ms: active_delay,
            manual_node: Some(node_name.to_string()),
            auto_node: rec.auto_node,
            message: Some("当前使用手动选择".to_string()),
            last_switched_at: rec.last_auto_switch_at,
        });

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "core",
            &format!("手动切换策略组「{group_name}」节点：{node_name}"),
        );
        Ok(())
    }

    pub async fn test_live_node_delay(
        &self,
        node_name: &str,
        test_url: Option<&str>,
        timeout_ms: u32,
    ) -> AppResult<DelayTestResult> {
        let (api, _) = self.require_active_api().await?;
        Ok(api.test_delay(node_name, test_url, timeout_ms).await)
    }

    pub async fn test_live_group_delays(
        &self,
        group_name: &str,
        test_url: Option<&str>,
        timeout_ms: u32,
    ) -> AppResult<Vec<DelayTestResult>> {
        let (api, profile_id) = self.require_active_api().await?;
        let groups = build_live_groups(&api, &profile_id, &self.config_mgr).await?;
        let target = groups
            .into_iter()
            .find(|g| g.name == group_name)
            .ok_or_else(|| AppError::new("GROUP_NOT_FOUND", format!("未找到策略组「{group_name}」")))?;

        let sem = Arc::new(tokio::sync::Semaphore::new(6));
        let mut handles = Vec::with_capacity(target.nodes.len());
        let url_owned = test_url.map(ToString::to_string);

        for node in target.nodes {
            let permit = Arc::clone(&sem).acquire_owned().await.unwrap();
            let api_clone = api.clone();
            let u = url_owned.clone();
            handles.push(tokio::spawn(async move {
                let res = api_clone
                    .test_delay(&node.name, u.as_deref(), timeout_ms)
                    .await;
                drop(permit);
                res
            }));
        }

        let mut results = Vec::with_capacity(handles.len());
        for h in handles {
            if let Ok(r) = h.await {
                results.push(r);
            }
        }
        Ok(results)
    }

    pub async fn set_live_mode(&self, mode: &str) -> AppResult<()> {
        if !matches!(mode, "rule" | "global" | "direct") {
            return Err(AppError::new("INVALID_MODE", "不支持的代理模式"));
        }

        let mut settings = self.config_mgr.get_settings()?;
        settings.proxy_mode = mode.to_string();
        self.config_mgr.update_settings(settings)?;

        if let Some(sess) = self.session.lock().await.as_ref() {
            sess.api.patch_mode(mode).await?;
            let cfg = sess.api.get_configs().await?;
            if !cfg.mode.eq_ignore_ascii_case(mode) {
                return Err(AppError::new(
                    "MODE_VERIFY_FAILED",
                    format!("内核模式切换校验不一致（内核当前为 {}）", cfg.mode),
                ));
            }
            let groups = build_live_groups(&sess.api, &sess.profile_id, &self.config_mgr)
                .await
                .unwrap_or_default();
            if mode.eq_ignore_ascii_case("global") {
                if let Some(primary) = groups.first() {
                    let target = if !primary.selected.is_empty() {
                        primary.selected.as_str()
                    } else {
                        primary.name.as_str()
                    };
                    sync_global_group(&sess.api, &primary.name, target).await;
                }
            }
            let active_node = resolve_active_node_label(mode, &groups);
            self.update_state(|s| {
                s.mode = mode.to_string();
                s.active_node = active_node;
            });
        } else {
            self.update_state(|s| {
                s.mode = mode.to_string();
            });
        }

        let _ = logs_repo::append_log(&self.db, "info", "core", &format!("代理模式已切换为 {mode}"));
        Ok(())
    }

    pub async fn get_live_connections(&self) -> AppResult<LiveConnectionsSnapshot> {
        let (api, _) = self.require_active_api().await?;
        let raw = api.get_connections().await?;
        let list = raw
            .connections
            .unwrap_or_default()
            .into_iter()
            .map(|c| {
                let host = if !c.metadata.host.is_empty() {
                    c.metadata.host
                } else if !c.metadata.destination_ip.is_empty() {
                    c.metadata.destination_ip
                } else {
                    "未知目标".to_string()
                };
                let target = if !c.metadata.destination_port.is_empty() {
                    format!("{host}:{}", c.metadata.destination_port)
                } else {
                    host
                };
                let proxy_node = c
                    .chains
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "未知链路".to_string());
                let rule = if c.rule_payload.is_empty() {
                    c.rule
                } else {
                    format!("{}({})", c.rule, c.rule_payload)
                };
                let started_at = DateTime::parse_from_rfc3339(&c.start)
                    .ok()
                    .map(|dt| dt.timestamp_millis());

                LiveConnectionItem {
                    id: c.id,
                    target,
                    network: c.metadata.network.to_ascii_uppercase(),
                    chains: c.chains,
                    proxy_node,
                    rule,
                    upload_bytes: c.upload,
                    download_bytes: c.download,
                    started_at,
                }
            })
            .collect();

        Ok(LiveConnectionsSnapshot {
            download_total: raw.download_total,
            upload_total: raw.upload_total,
            connections: list,
        })
    }

    pub async fn close_live_connection(&self, conn_id: &str) -> AppResult<()> {
        let (api, _) = self.require_active_api().await?;
        api.close_connection(conn_id).await
    }

    pub async fn close_all_live_connections(&self) -> AppResult<()> {
        let (api, _) = self.require_active_api().await?;
        api.close_all_connections().await
    }

    pub async fn get_live_rules(&self) -> AppResult<Vec<LiveRuleItem>> {
        let (api, _) = self.require_active_api().await?;
        let env = api.get_rules().await?;
        Ok(env
            .rules
            .into_iter()
            .take(300)
            .enumerate()
            .map(|(idx, r)| LiveRuleItem {
                id: idx + 1,
                rule_type: r.rule_type,
                payload: if r.payload.is_empty() {
                    "匹配全部剩余流量".to_string()
                } else {
                    r.payload
                },
                target: r.proxy,
            })
            .collect())
    }

    pub fn process_manager(&self) -> &Arc<MihomoProcessManager> {
        &self.process_mgr
    }

    pub fn sysproxy_manager(&self) -> &Arc<SystemProxyManager> {
        &self.sysproxy_mgr
    }

    pub async fn is_tun_active(&self) -> bool {
        self.session
            .lock()
            .await
            .as_ref()
            .map(|s| s.tun_active)
            .unwrap_or(false)
    }

    pub async fn get_active_controller_port(&self) -> Option<u16> {
        self.session.lock().await.as_ref().map(|s| s.controller_port)
    }

    async fn require_active_api(&self) -> AppResult<(MihomoApiClient, String)> {
        let guard = self.session.lock().await;
        let sess = guard.as_ref().ok_or_else(|| {
            AppError::new("CORE_NOT_CONNECTED", "代理内核尚未启动，请先在首页点击连接")
        })?;
        Ok((sess.api.clone(), sess.profile_id.clone()))
    }

    fn spawn_session_watcher(
        &self,
        api: MihomoApiClient,
        cancel_rx: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let process_mgr = Arc::clone(&self.process_mgr);
        let sysproxy_mgr = Arc::clone(&self.sysproxy_mgr);
        let db = Arc::clone(&self.db);
        let state = Arc::clone(&self.state);
        let session_traffic = Arc::clone(&self.session_traffic);
        let sink = Arc::clone(&self.sink);

        tokio::spawn(async move {
            let mut backoff_secs = 1u64;
            let base_history = load_history_traffic(&db).unwrap_or_default();

            loop {
                if *cancel_rx.borrow() {
                    break;
                }

                if let Some(exit_code) = process_mgr.poll_exit().await {
                    // Safely restore Windows system proxy on unexpected Mihomo crash so user doesn't lose internet!
                    let _ = sysproxy_mgr.disable_if_owned();
                    let fatal_hint = process_mgr.last_fatal_summary();
                    let msg = match fatal_hint {
                        Some(hint) => format!(
                            "代理内核意外退出（退出码 {exit_code:?}：{hint}），已自动恢复修改前的系统代理设置"
                        ),
                        None => format!(
                            "代理内核意外退出（退出码 {exit_code:?}），已自动恢复修改前的系统代理设置"
                        ),
                    };
                    let snapshot = {
                        let mut st = state.lock().unwrap();
                        st.status = ConnectionStatus::Error;
                        st.core_running = false;
                        st.local_proxy_ready = false;
                        st.system_proxy_enabled = false;
                        st.tun_enabled = false;
                        st.core_pid = None;
                        st.connected_since = None;
                        st.error = Some(msg.clone());
                        st.clone()
                    };
                    sink.emit_state(&snapshot);
                    let (su, sd) = *session_traffic.lock().unwrap();
                    sink.emit_traffic(&TrafficEventPayload {
                        up_speed: 0,
                        down_speed: 0,
                        session_up: su,
                        session_down: sd,
                        history_up: base_history.total_up.saturating_add(su),
                        history_down: base_history.total_down.saturating_add(sd),
                        ws_connected: false,
                    });
                    let _ = logs_repo::append_log(&db, "error", "core", &msg);
                    break;
                }

                let sink_tick = Arc::clone(&sink);
                let tr_ref = Arc::clone(&session_traffic);
                let hist_up_base = base_history.total_up;
                let hist_down_base = base_history.total_down;

                let stream_res = api
                    .stream_traffic_once(cancel_rx.clone(), |tick| {
                        let (su, sd) = {
                            let mut tr = tr_ref.lock().unwrap();
                            tr.0 = tr.0.saturating_add(tick.up);
                            tr.1 = tr.1.saturating_add(tick.down);
                            *tr
                        };
                        sink_tick.emit_traffic(&TrafficEventPayload {
                            up_speed: tick.up,
                            down_speed: tick.down,
                            session_up: su,
                            session_down: sd,
                            history_up: hist_up_base.saturating_add(su),
                            history_down: hist_down_base.saturating_add(sd),
                            ws_connected: true,
                        });
                    })
                    .await;

                if *cancel_rx.borrow() || stream_res.is_ok() {
                    break;
                }

                let (su, sd) = *session_traffic.lock().unwrap();
                sink.emit_traffic(&TrafficEventPayload {
                    up_speed: 0,
                    down_speed: 0,
                    session_up: su,
                    session_down: sd,
                    history_up: base_history.total_up.saturating_add(su),
                    history_down: base_history.total_down.saturating_add(sd),
                    ws_connected: false,
                });

                let mut cancel_wait = cancel_rx.clone();
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    _ = cancel_wait.changed() => {
                        if *cancel_wait.borrow() {
                            break;
                        }
                    }
                }
                backoff_secs = (backoff_secs * 2).min(5);
            }
        })
    }

    fn update_state<F: FnOnce(&mut ConnectionStateSnapshot)>(&self, f: F) {
        let snap = {
            let mut guard = self.state.lock().unwrap();
            f(&mut guard);
            guard.clone()
        };
        self.sink.emit_state(&snap);
    }

    fn set_error(&self, message: &str) {
        self.update_state(|s| {
            s.status = ConnectionStatus::Error;
            s.core_running = false;
            s.local_proxy_ready = false;
            s.tun_enabled = false;
            s.error = Some(message.to_string());
        });
    }
}

async fn wait_for_api_ready(
    api: &MihomoApiClient,
    process_mgr: &MihomoProcessManager,
    timeout: Duration,
) -> AppResult<crate::proxy::api_client::MihomoVersion> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(code) = process_mgr.poll_exit().await {
            return Err(AppError::new(
                "CORE_CRASHED_ON_START",
                format!("代理内核在初始化期间异常退出（退出码 {code:?}）"),
            ));
        }

        if let Ok(ver) = api.get_version().await {
            return Ok(ver);
        }

        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::new(
                "CORE_API_READY_TIMEOUT",
                "等待代理内核本地控制接口就绪超时，已自动停止内核",
            ));
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
}

async fn wait_for_proxy_port_ready(port: u16, timeout: Duration) -> AppResult<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_millis(250),
        )
        .is_ok()
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::new(
                "PROXY_PORT_NOT_LISTENING",
                format!("代理内核未能成功监听本地端口 127.0.0.1:{port}"),
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub fn ensure_loopback_port_available(port: u16) -> AppResult<()> {
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(_) => Err(AppError::new(
            "PORT_IN_USE",
            format!("本地代理端口 {port} 已被其他程序占用，请在「设置 → 网络设置」修改混合端口后重试"),
        )),
    }
}

pub fn find_free_loopback_port(preferred_start: u16) -> AppResult<u16> {
    for port in preferred_start..preferred_start.saturating_add(60) {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            drop(listener);
            return Ok(port);
        }
    }
    let ephemeral = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| {
        AppError::with_detail("CONTROLLER_PORT_EXHAUSTED", "无法分配可用的本地控制端口", e.to_string())
    })?;
    let port = ephemeral.local_addr().map(|a| a.port()).map_err(|e| {
        AppError::with_detail("CONTROLLER_PORT_EXHAUSTED", "无法获取分配的本地控制端口", e.to_string())
    })?;
    drop(ephemeral);
    Ok(port)
}

async fn build_live_groups(
    api: &MihomoApiClient,
    profile_id: &str,
    config_mgr: &ConfigManager,
) -> AppResult<Vec<LiveProxyGroup>> {
    let env = api.get_proxies().await?;
    let map = &env.proxies;

    let preferred_order: Vec<String> = config_mgr
        .get_profile_nodes_preview(profile_id)
        .map(|p| p.groups.into_iter().map(|g| g.name).collect())
        .unwrap_or_default();

    let mut group_names: Vec<String> = map
        .values()
        .filter(|item| {
            item.all.is_some()
                && !item.hidden.unwrap_or(false)
                && item.name != "GLOBAL"
                && matches!(
                    item.proxy_type.as_str(),
                    "Selector" | "URLTest" | "Fallback" | "LoadBalance"
                )
        })
        .map(|item| item.name.clone())
        .collect();

    let order_index: HashMap<&str, usize> = preferred_order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    group_names.sort_by(|a, b| {
        let ia = order_index.get(a.as_str()).copied().unwrap_or(usize::MAX);
        let ib = order_index.get(b.as_str()).copied().unwrap_or(usize::MAX);
        ia.cmp(&ib).then_with(|| a.cmp(b))
    });

    if group_names.is_empty() && map.contains_key("GLOBAL") {
        group_names.push("GLOBAL".to_string());
    }

    let mut out = Vec::with_capacity(group_names.len());
    for g_name in group_names {
        if let Some(group_item) = map.get(&g_name) {
            let children = group_item.all.clone().unwrap_or_default();
            let nodes = children
                .into_iter()
                .map(|child_name| {
                    if let Some(child_info) = map.get(&child_name) {
                        LiveProxyNode {
                            name: child_name,
                            protocol: child_info.proxy_type.clone(),
                            alive: child_info.alive.unwrap_or(true),
                        }
                    } else {
                        LiveProxyNode {
                            name: child_name,
                            protocol: "Unknown".to_string(),
                            alive: true,
                        }
                    }
                })
                .collect();

            out.push(LiveProxyGroup {
                name: group_item.name.clone(),
                group_type: group_item.proxy_type.clone(),
                selected: group_item.now.clone().unwrap_or_default(),
                nodes,
            });
        }
    }

    Ok(out)
}

/// Synchronizes Mihomo's built-in `GLOBAL` selector group with the active proxy selection so
/// switching to Global mode (`mode: global`) routes traffic through the user's chosen node
/// instead of silently falling back to `GLOBAL -> DIRECT`.
async fn sync_global_group(api: &MihomoApiClient, target_group: &str, node_name: &str) {
    if target_group.eq_ignore_ascii_case("GLOBAL") {
        return;
    }
    if !node_name.is_empty() && api.select_proxy("GLOBAL", node_name).await.is_ok() {
        return;
    }
    let _ = api.select_proxy("GLOBAL", target_group).await;
}

fn resolve_active_node_label(mode: &str, groups: &[LiveProxyGroup]) -> Option<String> {
    if mode.eq_ignore_ascii_case("direct") {
        return Some("直连（Direct）".to_string());
    }
    groups.first().map(|g| {
        if g.selected.is_empty() {
            g.name.clone()
        } else {
            g.selected.clone()
        }
    })
}
