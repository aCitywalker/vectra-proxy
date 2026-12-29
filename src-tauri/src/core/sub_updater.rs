use crate::config::manager::{BatchUpdateItemResult, BatchUpdateSummary, ConfigManager};
use crate::core::proxy_core::{ConnectionStatus, ProxyCore};
use crate::database::models::ProfileDto;
use crate::database::runtime_state_repo::{
    load_auto_update_meta, save_auto_update_meta, PersistedAutoUpdateMeta,
};
use crate::database::{logs_repo, Database};
use crate::utils::error::{AppError, AppResult};
use crate::utils::redact::redact_sensitive_text;
use chrono::Utc;
use futures_util::future::join_all;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{watch, Semaphore};

/// Live snapshot of the subscription auto-update scheduler shown in SettingsView.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateStatusSnapshot {
    pub enabled: bool,
    pub interval_hours: u32,
    pub on_start: bool,
    pub is_running: bool,
    pub updating_profile_ids: Vec<String>,
    /// Timestamp (ms) of the last successful automatic/startup update, or `None` if never succeeded yet.
    pub last_auto_update_at: Option<i64>,
    /// Timestamp (ms) of the next scheduled automatic update, or `None` when disabled.
    pub next_scheduled_at: Option<i64>,
    pub last_succeeded: usize,
    pub last_failed: usize,
}

/// Per-profile update progress & completion event pushed to ProfilesView.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileUpdateEvent {
    pub profile_id: String,
    pub profile_name: String,
    /// One of: "idle" | "updating" | "success" | "failed"
    pub status: String,
    /// One of: "manual" | "startup" | "scheduled"
    pub trigger: String,
    pub error: Option<String>,
    /// Last successful update timestamp (preserved on failure).
    pub updated_at: Option<i64>,
    /// Last attempt timestamp (updated on both success and failure).
    pub last_attempt_at: Option<i64>,
    pub node_count: Option<i64>,
    /// True when the updated profile is currently active in a running Mihomo session;
    /// indicates new YAML is persisted on disk without forcibly restarting the proxy.
    pub running_config_pending_reload: bool,
}

pub trait SubUpdateEventSink: Send + Sync {
    fn emit_profile_update(&self, event: &ProfileUpdateEvent);
    fn emit_auto_update_status(&self, status: &AutoUpdateStatusSnapshot);
}

pub struct NoopSubUpdateEventSink;
impl SubUpdateEventSink for NoopSubUpdateEventSink {
    fn emit_profile_update(&self, _event: &ProfileUpdateEvent) {}
    fn emit_auto_update_status(&self, _status: &AutoUpdateStatusSnapshot) {}
}

/// Configurable timing knobs (production defaults vs fast deterministic test overrides).
#[derive(Debug, Clone)]
pub struct SchedulerTiming {
    pub startup_delay: Duration,
    pub retry_delay: Duration,
    pub per_profile_timeout: Duration,
    pub max_concurrency: usize,
    /// Optional duration override for periodic interval (used only in tests).
    pub interval_override: Option<Duration>,
}

impl Default for SchedulerTiming {
    fn default() -> Self {
        Self {
            startup_delay: Duration::from_secs(2),
            retry_delay: Duration::from_secs(2),
            per_profile_timeout: Duration::from_secs(60),
            max_concurrency: 3,
            interval_override: None,
        }
    }
}

struct SchedulerRuntimeState {
    active_batches: usize,
    inflight_profiles: HashSet<String>,
    next_scheduled_at: Option<i64>,
    last_auto_update_at: Option<i64>,
    last_succeeded: usize,
    last_failed: usize,
}

/// Unified Rust background scheduler for remote subscription updates.
///
/// Guarantees:
/// - Single background scheduler task guarded by `started` AtomicBool.
/// - At most 1 concurrent update per `profile_id` across manual / startup / scheduled triggers.
/// - Bounded batch concurrency via Tokio `Semaphore`.
/// - Moderate single transient retry for automatic updates (never infinite).
/// - Post-success hook reuses `ProxyCore::schedule_auto_delay_test` without ever
///   forcibly restarting Mihomo or disconnecting active proxy sessions.
/// - Immediate reschedule when settings change and clean cancellation on app shutdown.
pub struct SubscriptionUpdateScheduler {
    db: Arc<Database>,
    config_manager: Arc<ConfigManager>,
    proxy_core: Arc<ProxyCore>,
    sink: Arc<dyn SubUpdateEventSink>,
    timing: SchedulerTiming,
    state: Mutex<SchedulerRuntimeState>,
    started: AtomicBool,
    reschedule_tx: watch::Sender<u64>,
    reschedule_rx: watch::Receiver<u64>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
    scheduler_handle: Mutex<Option<TaskHandle>>,
    startup_handle: Mutex<Option<TaskHandle>>,
}

impl SubscriptionUpdateScheduler {
    pub fn new(
        db: Arc<Database>,
        config_manager: Arc<ConfigManager>,
        proxy_core: Arc<ProxyCore>,
        sink: Arc<dyn SubUpdateEventSink>,
    ) -> Arc<Self> {
        Self::with_timing(db, config_manager, proxy_core, sink, SchedulerTiming::default())
    }

    pub fn with_timing(
        db: Arc<Database>,
        config_manager: Arc<ConfigManager>,
        proxy_core: Arc<ProxyCore>,
        sink: Arc<dyn SubUpdateEventSink>,
        timing: SchedulerTiming,
    ) -> Arc<Self> {
        // Clear any stale `updating` statuses left behind by a previous unexpected shutdown
        let _ = config_manager.reset_stale_updating_statuses();

        let persisted = load_auto_update_meta(&db).unwrap_or_default();
        let (reschedule_tx, reschedule_rx) = watch::channel(0u64);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let scheduler = Arc::new(Self {
            db,
            config_manager,
            proxy_core,
            sink,
            timing,
            state: Mutex::new(SchedulerRuntimeState {
                active_batches: 0,
                inflight_profiles: HashSet::new(),
                next_scheduled_at: None,
                last_auto_update_at: persisted.last_auto_update_at,
                last_succeeded: persisted.last_succeeded,
                last_failed: persisted.last_failed,
            }),
            started: AtomicBool::new(false),
            reschedule_tx,
            reschedule_rx,
            shutdown_tx,
            shutdown_rx,
            scheduler_handle: Mutex::new(None),
            startup_handle: Mutex::new(None),
        });

        // Compute initial schedule synchronously so status is immediately accurate
        scheduler.recompute_next_schedule();
        scheduler
    }

    /// Starts the single background scheduler loop (idempotent; calling more than once is a no-op).
    /// Also triggers the non-blocking startup check if `auto_update_enabled && auto_update_on_start`.
    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }

        self.recompute_next_schedule();
        let initial_snapshot = self.get_status();
        self.sink.emit_auto_update_status(&initial_snapshot);

        // 1. Spawn the single periodic scheduler loop
        let sched_arc = Arc::clone(self);
        let loop_handle = spawn_compat(async move {
            sched_arc.run_periodic_loop().await;
        });
        if let Ok(mut guard) = self.scheduler_handle.lock() {
            *guard = Some(loop_handle);
        }

        // 2. Spawn non-blocking startup check if enabled
        if initial_snapshot.enabled && initial_snapshot.on_start {
            let startup_arc = Arc::clone(self);
            let startup_handle = spawn_compat(async move {
                startup_arc.run_startup_check().await;
            });
            if let Ok(mut guard) = self.startup_handle.lock() {
                *guard = Some(startup_handle);
            }
        }
    }

    /// Immediately recalculates `next_scheduled_at` and wakes the periodic loop after settings change.
    pub fn notify_settings_changed(&self) {
        self.recompute_next_schedule();
        let next_gen = self.reschedule_tx.borrow().wrapping_add(1);
        let _ = self.reschedule_tx.send(next_gen);
        let snapshot = self.get_status();
        self.sink.emit_auto_update_status(&snapshot);
    }

    /// Returns the current auto-update scheduler status snapshot.
    pub fn get_status(&self) -> AutoUpdateStatusSnapshot {
        let settings = self.config_manager.get_settings().unwrap_or_default();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut updating_ids: Vec<String> = st.inflight_profiles.iter().cloned().collect();
        updating_ids.sort();
        AutoUpdateStatusSnapshot {
            enabled: settings.auto_update_enabled,
            interval_hours: settings.auto_update_interval_hours,
            on_start: settings.auto_update_on_start,
            is_running: st.active_batches > 0 || !st.inflight_profiles.is_empty(),
            updating_profile_ids: updating_ids,
            last_auto_update_at: st.last_auto_update_at,
            next_scheduled_at: if settings.auto_update_enabled {
                st.next_scheduled_at
            } else {
                None
            },
            last_succeeded: st.last_succeeded,
            last_failed: st.last_failed,
        }
    }

    /// Returns whether the scheduler loop has been started (useful for tests/diagnostics).
    pub fn is_started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    /// Cancels all background update tasks and timer loops immediately on application exit.
    pub fn shutdown_sync(&self) {
        let _ = self.shutdown_tx.send(true);
        if let Ok(mut h) = self.scheduler_handle.lock() {
            if let Some(handle) = h.take() {
                handle.abort();
            }
        }
        if let Ok(mut h) = self.startup_handle.lock() {
            if let Some(handle) = h.take() {
                handle.abort();
            }
        }
        let _ = self.config_manager.reset_stale_updating_statuses();
    }

    /// Updates a single remote profile with per-profile deduplication, timeout/cancellation protection,
    /// optional single transient retry (for automatic triggers), and post-success auto delay-test wiring.
    /// NEVER forcibly restarts Mihomo or disconnects an active proxy session.
    pub async fn update_single_profile(
        self: &Arc<Self>,
        profile_id: &str,
        trigger: &str,
    ) -> AppResult<ProfileDto> {
        if *self.shutdown_rx.borrow() {
            return Err(AppError::new(
                "SCHEDULER_SHUTTING_DOWN",
                "应用正在退出，已取消订阅更新",
            ));
        }

        let existing = self
            .config_manager
            .get_profile_dto(profile_id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到要更新的订阅"))?;

        if existing.source_type != "remote" {
            return Err(AppError::new(
                "PROFILE_NOT_REMOTE",
                "本地导入的配置不支持远程更新",
            ));
        }

        // Strict per-profile concurrency lock across manual / startup / scheduled triggers
        let _inflight = InflightGuard::try_acquire(Arc::clone(self), profile_id).ok_or_else(
            || AppError::new("PROFILE_UPDATE_IN_PROGRESS", "该订阅正在更新中，请稍候"),
        )?;

        let _ = self.config_manager.mark_profile_updating(profile_id);
        self.sink.emit_profile_update(&ProfileUpdateEvent {
            profile_id: existing.id.clone(),
            profile_name: existing.name.clone(),
            status: "updating".to_string(),
            trigger: trigger.to_string(),
            error: None,
            updated_at: Some(existing.updated_at),
            last_attempt_at: existing.last_attempt_at,
            node_count: Some(existing.node_count),
            running_config_pending_reload: false,
        });
        self.sink.emit_auto_update_status(&self.get_status());

        let allow_retry = matches!(trigger, "scheduled" | "startup");
        let mut attempt = 0u8;

        let final_result = loop {
            attempt += 1;
            let mut shutdown_rx = self.shutdown_rx.clone();

            let attempt_res = tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => {
                    let _ = self.config_manager.reset_stale_updating_statuses();
                    Err(AppError::new("SCHEDULER_SHUTTING_DOWN", "应用正在退出，已中止订阅更新"))
                }
                res = tokio::time::timeout(
                    self.timing.per_profile_timeout,
                    self.config_manager.update_profile(profile_id),
                ) => {
                    match res {
                        Ok(inner) => inner,
                        Err(_) => {
                            let timeout_err = AppError::new(
                                "SUBSCRIPTION_TIMEOUT",
                                "下载订阅超时，已保留原配置",
                            );
                            if self.config_manager.get_profile_dto(profile_id).ok().flatten().is_some() {
                                let _ = crate::database::profiles_repo::mark_profile_error(
                                    &self.db,
                                    profile_id,
                                    &timeout_err.message,
                                );
                            }
                            Err(timeout_err)
                        }
                    }
                }
            };

            match attempt_res {
                Ok(dto) => break Ok(dto),
                Err(err) => {
                    let can_retry = allow_retry
                        && attempt == 1
                        && is_retryable_error(&err.code)
                        && !*self.shutdown_rx.borrow();

                    if !can_retry {
                        break Err(err);
                    }

                    // Moderate single transient retry after short cancellable backoff
                    let mut shutdown_wait = self.shutdown_rx.clone();
                    tokio::select! {
                        _ = wait_for_shutdown(&mut shutdown_wait) => {
                            let _ = self.config_manager.reset_stale_updating_statuses();
                            break Err(AppError::new("SCHEDULER_SHUTTING_DOWN", "应用正在退出，已中止重试"));
                        }
                        _ = tokio::time::sleep(self.timing.retry_delay) => {}
                    }

                    // Abort retry if profile was deleted while waiting
                    if self
                        .config_manager
                        .get_profile_dto(profile_id)
                        .ok()
                        .flatten()
                        .is_none()
                    {
                        break Err(AppError::new("PROFILE_NOT_FOUND", "订阅已删除，停止重试"));
                    }

                    let _ = self.config_manager.mark_profile_updating(profile_id);
                }
            }
        };

        match final_result {
            Ok(dto) => {
                // Distinguish persisted config update from running Mihomo config:
                // NEVER restart Mihomo or disconnect the user's active proxy session.
                let conn_state = self.proxy_core.get_state();
                let running_config_pending_reload = conn_state.status
                    == ConnectionStatus::Connected
                    && conn_state.active_profile_id.as_deref() == Some(profile_id);

                // Reuse existing decoupled auto delay-test pipeline (which in turn feeds AutoSelector
                // ONLY if the profile is in `auto` mode, leaving `manual` mode untouched).
                if dto.node_count > 0 {
                    let _ = self.proxy_core.schedule_auto_delay_test(&dto.id);
                }

                self.sink.emit_profile_update(&ProfileUpdateEvent {
                    profile_id: dto.id.clone(),
                    profile_name: dto.name.clone(),
                    status: "success".to_string(),
                    trigger: trigger.to_string(),
                    error: None,
                    updated_at: Some(dto.updated_at),
                    last_attempt_at: dto.last_attempt_at,
                    node_count: Some(dto.node_count),
                    running_config_pending_reload,
                });

                Ok(dto)
            }
            Err(err) => {
                let safe_msg = redact_sensitive_text(&err.message);
                let latest = self
                    .config_manager
                    .get_profile_dto(profile_id)
                    .ok()
                    .flatten();
                self.sink.emit_profile_update(&ProfileUpdateEvent {
                    profile_id: profile_id.to_string(),
                    profile_name: latest
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| existing.name.clone()),
                    status: "failed".to_string(),
                    trigger: trigger.to_string(),
                    error: Some(safe_msg),
                    updated_at: latest.as_ref().map(|p| p.updated_at).or(Some(existing.updated_at)),
                    last_attempt_at: latest.as_ref().and_then(|p| p.last_attempt_at),
                    node_count: latest.as_ref().map(|p| p.node_count).or(Some(existing.node_count)),
                    running_config_pending_reload: false,
                });
                Err(err)
            }
        }
    }

    /// Updates all remote profiles with bounded concurrency (`max_concurrency`), skipping local YAML profiles
    /// and never issuing duplicate HTTP requests for profiles already being updated.
    pub async fn update_all_remote_profiles(
        self: &Arc<Self>,
        trigger: &str,
    ) -> AppResult<BatchUpdateSummary> {
        if *self.shutdown_rx.borrow() {
            return Err(AppError::new(
                "SCHEDULER_SHUTTING_DOWN",
                "应用正在退出，已取消批量更新",
            ));
        }

        let _batch_guard = BatchGuard::enter(Arc::clone(self));
        let all = self.config_manager.list_profiles()?;
        let remotes: Vec<ProfileDto> = all
            .into_iter()
            .filter(|p| p.source_type == "remote")
            .collect();

        if remotes.is_empty() {
            let profiles = self.config_manager.list_profiles()?;
            return Ok(BatchUpdateSummary {
                total: 0,
                succeeded: 0,
                failed: 0,
                results: Vec::new(),
                profiles,
            });
        }

        let sem = Arc::new(Semaphore::new(self.timing.max_concurrency.max(1)));
        let trigger_owned = trigger.to_string();

        let tasks = remotes.into_iter().map(|profile| {
            let sched = Arc::clone(self);
            let sem = Arc::clone(&sem);
            let trig = trigger_owned.clone();
            async move {
                let _permit = match sem.acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => {
                        return (
                            false,
                            false,
                            BatchUpdateItemResult {
                                profile_id: profile.id,
                                profile_name: profile.name,
                                success: false,
                                error: Some("更新调度器已关闭".to_string()),
                            },
                        );
                    }
                };

                match sched.update_single_profile(&profile.id, &trig).await {
                    Ok(_) => (
                        true,
                        false,
                        BatchUpdateItemResult {
                            profile_id: profile.id,
                            profile_name: profile.name,
                            success: true,
                            error: None,
                        },
                    ),
                    Err(e) if e.code == "PROFILE_UPDATE_IN_PROGRESS" => {
                        // Already updating via another trigger: skip cleanly without duplicating request
                        (
                            false,
                            true,
                            BatchUpdateItemResult {
                                profile_id: profile.id,
                                profile_name: profile.name,
                                success: true,
                                error: None,
                            },
                        )
                    }
                    Err(e) => (
                        false,
                        false,
                        BatchUpdateItemResult {
                            profile_id: profile.id,
                            profile_name: profile.name,
                            success: false,
                            error: Some(redact_sensitive_text(&e.message)),
                        },
                    ),
                }
            }
        });

        let outcomes = join_all(tasks).await;
        let mut results = Vec::with_capacity(outcomes.len());
        let mut succeeded = 0usize;
        let mut failed = 0usize;

        for (ok, skipped, item) in outcomes {
            if skipped {
                continue;
            }
            if ok {
                succeeded += 1;
            } else {
                failed += 1;
            }
            results.push(item);
        }

        // Persist automatic update metadata only for scheduled/startup runs when at least 1 remote profile succeeded
        if matches!(trigger, "scheduled" | "startup") && (succeeded > 0 || failed > 0) {
            let now = Utc::now().timestamp_millis();
            let meta_to_save = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if succeeded > 0 {
                    st.last_auto_update_at = Some(now);
                }
                st.last_succeeded = succeeded;
                st.last_failed = failed;
                PersistedAutoUpdateMeta {
                    last_auto_update_at: st.last_auto_update_at,
                    last_succeeded: st.last_succeeded,
                    last_failed: st.last_failed,
                }
            };
            let _ = save_auto_update_meta(&self.db, &meta_to_save);

            let label = if trigger == "startup" {
                "启动自动检查订阅完成"
            } else {
                "定时自动更新订阅完成"
            };
            let _ = logs_repo::append_log(
                &self.db,
                if failed > 0 && succeeded == 0 {
                    "warn"
                } else {
                    "info"
                },
                "app",
                &format!("{label}：成功 {succeeded} 个，失败 {failed} 个"),
            );
        }

        drop(_batch_guard);
        self.sink.emit_auto_update_status(&self.get_status());

        let profiles = self.config_manager.list_profiles()?;
        Ok(BatchUpdateSummary {
            total: results.len(),
            succeeded,
            failed,
            results,
            profiles,
        })
    }

    // --- Internal scheduler loops ---

    fn current_interval(&self, interval_hours: u32) -> Duration {
        if let Some(override_dur) = self.timing.interval_override {
            return override_dur;
        }
        Duration::from_secs(u64::from(interval_hours.max(1)) * 3600)
    }

    fn recompute_next_schedule(&self) {
        let settings = self.config_manager.get_settings().unwrap_or_default();
        let next = if settings.auto_update_enabled {
            let dur = self.current_interval(settings.auto_update_interval_hours);
            Some(Utc::now().timestamp_millis() + dur.as_millis() as i64)
        } else {
            None
        };
        if let Ok(mut st) = self.state.lock() {
            st.next_scheduled_at = next;
        }
    }

    async fn run_startup_check(self: Arc<Self>) {
        let mut shutdown_rx = self.shutdown_rx.clone();
        if !self.timing.startup_delay.is_zero() {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => return,
                _ = tokio::time::sleep(self.timing.startup_delay) => {}
            }
        }
        if *self.shutdown_rx.borrow() {
            return;
        }
        let settings = self.config_manager.get_settings().unwrap_or_default();
        if !settings.auto_update_enabled || !settings.auto_update_on_start {
            return;
        }
        let _ = self.update_all_remote_profiles("startup").await;
    }

    async fn run_periodic_loop(self: Arc<Self>) {
        let mut reschedule_rx = self.reschedule_rx.clone();
        let mut shutdown_rx = self.shutdown_rx.clone();

        loop {
            if *shutdown_rx.borrow() {
                break;
            }

            let target_ms = {
                let settings = self.config_manager.get_settings().unwrap_or_default();
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if !settings.auto_update_enabled {
                    st.next_scheduled_at = None;
                    None
                } else {
                    if st.next_scheduled_at.is_none() {
                        let dur = self.current_interval(settings.auto_update_interval_hours);
                        st.next_scheduled_at =
                            Some(Utc::now().timestamp_millis() + dur.as_millis() as i64);
                    }
                    st.next_scheduled_at
                }
            };

            let Some(target) = target_ms else {
                // Disabled: park cheaply until settings change or shutdown
                tokio::select! {
                    _ = wait_for_shutdown(&mut shutdown_rx) => break,
                    res = reschedule_rx.changed() => {
                        if res.is_err() {
                            break;
                        }
                        continue;
                    }
                }
            };

            let now = Utc::now().timestamp_millis();
            let wait_ms = (target - now).max(0) as u64;

            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => break,
                res = reschedule_rx.changed() => {
                    if res.is_err() {
                        break;
                    }
                    continue;
                }
                _ = tokio::time::sleep(Duration::from_millis(wait_ms)) => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    let settings = self.config_manager.get_settings().unwrap_or_default();
                    if !settings.auto_update_enabled {
                        continue;
                    }
                    let _ = self.update_all_remote_profiles("scheduled").await;
                    // Schedule the next run cleanly based on latest settings
                    self.recompute_next_schedule();
                    self.sink.emit_auto_update_status(&self.get_status());
                }
            }
        }
    }
}

struct InflightGuard {
    scheduler: Arc<SubscriptionUpdateScheduler>,
    profile_id: String,
}

impl InflightGuard {
    fn try_acquire(scheduler: Arc<SubscriptionUpdateScheduler>, profile_id: &str) -> Option<Self> {
        let mut st = scheduler.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.inflight_profiles.contains(profile_id) {
            return None;
        }
        st.inflight_profiles.insert(profile_id.to_string());
        drop(st);
        Some(Self {
            scheduler,
            profile_id: profile_id.to_string(),
        })
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if let Ok(mut st) = self.scheduler.state.lock() {
            st.inflight_profiles.remove(&self.profile_id);
        }
        self.scheduler
            .sink
            .emit_auto_update_status(&self.scheduler.get_status());
    }
}

struct BatchGuard {
    scheduler: Arc<SubscriptionUpdateScheduler>,
}

impl BatchGuard {
    fn enter(scheduler: Arc<SubscriptionUpdateScheduler>) -> Self {
        if let Ok(mut st) = scheduler.state.lock() {
            st.active_batches = st.active_batches.saturating_add(1);
        }
        scheduler
            .sink
            .emit_auto_update_status(&scheduler.get_status());
        Self { scheduler }
    }
}

impl Drop for BatchGuard {
    fn drop(&mut self) {
        if let Ok(mut st) = self.scheduler.state.lock() {
            st.active_batches = st.active_batches.saturating_sub(1);
        }
        self.scheduler
            .sink
            .emit_auto_update_status(&self.scheduler.get_status());
    }
}

fn is_retryable_error(code: &str) -> bool {
    matches!(
        code,
        "SUBSCRIPTION_TIMEOUT"
            | "SUBSCRIPTION_CONNECT_FAILED"
            | "SUBSCRIPTION_DOWNLOAD_FAILED"
            | "SUBSCRIPTION_READ_FAILED"
            | "SUBSCRIPTION_HTTP_ERROR"
    )
}

async fn wait_for_shutdown(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

enum TaskHandle {
    Tokio(tokio::task::JoinHandle<()>),
    Tauri(tauri::async_runtime::JoinHandle<()>),
}

impl TaskHandle {
    fn abort(&self) {
        match self {
            Self::Tokio(h) => h.abort(),
            Self::Tauri(h) => h.abort(),
        }
    }
}

fn spawn_compat<F>(fut: F) -> TaskHandle
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        TaskHandle::Tokio(handle.spawn(fut))
    } else {
        TaskHandle::Tauri(tauri::async_runtime::spawn(fut))
    }
}
