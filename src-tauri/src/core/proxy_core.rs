use crate::config::manager::ConfigManager;
use crate::database::logs_repo;
use crate::database::runtime_state_repo::{
    add_history_traffic, get_or_create_api_secret, load_history_traffic,
};
use crate::database::{DataPaths, Database};
use crate::platform::SecretStore;
use crate::proxy::api_client::{DelayTestResult, MihomoApiClient};
use crate::proxy::installer::{
    download_and_install_official, inspect_installed_core, install_from_local_file, CoreInstallInfo,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConnectionStatus {
    Disconnected,
    Starting,
    Connected,
    Stopping,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionStateSnapshot {
    pub status: ConnectionStatus,
    pub core_running: bool,
    pub core_pid: Option<u32>,
    pub core_version: Option<String>,
    pub mixed_port: Option<u16>,
    pub controller_port: Option<u16>,
    pub active_profile_id: Option<String>,
    pub active_profile_name: Option<String>,
    pub active_node: Option<String>,
    pub mode: String,
    pub connected_since: Option<i64>,
    pub error: Option<String>,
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
    bg_cancel_tx: watch::Sender<bool>,
    bg_task: Option<tokio::task::JoinHandle<()>>,
}

/// Central Phase 3 runtime orchestrator coordinating `ConfigManager`, `RuntimeConfigBuilder`,
/// `MihomoProcessManager`, `MihomoApiClient`, and real-time WebSocket traffic/health tracking.
pub struct ProxyCore {
    db: Arc<Database>,
    paths: DataPaths,
    secrets: Arc<dyn SecretStore>,
    config_mgr: Arc<ConfigManager>,
    process_mgr: Arc<MihomoProcessManager>,
    sink: Arc<dyn CoreEventSink>,
    state: Arc<Mutex<ConnectionStateSnapshot>>,
    session_traffic: Arc<Mutex<(u64, u64)>>, // (session_up, session_down)
    session: AsyncMutex<Option<ActiveSession>>,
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
        let process_mgr = Arc::new(MihomoProcessManager::new(Arc::clone(&db), paths.clone()));
        let sink_for_log = Arc::clone(&sink);
        let log_cb: LogCallback = Arc::new(move |entry| {
            sink_for_log.emit_log(&entry);
        });
        process_mgr.set_log_callback(log_cb);

        // Safe stale-process cleanup on startup (strictly scoped to Vectra's own exe path)
        process_mgr.cleanup_stale_process();

        let initial_mode = config_mgr
            .get_settings()
            .map(|s| s.proxy_mode)
            .unwrap_or_else(|_| "rule".to_string());
        let initial_version = inspect_installed_core(&paths).version;

        let initial_state = ConnectionStateSnapshot {
            status: ConnectionStatus::Disconnected,
            core_running: false,
            core_pid: None,
            core_version: initial_version,
            mixed_port: None,
            controller_port: None,
            active_profile_id: None,
            active_profile_name: None,
            active_node: None,
            mode: initial_mode,
            connected_since: None,
            error: None,
        };

        Arc::new(Self {
            db,
            paths,
            secrets,
            config_mgr,
            process_mgr,
            sink,
            state: Arc::new(Mutex::new(initial_state)),
            session_traffic: Arc::new(Mutex::new((0, 0))),
            session: AsyncMutex::new(None),
            op_lock: AsyncMutex::new(()),
        })
    }

    pub fn get_state(&self) -> ConnectionStateSnapshot {
        self.state.lock().unwrap().clone()
    }

    pub fn get_core_install_info(&self) -> CoreInstallInfo {
        inspect_installed_core(&self.paths)
    }

    pub async fn install_official_core(&self) -> AppResult<CoreInstallInfo> {
        if self.process_mgr.is_running().await {
            return Err(AppError::new(
                "CORE_BUSY",
                "请先断开代理并停止当前内核运行，再安装或更新内核",
            ));
        }
        let info = download_and_install_official(&self.paths).await?;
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
        let info = install_from_local_file(&self.paths, src_path)?;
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

    /// Runs `RuntimeConfigBuilder` + `mihomo -t` check against the currently active profile
    /// without starting the daemon.
    pub fn check_active_config(&self) -> AppResult<String> {
        let inputs = self.config_mgr.get_active_runtime_inputs()?;
        let secret = get_or_create_api_secret(&self.db, self.secrets.as_ref())?;
        let controller_port = find_free_loopback_port(19090)?;
        let built = RuntimeConfigBuilder::build(&inputs, controller_port, &secret)?;
        RuntimeConfigBuilder::validate_with_mihomo(
            &self.paths.core_exe_path(),
            &self.paths.runtime_dir,
            &built.runtime_yaml_path,
        )
    }

    /// Executes the full 10-step verified connection flow.
    pub async fn connect(self: &Arc<Self>) -> AppResult<ConnectionStateSnapshot> {
        let _op = self.op_lock.lock().await;

        if self.get_state().status == ConnectionStatus::Connected && self.process_mgr.is_running().await {
            return Ok(self.get_state());
        }

        // 1. Check installed Mihomo binary
        let core_info = inspect_installed_core(&self.paths);
        if !core_info.installed {
            let err = AppError::new(
                "CORE_NOT_INSTALLED",
                "尚未安装 Mihomo 代理内核，请先在「设置 → 内核设置」点击一键安装或手动导入内核",
            );
            self.set_error(&err.message);
            return Err(err);
        }

        // 2. Fetch active profile & settings from Phase 2 ConfigManager
        let inputs = match self.config_mgr.get_active_runtime_inputs() {
            Ok(v) => v,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        // 3. Check local proxy mixed port availability (do not silently collide!)
        let mixed_port = inputs.settings.mixed_port;
        if let Err(e) = ensure_loopback_port_available(mixed_port) {
            self.set_error(&e.message);
            return Err(e);
        }

        // Allocate free loopback API controller port (strictly 127.0.0.1)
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

        // 4. Generate per-install DPAPI-protected random API secret & build runtime.yaml
        let api_secret = match get_or_create_api_secret(&self.db, self.secrets.as_ref()) {
            Ok(sec) => sec,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        let built = match RuntimeConfigBuilder::build(&inputs, controller_port, &api_secret) {
            Ok(b) => b,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        for notice in &built.conflict_notices {
            let _ = logs_repo::append_log(&self.db, "info", "app", notice);
        }

        // 5. Run Mihomo pre-flight config check (`-t`)
        if let Err(e) = RuntimeConfigBuilder::validate_with_mihomo(
            &self.paths.core_exe_path(),
            &self.paths.runtime_dir,
            &built.runtime_yaml_path,
        ) {
            self.set_error(&e.message);
            return Err(e);
        }

        // 6. Launch Mihomo independent process
        let pid = match self.process_mgr.start(&built.runtime_yaml_path, None).await {
            Ok(p) => p,
            Err(e) => {
                self.set_error(&e.message);
                return Err(e);
            }
        };

        // 7. Wait for Mihomo REST API readiness (`GET /version`)
        let api = match MihomoApiClient::new(controller_port, api_secret) {
            Ok(c) => c,
            Err(e) => {
                let _ = self.process_mgr.stop().await;
                self.set_error(&e.message);
                return Err(e);
            }
        };

        let version_info = match wait_for_api_ready(&api, &self.process_mgr, Duration::from_secs(6)).await {
            Ok(v) => v,
            Err(e) => {
                let _ = self.process_mgr.stop().await;
                self.set_error(&e.message);
                return Err(e);
            }
        };

        // 8. Verify proxy listening port is actually accepting TCP connections
        if let Err(e) = wait_for_proxy_port_ready(mixed_port, Duration::from_secs(3)).await {
            let _ = self.process_mgr.stop().await;
            self.set_error(&e.message);
            return Err(e);
        }

        // 9. Apply persisted user node selections (best-effort for groups present in live core)
        for (group_name, selected_node) in &inputs.saved_selections {
            let _ = api.select_proxy(group_name, selected_node).await;
        }

        // Fetch live groups to determine true active node
        let groups = build_live_groups(&api, &inputs.profile_id, &self.config_mgr).await.unwrap_or_default();
        let active_node = resolve_active_node_label(&inputs.settings.proxy_mode, &groups);

        // Reset current-session counters before spawning single traffic/health watcher
        {
            let mut tr = self.session_traffic.lock().unwrap();
            *tr = (0, 0);
        }

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let bg_task = self.spawn_session_watcher(api.clone(), cancel_rx);

        {
            let mut sess = self.session.lock().await;
            // Cancel any leftover task defensively (prevents duplicate tasks)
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
                bg_cancel_tx: cancel_tx,
                bg_task: Some(bg_task),
            });
        }

        let connected_at = Utc::now().timestamp_millis();
        self.update_state(|s| {
            s.status = ConnectionStatus::Connected;
            s.core_running = true;
            s.core_pid = Some(pid);
            s.core_version = Some(version_info.version.clone());
            s.mixed_port = Some(mixed_port);
            s.controller_port = Some(controller_port);
            s.active_profile_id = Some(inputs.profile_id.clone());
            s.active_profile_name = Some(inputs.profile_name.clone());
            s.active_node = active_node;
            s.mode = inputs.settings.proxy_mode.clone();
            s.connected_since = Some(connected_at);
            s.error = None;
        });

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "app",
            &format!(
                "代理内核已就绪（Mihomo {}，本地混合端口 127.0.0.1:{}，配置「{}」）",
                version_info.version, mixed_port, inputs.profile_name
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

        // 1. Cancel background WebSocket traffic & health task cleanly
        if let Some(sess) = self.session.lock().await.take() {
            let _ = sess.bg_cancel_tx.send(true);
            if let Some(handle) = sess.bg_task {
                let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
            }
        }

        // 2. Persist current-session traffic into historical totals
        let (session_up, session_down) = {
            let mut tr = self.session_traffic.lock().unwrap();
            let pair = *tr;
            *tr = (0, 0);
            pair
        };
        if session_up > 0 || session_down > 0 {
            let _ = add_history_traffic(&self.db, session_up, session_down);
        }

        // 3. Stop Mihomo child process
        self.process_mgr.stop().await?;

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
            s.core_pid = None;
            s.mixed_port = None;
            s.controller_port = None;
            s.connected_since = None;
            s.error = None;
        });

        let _ = logs_repo::append_log(&self.db, "info", "app", "已停止代理内核并断开本地代理服务");
        Ok(self.get_state())
    }

    pub async fn restart(self: &Arc<Self>) -> AppResult<ConnectionStateSnapshot> {
        self.disconnect().await?;
        self.connect().await
    }

    /// Synchronous shutdown hook invoked on app exit to ensure zero orphan Mihomo processes.
    pub fn shutdown_sync(&self) {
        let (session_up, session_down) = *self.session_traffic.lock().unwrap();
        if session_up > 0 || session_down > 0 {
            let _ = add_history_traffic(&self.db, session_up, session_down);
        }
        self.process_mgr.stop_blocking();
    }

    // --- Live Proxy Control Methods ---

    pub async fn get_live_proxy_groups(&self) -> AppResult<Vec<LiveProxyGroup>> {
        let (api, profile_id) = self.require_active_api().await?;
        build_live_groups(&api, &profile_id, &self.config_mgr).await
    }

    pub async fn select_live_proxy(&self, group_name: &str, node_name: &str) -> AppResult<()> {
        let (api, profile_id) = self.require_active_api().await?;
        api.select_proxy(group_name, node_name).await?;

        // Persist verified node selection in SQLite so it restores across restarts
        self.config_mgr
            .save_proxy_selection(&profile_id, group_name, node_name)?;

        let groups = build_live_groups(&api, &profile_id, &self.config_mgr)
            .await
            .unwrap_or_default();
        let mode = self.get_state().mode;
        let active_node = resolve_active_node_label(&mode, &groups);
        self.update_state(|s| {
            s.active_node = active_node;
        });

        let _ = logs_repo::append_log(
            &self.db,
            "info",
            "core",
            &format!("策略组「{group_name}」已切换节点：{node_name}"),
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

        // Bounded concurrency (max 6 concurrent delay checks) to keep CPU/sockets lightweight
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

        // Persist user preference in SQLite first
        let mut settings = self.config_mgr.get_settings()?;
        settings.proxy_mode = mode.to_string();
        self.config_mgr.update_settings(settings)?;

        // If Mihomo is running, hot-patch mode via PATCH /configs and verify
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
            .take(300) // Cap payload size for snappy UI rendering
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

    pub async fn get_live_api_client_for_test(&self) -> Option<MihomoApiClient> {
        self.session.lock().await.as_ref().map(|s| s.api.clone())
    }

    pub async fn get_active_mixed_port(&self) -> Option<u16> {
        self.session.lock().await.as_ref().map(|s| s.mixed_port)
    }

    pub async fn get_active_controller_port(&self) -> Option<u16> {
        self.session.lock().await.as_ref().map(|s| s.controller_port)
    }

    /// Exposes the underlying `MihomoProcessManager` strictly for backend integration tests.
    pub fn process_manager(&self) -> &Arc<MihomoProcessManager> {
        &self.process_mgr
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

                // Check if Mihomo exited unexpectedly before (re)connecting WS
                if let Some(exit_code) = process_mgr.poll_exit().await {
                    let msg = format!("代理内核意外退出（退出码 {exit_code:?}），连接已中断");
                    let snapshot = {
                        let mut st = state.lock().unwrap();
                        st.status = ConnectionStatus::Error;
                        st.core_running = false;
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

                if *cancel_rx.borrow() {
                    break;
                }

                // If stream succeeded cleanly (cancelled), break; otherwise reconnect with backoff
                if stream_res.is_ok() {
                    break;
                }

                // Emit zero-speed disconnected WS notice while attempting reconnect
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

                // Wait for backoff or cancellation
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

    // Preserve profile group ordering when available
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

    // Sort groups by preferred YAML order, then alphabetically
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

    // Fallback to GLOBAL if config defined proxies without any custom proxy-groups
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

fn resolve_active_node_label(mode: &str, groups: &[LiveProxyGroup]) -> Option<String> {
    if mode.eq_ignore_ascii_case("direct") {
        return Some("直连（Direct）".to_string());
    }
    groups
        .first()
        .map(|g| {
            if g.selected.is_empty() {
                g.name.clone()
            } else {
                g.selected.clone()
            }
        })
}
