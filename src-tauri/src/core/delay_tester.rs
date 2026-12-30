use crate::core::auto_selector::{CandidateMetric, NodeDelaySample};
use crate::database::models::ParsedProxyNode;
use crate::database::{logs_repo, profiles_repo, DataPaths, Database};
use crate::proxy::api_client::{DelayTestResult, MihomoApiClient};
use crate::proxy::installer::verify_and_cache_core;
use crate::proxy::runtime_config::RuntimeConfigBuilder;
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};
use uuid::Uuid;

#[cfg(target_os = "windows")]
use crate::platform::windows::process_guard::ProcessJobGuard;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const AUTO_TEST_CONCURRENCY: usize = 6;
const DEFAULT_DELAY_TIMEOUT_MS: u32 = 5000;
const MAX_NODE_HISTORY_SAMPLES: usize = 5;

#[derive(Debug, Clone, Default)]
struct NodeHistoryRecord {
    latest_status: String,
    latest_delay_ms: Option<u32>,
    latest_updated_at: i64,
    consecutive_failures: u32,
    samples: VecDeque<NodeDelaySample>,
}

impl NodeHistoryRecord {
    fn push_sample(&mut self, status: &str, delay_ms: Option<u32>, tested_at: i64) {
        self.latest_status = status.to_string();
        self.latest_delay_ms = delay_ms;
        self.latest_updated_at = tested_at;
        if status == "ok" && delay_ms.is_some_and(|d| d > 0) {
            self.consecutive_failures = 0;
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        }
        if self.samples.len() >= MAX_NODE_HISTORY_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(NodeDelaySample {
            status: status.to_string(),
            delay_ms,
            tested_at,
        });
    }

    fn to_candidate_metric(&self, node_name: &str) -> CandidateMetric {
        CandidateMetric {
            node_name: node_name.to_string(),
            latest_status: self.latest_status.clone(),
            latest_delay_ms: self.latest_delay_ms,
            latest_updated_at: self.latest_updated_at,
            consecutive_failures: self.consecutive_failures,
            recent_samples: self.samples.iter().cloned().collect(),
        }
    }
}

/// Callback fired ONCE when a full batch delay test completes for a `profile_id`.
pub type BatchCompleteCallback = Arc<dyn Fn(String) + Send + Sync>;

/// Built-in Clash/Mihomo virtual policies that should not be latency-probed as remote nodes.
fn is_builtin_policy(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE"
    )
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDelayEntry {
    pub node_name: String,
    /// `"untested" | "pending" | "testing" | "ok" | "timeout" | "error"`
    pub status: String,
    pub delay_ms: Option<u32>,
    pub message: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDelayTaskSnapshot {
    pub profile_id: String,
    pub profile_name: String,
    pub task_id: String,
    /// `"auto" | "manual"`
    pub trigger: String,
    /// `"idle" | "running" | "completed" | "cancelled" | "failed"`
    pub status: String,
    pub total: usize,
    pub completed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub error: Option<String>,
    pub results: HashMap<String, NodeDelayEntry>,
}

struct InternalProfileDelayState {
    profile_id: String,
    profile_name: String,
    profile_updated_at: i64,
    task_id: String,
    trigger: String,
    status: String,
    total: usize,
    completed: usize,
    succeeded: usize,
    failed: usize,
    error: Option<String>,
    results: HashMap<String, NodeDelayEntry>,
    cancel_tx: Option<watch::Sender<bool>>,
}

impl InternalProfileDelayState {
    fn to_snapshot(&self) -> ProfileDelayTaskSnapshot {
        ProfileDelayTaskSnapshot {
            profile_id: self.profile_id.clone(),
            profile_name: self.profile_name.clone(),
            task_id: self.task_id.clone(),
            trigger: self.trigger.clone(),
            status: self.status.clone(),
            total: self.total,
            completed: self.completed,
            succeeded: self.succeeded,
            failed: self.failed,
            error: self.error.clone(),
            results: self.results.clone(),
        }
    }
}

/// Callback invoked whenever a delay-test task changes progress or finishes a single node.
pub type DelayEventCallback = Arc<dyn Fn(&ProfileDelayTaskSnapshot) + Send + Sync>;

/// Callback to borrow the live connected `MihomoApiClient` ONLY if the formal proxy is currently
/// connected AND running the exact `profile_id` being tested (zero extra process reuse!).
pub type LiveApiLookup = Arc<
    dyn Fn(&str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<MihomoApiClient>> + Send>>
        + Send
        + Sync,
>;

struct ActiveProbeHandle {
    child: Child,
    #[cfg(target_os = "windows")]
    _job_guard: Option<ProcessJobGuard>,
    probe_dir: PathBuf,
}

impl ActiveProbeHandle {
    async fn stop_and_cleanup(mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
        let _ = fs::remove_dir_all(&self.probe_dir);
    }

    fn stop_blocking(mut self) {
        let _ = self.child.start_kill();
        let _ = fs::remove_dir_all(&self.probe_dir);
    }
}

/// Unified, per-profile isolated delay-test task engine supporting BOTH automatic post-import
/// testing AND manual re-testing without requiring an active system proxy or TUN connection.
///
/// Key guarantees:
/// - Reuses the formal connected Mihomo API when testing the currently connected profile.
/// - Otherwise serializes a single short-lived Job-Object-guarded loopback probe core
///   (`tun.enable = false`, zero Windows system proxy calls, zero impact on any live connection).
/// - Deduplicates identical auto triggers, cancels superseded tasks on profile update/re-import,
///   prevents per-node manual/auto collisions, and cleans up all probe processes on app exit.
pub struct DelayTestManager {
    db: Arc<Database>,
    paths: DataPaths,
    on_update: DelayEventCallback,
    on_batch_complete: Arc<Mutex<Option<BatchCompleteCallback>>>,
    lookup_live_api: LiveApiLookup,
    tasks: Arc<Mutex<HashMap<String, InternalProfileDelayState>>>,
    history: Arc<Mutex<HashMap<String, HashMap<String, NodeHistoryRecord>>>>,
    inflight_nodes: Arc<Mutex<HashSet<(String, String)>>>,
    probe_exec_lock: Arc<AsyncMutex<()>>,
    active_probe: Arc<Mutex<Option<ActiveProbeHandle>>>,
}

impl DelayTestManager {
    pub fn new(
        db: Arc<Database>,
        paths: DataPaths,
        on_update: DelayEventCallback,
        lookup_live_api: LiveApiLookup,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            paths,
            on_update,
            on_batch_complete: Arc::new(Mutex::new(None)),
            lookup_live_api,
            tasks: Arc::new(Mutex::new(HashMap::new())),
            history: Arc::new(Mutex::new(HashMap::new())),
            inflight_nodes: Arc::new(Mutex::new(HashSet::new())),
            probe_exec_lock: Arc::new(AsyncMutex::new(())),
            active_probe: Arc::new(Mutex::new(None)),
        })
    }

    pub fn set_batch_complete_callback(&self, cb: BatchCompleteCallback) {
        if let Ok(mut guard) = self.on_batch_complete.lock() {
            *guard = Some(cb);
        }
    }

    pub fn is_profile_testing(&self, profile_id: &str) -> bool {
        self.tasks
            .lock()
            .unwrap()
            .get(profile_id)
            .is_some_and(|s| s.status == "running")
    }

    /// Returns per-profile isolated candidate delay metrics (including recent history &
    /// consecutive failure count) for the AutoSelector engine.
    pub fn get_candidate_metrics(&self, profile_id: &str) -> HashMap<String, CandidateMetric> {
        let guard = self.history.lock().unwrap();
        let Some(map) = guard.get(profile_id) else {
            return HashMap::new();
        };
        map.iter()
            .map(|(name, rec)| (name.clone(), rec.to_candidate_metric(name)))
            .collect()
    }

    /// Records a completed node delay measurement into the per-profile history window.
    pub fn record_node_measurement(
        &self,
        profile_id: &str,
        node_name: &str,
        status: &str,
        delay_ms: Option<u32>,
        tested_at: i64,
    ) {
        let mut hist = self.history.lock().unwrap();
        let profile_map = hist.entry(profile_id.to_string()).or_default();
        profile_map
            .entry(node_name.to_string())
            .or_default()
            .push_sample(status, delay_ms, tested_at);
    }

    /// Returns all per-profile delay-test snapshots currently held in memory.
    pub fn list_snapshots(&self) -> Vec<ProfileDelayTaskSnapshot> {
        let guard = self.tasks.lock().unwrap();
        guard.values().map(|s| s.to_snapshot()).collect()
    }

    /// Returns the delay-test snapshot for a specific profile, if any.
    pub fn get_snapshot(&self, profile_id: &str) -> Option<ProfileDelayTaskSnapshot> {
        let guard = self.tasks.lock().unwrap();
        guard.get(profile_id).map(|s| s.to_snapshot())
    }

    /// Cancels and removes delay-test state and history for a deleted profile.
    pub fn cancel_and_remove_profile(&self, profile_id: &str) {
        let mut guard = self.tasks.lock().unwrap();
        if let Some(prev) = guard.remove(profile_id) {
            if let Some(tx) = prev.cancel_tx {
                let _ = tx.send(true);
            }
        }
        self.history.lock().unwrap().remove(profile_id);
        let mut inflight = self.inflight_nodes.lock().unwrap();
        inflight.retain(|(pid, _)| pid != profile_id);
    }

    /// Cancels any active task for a specific profile (e.g., before formal disconnect or
    /// when replacing a task) without removing already completed results.
    pub fn cancel_profile_task(&self, profile_id: &str) {
        let mut guard = self.tasks.lock().unwrap();
        if let Some(state) = guard.get_mut(profile_id) {
            if state.status == "running" {
                if let Some(tx) = state.cancel_tx.take() {
                    let _ = tx.send(true);
                }
                state.status = "cancelled".to_string();
                let snap = state.to_snapshot();
                drop(guard);
                (self.on_update)(&snap);
            }
        }
    }

    /// Cancels `profile_id`'s task and waits on `probe_exec_lock` so any in-flight ephemeral probe
    /// startup finishes bailing out and no lingering `mihomo.exe` handle survives a disconnect.
    pub async fn cancel_profile_task_and_wait_probe(&self, profile_id: &str) {
        self.cancel_profile_task(profile_id);
        // Stop any already-registered probe first
        let probe_to_stop = self.active_probe.lock().unwrap().take();
        if let Some(h) = probe_to_stop {
            h.stop_and_cleanup().await;
        }
        // Synchronize with `probe_exec_lock` to ensure no concurrent `start_ephemeral_probe_core`
        // is still mid-spawn for the cancelled task
        let _lock = self.probe_exec_lock.lock().await;
        let probe_after = self.active_probe.lock().unwrap().take();
        if let Some(h) = probe_after {
            h.stop_and_cleanup().await;
        }
    }

    /// Cancels ALL active delay-test tasks and terminates any running probe process immediately
    /// (called during app shutdown).
    pub fn shutdown_sync(&self) {
        {
            let mut guard = self.tasks.lock().unwrap();
            for state in guard.values_mut() {
                if let Some(tx) = state.cancel_tx.take() {
                    let _ = tx.send(true);
                }
                if state.status == "running" {
                    state.status = "cancelled".to_string();
                }
            }
        }
        if let Some(probe) = self.active_probe.lock().unwrap().take() {
            probe.stop_blocking();
        }
    }

    /// Schedules an automatic full-profile delay test immediately after a profile is imported
    /// or updated. Deduplicates identical triggers for the same profile revision, cancels older
    /// tasks if the profile was updated, and skips profiles with zero testable nodes.
    pub fn schedule_auto_test(
        self: &Arc<Self>,
        profile_id: &str,
        timeout_ms: u32,
    ) -> AppResult<Option<ProfileDelayTaskSnapshot>> {
        let Some(record) = profiles_repo::get_profile(&self.db, profile_id)? else {
            return Ok(None);
        };

        let parsed_nodes: Vec<ParsedProxyNode> =
            serde_json::from_str(&record.nodes_json).unwrap_or_default();
        let node_names = collect_unique_testable_nodes(&parsed_nodes);
        if node_names.is_empty() {
            return Ok(None);
        }

        // Deduplicate: if an auto task is already running for this exact profile revision, reuse it!
        {
            let guard = self.tasks.lock().unwrap();
            if let Some(existing) = guard.get(profile_id) {
                if existing.status == "running"
                    && existing.trigger == "auto"
                    && existing.profile_updated_at == record.updated_at
                {
                    return Ok(Some(existing.to_snapshot()));
                }
            }
        }

        let snap = self.launch_batch_task(
            record.id,
            record.name,
            record.updated_at,
            self.paths.profile_yaml_path(&record.file_name),
            node_names,
            "auto",
            true,
            timeout_ms,
        )?;
        Ok(Some(snap))
    }

    /// Starts a manual batch delay test for a specific profile (either a subset of nodes in a
    /// proxy group or all nodes in the profile). Cancels any conflicting running task for that
    /// profile and shares the exact same real-time event stream.
    pub fn start_manual_batch_test(
        self: &Arc<Self>,
        profile_id: &str,
        node_names: Option<Vec<String>>,
        timeout_ms: u32,
    ) -> AppResult<ProfileDelayTaskSnapshot> {
        let record = profiles_repo::get_profile(&self.db, profile_id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到指定的订阅配置"))?;

        let parsed_nodes: Vec<ParsedProxyNode> =
            serde_json::from_str(&record.nodes_json).unwrap_or_default();
        let all_profile_nodes = collect_unique_testable_nodes(&parsed_nodes);

        let target_nodes: Vec<String> = match node_names {
            Some(requested) => {
                let mut seen = HashSet::new();
                requested
                    .into_iter()
                    .filter(|n| !is_builtin_policy(n) && seen.insert(n.clone()))
                    .collect()
            }
            None => all_profile_nodes,
        };

        if target_nodes.is_empty() {
            return Err(AppError::new("NO_TESTABLE_NODES", "当前配置中没有可测速的代理节点"));
        }

        self.launch_batch_task(
            record.id,
            record.name,
            record.updated_at,
            self.paths.profile_yaml_path(&record.file_name),
            target_nodes,
            "manual",
            false,
            timeout_ms,
        )
    }

    /// Tests a single node belonging to `profile_id` without conflicting with an in-flight auto
    /// test on the exact same `(profile_id, node_name)`. Works whether proxy is Connected or not!
    pub async fn test_single_node(
        self: &Arc<Self>,
        profile_id: &str,
        node_name: &str,
        timeout_ms: u32,
    ) -> AppResult<DelayTestResult> {
        let record = profiles_repo::get_profile(&self.db, profile_id)?
            .ok_or_else(|| AppError::new("PROFILE_NOT_FOUND", "未找到指定的订阅配置"))?;

        let key = (profile_id.to_string(), node_name.to_string());
        {
            let mut inflight = self.inflight_nodes.lock().unwrap();
            if !inflight.insert(key.clone()) {
                return Err(AppError::new(
                    "NODE_TEST_IN_PROGRESS",
                    format!("节点「{node_name}」正在测速中，请稍候"),
                ));
            }
        }

        let now = Utc::now().timestamp_millis();
        {
            let mut guard = self.tasks.lock().unwrap();
            let entry = guard
                .entry(profile_id.to_string())
                .or_insert_with(|| InternalProfileDelayState {
                    profile_id: record.id.clone(),
                    profile_name: record.name.clone(),
                    profile_updated_at: record.updated_at,
                    task_id: Uuid::new_v4().to_string(),
                    trigger: "manual".to_string(),
                    status: "idle".to_string(),
                    total: 1,
                    completed: 0,
                    succeeded: 0,
                    failed: 0,
                    error: None,
                    results: HashMap::new(),
                    cancel_tx: None,
                });
            entry.results.insert(
                node_name.to_string(),
                NodeDelayEntry {
                    node_name: node_name.to_string(),
                    status: "testing".to_string(),
                    delay_ms: None,
                    message: None,
                    updated_at: now,
                },
            );
            let snap = entry.to_snapshot();
            drop(guard);
            (self.on_update)(&snap);
        }

        let test_res = self
            .execute_single_node_with_api(
                profile_id,
                &self.paths.profile_yaml_path(&record.file_name),
                node_name,
                timeout_ms,
            )
            .await;

        self.inflight_nodes.lock().unwrap().remove(&key);

        let result = match test_res {
            Ok(r) => r,
            Err(e) => DelayTestResult {
                node_name: node_name.to_string(),
                status: "error".to_string(),
                delay_ms: None,
                message: Some(e.message),
            },
        };

        let done_at = Utc::now().timestamp_millis();
        self.record_node_measurement(
            profile_id,
            node_name,
            &result.status,
            result.delay_ms,
            done_at,
        );
        {
            let mut guard = self.tasks.lock().unwrap();
            if let Some(state) = guard.get_mut(profile_id) {
                state.results.insert(
                    node_name.to_string(),
                    NodeDelayEntry {
                        node_name: node_name.to_string(),
                        status: result.status.clone(),
                        delay_ms: result.delay_ms,
                        message: result.message.clone(),
                        updated_at: done_at,
                    },
                );
                let snap = state.to_snapshot();
                drop(guard);
                (self.on_update)(&snap);
            }
        }

        Ok(result)
    }

    async fn execute_single_node_with_api(
        &self,
        profile_id: &str,
        raw_yaml_path: &Path,
        node_name: &str,
        timeout_ms: u32,
    ) -> AppResult<DelayTestResult> {
        // 1. Prefer existing connected Mihomo API if it is already running this exact profile
        if let Some(api) = (self.lookup_live_api)(profile_id).await {
            return Ok(api.test_delay(node_name, None, timeout_ms).await);
        }

        // 2. Otherwise serialize a clean short-lived loopback probe core
        let _probe_lock = self.probe_exec_lock.lock().await;
        if let Some(api) = (self.lookup_live_api)(profile_id).await {
            return Ok(api.test_delay(node_name, None, timeout_ms).await);
        }

        let (api, probe_handle) = self.start_ephemeral_probe_core(profile_id, raw_yaml_path).await?;
        *self.active_probe.lock().unwrap() = Some(probe_handle);

        let res = api.test_delay(node_name, None, timeout_ms).await;

        let probe_to_stop = self.active_probe.lock().unwrap().take();
        if let Some(h) = probe_to_stop {
            h.stop_and_cleanup().await;
        }
        Ok(res)
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_batch_task(
        self: &Arc<Self>,
        profile_id: String,
        profile_name: String,
        profile_updated_at: i64,
        raw_yaml_path: PathBuf,
        node_names: Vec<String>,
        trigger: &str,
        reset_existing_results: bool,
        timeout_ms: u32,
    ) -> AppResult<ProfileDelayTaskSnapshot> {
        let task_id = Uuid::new_v4().to_string();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let now = Utc::now().timestamp_millis();

        let initial_snap = {
            if reset_existing_results {
                // Prune history entries for nodes that were removed in a refreshed subscription
                let valid_set: HashSet<&str> = node_names.iter().map(String::as_str).collect();
                if let Some(pmap) = self.history.lock().unwrap().get_mut(&profile_id) {
                    pmap.retain(|k, _| valid_set.contains(k.as_str()));
                }
            }
            let mut guard = self.tasks.lock().unwrap();
            let mut results = if reset_existing_results {
                HashMap::new()
            } else {
                guard
                    .get(&profile_id)
                    .map(|s| s.results.clone())
                    .unwrap_or_default()
            };

            // Cancel previous running task for this exact profile so stale results cannot overwrite
            if let Some(prev) = guard.get_mut(&profile_id) {
                if let Some(old_tx) = prev.cancel_tx.take() {
                    let _ = old_tx.send(true);
                }
            }

            // Initialize target nodes as `pending`
            for name in &node_names {
                results.insert(
                    name.clone(),
                    NodeDelayEntry {
                        node_name: name.clone(),
                        status: "pending".to_string(),
                        delay_ms: None,
                        message: None,
                        updated_at: now,
                    },
                );
            }

            let state = InternalProfileDelayState {
                profile_id: profile_id.clone(),
                profile_name: profile_name.clone(),
                profile_updated_at,
                task_id: task_id.clone(),
                trigger: trigger.to_string(),
                status: "running".to_string(),
                total: node_names.len(),
                completed: 0,
                succeeded: 0,
                failed: 0,
                error: None,
                results,
                cancel_tx: Some(cancel_tx),
            };
            let snap = state.to_snapshot();
            guard.insert(profile_id.clone(), state);
            snap
        };

        (self.on_update)(&initial_snap);

        let mgr = Arc::clone(self);
        let pid_clone = profile_id.clone();
        let tid_clone = task_id.clone();
        let pname_clone = profile_name.clone();
        let effective_timeout = if timeout_ms == 0 {
            DEFAULT_DELAY_TIMEOUT_MS
        } else {
            timeout_ms
        };

        let fut = async move {
            mgr.run_batch_task_worker(
                pid_clone,
                pname_clone,
                tid_clone,
                raw_yaml_path,
                node_names,
                effective_timeout,
                cancel_rx,
            )
            .await;
        };

        // Defense-in-depth: works both inside a Tokio runtime (tests / async commands) AND
        // from synchronous threads (Tauri's global async_runtime), preventing any "no reactor" panic!
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(fut);
        } else {
            tauri::async_runtime::spawn(fut);
        }

        Ok(initial_snap)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_batch_task_worker(
        self: Arc<Self>,
        profile_id: String,
        profile_name: String,
        task_id: String,
        raw_yaml_path: PathBuf,
        node_names: Vec<String>,
        timeout_ms: u32,
        cancel_rx: watch::Receiver<bool>,
    ) {
        if *cancel_rx.borrow() || !self.is_current_task(&profile_id, &task_id) {
            return;
        }

        // Decide API source: reuse live connected Mihomo if same profile, else serialized probe core
        let live_api = (self.lookup_live_api)(&profile_id).await;
        let (_probe_guard, api, owns_probe) = if let Some(api) = live_api {
            (None, api, false)
        } else {
            let guard = self.probe_exec_lock.clone().lock_owned().await;
            if *cancel_rx.borrow() || !self.is_current_task(&profile_id, &task_id) {
                return;
            }
            // Re-check live API in case user connected to this profile while waiting for lock
            if let Some(api) = (self.lookup_live_api)(&profile_id).await {
                drop(guard);
                (None, api, false)
            } else {
                match self.start_ephemeral_probe_core(&profile_id, &raw_yaml_path).await {
                    Ok((api, handle)) => {
                        if *cancel_rx.borrow() || !self.is_current_task(&profile_id, &task_id) {
                            handle.stop_and_cleanup().await;
                            return;
                        }
                        *self.active_probe.lock().unwrap() = Some(handle);
                        (Some(guard), api, true)
                    }
                    Err(e) => {
                        self.mark_task_failed(&profile_id, &task_id, e.message);
                        return;
                    }
                }
            }
        };

        let sem = Arc::new(Semaphore::new(AUTO_TEST_CONCURRENCY));
        let mut handles = Vec::with_capacity(node_names.len());

        for node_name in node_names {
            if *cancel_rx.borrow() || !self.is_current_task(&profile_id, &task_id) {
                break;
            }

            let permit = match Arc::clone(&sem).acquire_owned().await {
                Ok(p) => p,
                Err(_) => break,
            };

            if *cancel_rx.borrow() || !self.is_current_task(&profile_id, &task_id) {
                drop(permit);
                break;
            }

            let mgr_c = Arc::clone(&self);
            let api_c = api.clone();
            let pid_c = profile_id.clone();
            let tid_c = task_id.clone();
            let cancel_c = cancel_rx.clone();

            handles.push(tokio::spawn(async move {
                let _permit = permit;
                if *cancel_c.borrow() || !mgr_c.is_current_task(&pid_c, &tid_c) {
                    return;
                }

                let inflight_key = (pid_c.clone(), node_name.clone());
                {
                    let mut inflight = mgr_c.inflight_nodes.lock().unwrap();
                    inflight.insert(inflight_key.clone());
                }

                mgr_c.update_node_status(&pid_c, &tid_c, &node_name, "testing", None, None, false);

                let res = tokio::select! {
                    r = api_c.test_delay(&node_name, None, timeout_ms) => Some(r),
                    _ = wait_cancelled(cancel_c.clone()) => None,
                };

                mgr_c.inflight_nodes.lock().unwrap().remove(&inflight_key);

                if let Some(r) = res {
                    if !*cancel_c.borrow() && mgr_c.is_current_task(&pid_c, &tid_c) {
                        mgr_c.update_node_status(
                            &pid_c,
                            &tid_c,
                            &node_name,
                            &r.status,
                            r.delay_ms,
                            r.message,
                            true,
                        );
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }

        // Always terminate and clean up ephemeral probe core & temp YAML immediately
        if owns_probe {
            let probe_to_stop = self.active_probe.lock().unwrap().take();
            if let Some(h) = probe_to_stop {
                h.stop_and_cleanup().await;
            }
        }

        // Mark task completed if still current and not cancelled
        let final_snap = {
            let mut guard = self.tasks.lock().unwrap();
            if let Some(state) = guard.get_mut(&profile_id) {
                if state.task_id == task_id && state.status == "running" {
                    state.status = if *cancel_rx.borrow() {
                        "cancelled".to_string()
                    } else {
                        "completed".to_string()
                    };
                    state.cancel_tx = None;
                    Some(state.to_snapshot())
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(snap) = final_snap {
            (self.on_update)(&snap);
            if snap.status == "completed" {
                let _ = logs_repo::append_log(
                    &self.db,
                    "info",
                    "app",
                    &format!(
                        "订阅「{}」节点测速完成：成功 {}/{}，失败 {}",
                        profile_name, snap.succeeded, snap.total, snap.failed
                    ),
                );
                let cb = self.on_batch_complete.lock().ok().and_then(|g| g.clone());
                if let Some(callback) = cb {
                    callback(profile_id);
                }
            }
        }
    }

    fn is_current_task(&self, profile_id: &str, task_id: &str) -> bool {
        self.tasks
            .lock()
            .unwrap()
            .get(profile_id)
            .is_some_and(|s| s.task_id == task_id && s.status == "running")
    }

    #[allow(clippy::too_many_arguments)]
    fn update_node_status(
        &self,
        profile_id: &str,
        task_id: &str,
        node_name: &str,
        status: &str,
        delay_ms: Option<u32>,
        message: Option<String>,
        is_terminal: bool,
    ) {
        let snap = {
            let mut guard = self.tasks.lock().unwrap();
            let Some(state) = guard.get_mut(profile_id) else {
                return;
            };
            if state.task_id != task_id {
                return;
            }

            let now = Utc::now().timestamp_millis();
            state.results.insert(
                node_name.to_string(),
                NodeDelayEntry {
                    node_name: node_name.to_string(),
                    status: status.to_string(),
                    delay_ms,
                    message,
                    updated_at: now,
                },
            );

            if is_terminal {
                self.record_node_measurement(profile_id, node_name, status, delay_ms, now);
                state.completed += 1;
                if status == "ok" {
                    state.succeeded += 1;
                } else {
                    state.failed += 1;
                }
            }

            state.to_snapshot()
        };

        (self.on_update)(&snap);
    }

    fn mark_task_failed(&self, profile_id: &str, task_id: &str, error_msg: String) {
        let snap = {
            let mut guard = self.tasks.lock().unwrap();
            let Some(state) = guard.get_mut(profile_id) else {
                return;
            };
            if state.task_id != task_id {
                return;
            }
            state.status = "failed".to_string();
            state.error = Some(error_msg.clone());
            state.cancel_tx = None;
            let now = Utc::now().timestamp_millis();
            for entry in state.results.values_mut() {
                if entry.status == "pending" || entry.status == "testing" {
                    entry.status = "error".to_string();
                    entry.message = Some(error_msg.clone());
                    entry.updated_at = now;
                }
            }
            state.to_snapshot()
        };
        (self.on_update)(&snap);
        let _ = logs_repo::append_log(
            &self.db,
            "warning",
            "app",
            &format!("自动节点测速未能启动：{}", error_msg),
        );
    }

    async fn start_ephemeral_probe_core(
        &self,
        profile_id: &str,
        raw_yaml_path: &Path,
    ) -> AppResult<(MihomoApiClient, ActiveProbeHandle)> {
        let core_info = verify_and_cache_core(&self.db, &self.paths)?;
        if !core_info.installed || !core_info.integrity_verified {
            return Err(AppError::new(
                "CORE_NOT_READY",
                core_info
                    .integrity_error
                    .unwrap_or_else(|| "代理内核未就绪或校验未通过，无法执行自动测速".to_string()),
            ));
        }

        let probe_mixed_port = pick_free_loopback_port()?;
        let probe_ctrl_port = pick_free_loopback_port()?;
        let probe_secret = format!("vprobe-{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let short_id = Uuid::new_v4().simple().to_string();
        // Give each ephemeral probe core its OWN isolated `-d` directory so it NEVER contends
        // with the formal Mihomo process's `runtime/cache.db` (bbolt) file lock.
        let probe_dir = self
            .paths
            .runtime_dir
            .join(format!("probe-{}-{}", sanitize_id(profile_id), &short_id[..8]));
        fs::create_dir_all(&probe_dir).map_err(|e| {
            AppError::with_detail("PROBE_DIR_CREATE_FAILED", "创建独立测速目录失败", e.to_string())
        })?;
        let probe_yaml_path = probe_dir.join("probe.yaml");
        self.paths.ensure_geodata_in_dir(&probe_dir);

        if let Err(e) = RuntimeConfigBuilder::build_probe(
            raw_yaml_path,
            &probe_yaml_path,
            probe_mixed_port,
            probe_ctrl_port,
            &probe_secret,
        ) {
            let _ = fs::remove_dir_all(&probe_dir);
            return Err(e);
        }

        let core_exe = self.paths.core_exe_path();
        if let Err(e) = RuntimeConfigBuilder::validate_with_mihomo(
            &core_exe,
            &probe_dir,
            &probe_yaml_path,
        ) {
            let _ = fs::remove_dir_all(&probe_dir);
            return Err(e);
        }

        let mut cmd = Command::new(&core_exe);
        cmd.current_dir(&probe_dir)
            .arg("-d")
            .arg(&probe_dir)
            .arg("-f")
            .arg(&probe_yaml_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| {
            let _ = fs::remove_dir_all(&probe_dir);
            AppError::with_detail("PROBE_CORE_SPAWN_FAILED", "启动测速内核实例失败", e.to_string())
        })?;

        let pid = child.id().ok_or_else(|| {
            let _ = child.start_kill();
            let _ = fs::remove_dir_all(&probe_dir);
            AppError::new("PROBE_CORE_NO_PID", "测速内核启动后未获取到 PID")
        })?;

        #[cfg(target_os = "windows")]
        let job_guard = ProcessJobGuard::create_and_assign(pid).ok();

        let api = MihomoApiClient::new(probe_ctrl_port, probe_secret)?;

        // Wait up to 5 seconds for probe Mihomo API to come ready
        let mut ready = false;
        for _ in 0..50 {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            if api.get_version().await.is_ok() {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        if !ready {
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = fs::remove_dir_all(&probe_dir);
            return Err(AppError::new(
                "PROBE_CORE_TIMEOUT",
                "测速内核控制接口启动超时，已自动清理",
            ));
        }

        Ok((
            api,
            ActiveProbeHandle {
                child,
                #[cfg(target_os = "windows")]
                _job_guard: job_guard,
                probe_dir,
            },
        ))
    }
}

async fn wait_cancelled(mut rx: watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

fn collect_unique_testable_nodes(nodes: &[ParsedProxyNode]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for n in nodes {
        if !is_builtin_policy(&n.name) && seen.insert(n.name.clone()) {
            out.push(n.name.clone());
        }
    }
    out
}

fn pick_free_loopback_port() -> AppResult<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| {
        AppError::with_detail("PROBE_PORT_FAILED", "无法分配本地回环测速端口", e.to_string())
    })?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| AppError::with_detail("PROBE_PORT_FAILED", "获取本地测速端口失败", e.to_string()))
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect()
}
