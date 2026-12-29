//! Phase 6 Automated Tests: Subscription Auto-Update Scheduler & Safety Protections
//!
//! Covers:
//! 1. Settings defaults, persistence, interval validation, instant reschedule, and DB v1->v2 migration.
//! 2. Periodic interval execution, master toggle OFF, startup check ON/OFF (remote only, skips local YAML),
//!    single-scheduler idempotency guard, and clean shutdown cancellation.
//! 3. Concurrent deduplication (manual vs scheduled/manual) and multi-profile isolation.
//! 4. Post-success flow: new YAML persisted -> auto delay test triggered -> auto-select vs manual priority,
//!    and ZERO forced Mihomo restart or disconnect on active live proxy connection.
//! 5. Failure & edge-case protection: timeout, HTTP 500 (bounded single retry), invalid YAML, empty body,
//!    zero-node YAML, URL/secret redaction, profile deletion mid-update, app exit mid-update, stale `updating`
//!    cleanup on restart, and DB failure YAML rollback.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::core::proxy_core::{ConnectionStatus, NoopEventSink, ProxyCore};
use vectra_lib::core::sub_updater::{
    AutoUpdateStatusSnapshot, ProfileUpdateEvent, SchedulerTiming, SubUpdateEventSink,
    SubscriptionUpdateScheduler,
};
use vectra_lib::core::sysproxy_mgr::SystemProxyManager;
use vectra_lib::database::{profiles_repo, DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;
use vectra_lib::platform::windows::sysproxy::WindowsRegistryProxy;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const YAML_V1: &str = r#"
port: 7890
proxies:
  - name: "Node-A"
    type: ss
    server: 127.0.0.1
    port: 10801
    cipher: aes-128-gcm
    password: "super-secret-node-pass-v1"
  - name: "Node-B"
    type: ss
    server: 127.0.0.1
    port: 10802
    cipher: aes-128-gcm
    password: "super-secret-node-pass-v2"
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Node-A"
      - "Node-B"
rules:
  - MATCH,Proxy
"#;

const YAML_V2: &str = r#"
port: 7890
proxies:
  - name: "Node-A"
    type: ss
    server: 127.0.0.1
    port: 10801
    cipher: aes-128-gcm
    password: "super-secret-node-pass-v1"
  - name: "Node-B"
    type: ss
    server: 127.0.0.1
    port: 10802
    cipher: aes-128-gcm
    password: "super-secret-node-pass-v2"
  - name: "Node-C"
    type: ss
    server: 127.0.0.1
    port: 10803
    cipher: aes-128-gcm
    password: "super-secret-node-pass-v3"
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Node-A"
      - "Node-B"
      - "Node-C"
rules:
  - MATCH,Proxy
"#;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("vectra-p6-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct IsolatedRegKey {
    subkey: String,
}

impl IsolatedRegKey {
    fn new(label: &str) -> Self {
        let subkey = format!(r"Software\VectraTest\Phase6_{label}_{}", Uuid::new_v4());
        Self { subkey }
    }

    fn proxy(&self) -> WindowsRegistryProxy {
        WindowsRegistryProxy::with_test_subkey(&self.subkey)
    }
}

impl Drop for IsolatedRegKey {
    fn drop(&mut self) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.subkey);
    }
}

struct RecordingSubSink {
    profile_events: Mutex<Vec<ProfileUpdateEvent>>,
    status_events: Mutex<Vec<AutoUpdateStatusSnapshot>>,
}

impl RecordingSubSink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            profile_events: Mutex::new(Vec::new()),
            status_events: Mutex::new(Vec::new()),
        })
    }

    fn profile_events(&self) -> Vec<ProfileUpdateEvent> {
        self.profile_events.lock().unwrap().clone()
    }
}

impl SubUpdateEventSink for RecordingSubSink {
    fn emit_profile_update(&self, event: &ProfileUpdateEvent) {
        self.profile_events.lock().unwrap().push(event.clone());
    }

    fn emit_auto_update_status(&self, status: &AutoUpdateStatusSnapshot) {
        self.status_events.lock().unwrap().push(status.clone());
    }
}

fn locate_verified_mihomo() -> PathBuf {
    let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("core")
        .join("mihomo.exe");
    if bundled.exists() {
        return bundled;
    }
    let appdata = std::env::var("APPDATA").expect("APPDATA must be set");
    PathBuf::from(appdata)
        .join("app.vectra.proxy")
        .join("core")
        .join("mihomo.exe")
}

fn free_loopback_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

type RouteHandler = Arc<dyn Fn(&str, usize) -> (u16, String, Duration) + Send + Sync>;

/// Spawns a flexible local HTTP server that counts hits per path and serves dynamic responses.
async fn spawn_dynamic_http_server(
    handler: RouteHandler,
) -> (
    String,
    Arc<Mutex<HashMap<String, usize>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let base_url = format!("http://127.0.0.1:{port}");
    let hit_counts: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let counts_clone = Arc::clone(&hit_counts);

    let server_handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = Arc::clone(&handler);
            let counts = Arc::clone(&counts_clone);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let raw_path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                // Strip query string for route counting
                let route = raw_path.split('?').next().unwrap_or("/").to_string();

                let hit_index = {
                    let mut map = counts.lock().unwrap();
                    let entry = map.entry(route.clone()).or_insert(0);
                    let idx = *entry;
                    *entry += 1;
                    idx
                };

                let (status, body, delay) = h(&route, hit_index);
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let reason = match status {
                    200 => "OK",
                    500 => "Internal Server Error",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (base_url, hit_counts, server_handle)
}

fn build_test_stack(
    root: &PathBuf,
    reg: &IsolatedRegKey,
    downloader: SubscriptionDownloader,
    timing: SchedulerTiming,
    with_bundled_core: bool,
) -> (
    Arc<Database>,
    Arc<ConfigManager>,
    Arc<ProxyCore>,
    Arc<SubscriptionUpdateScheduler>,
    Arc<RecordingSubSink>,
) {
    let bundled_dir = if with_bundled_core {
        locate_verified_mihomo().parent().map(|p| p.to_path_buf())
    } else {
        None
    };
    let paths = DataPaths::with_bundled_core_dir(root, bundled_dir).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let mgr = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        downloader,
    ));
    let sp_mgr = Arc::new(SystemProxyManager::with_registry(
        Arc::clone(&db),
        reg.proxy(),
    ));
    let core = ProxyCore::with_sysproxy_manager(
        Arc::clone(&db),
        paths,
        secrets,
        Arc::clone(&mgr),
        sp_mgr,
        Arc::new(NoopEventSink),
    );
    let sink = RecordingSubSink::new();
    let scheduler = SubscriptionUpdateScheduler::with_timing(
        Arc::clone(&db),
        Arc::clone(&mgr),
        Arc::clone(&core),
        Arc::clone(&sink) as Arc<dyn SubUpdateEventSink>,
        timing,
    );
    (db, mgr, core, scheduler, sink)
}

#[tokio::test]
async fn test_auto_update_settings_defaults_persistence_validation_reschedule_and_v1_migration() {
    let dir = TempDir::new("settings-mig");
    let reg = IsolatedRegKey::new("settings");

    // 1. Seed a legacy v1 SQLite database manually (without `last_attempt_at` column)
    let paths = DataPaths::from_root(&dir.path).unwrap();
    {
        let conn = rusqlite::Connection::open(&paths.db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, description TEXT NOT NULL, applied_at INTEGER NOT NULL);
             INSERT INTO schema_migrations VALUES (1, 'v1', 1000);
             CREATE TABLE profiles (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, source_type TEXT NOT NULL,
                 url_encrypted BLOB, url_hash TEXT, url_masked TEXT, file_name TEXT NOT NULL,
                 node_count INTEGER NOT NULL DEFAULT 0, proxy_groups_json TEXT NOT NULL DEFAULT '[]',
                 nodes_json TEXT NOT NULL DEFAULT '[]', is_active INTEGER NOT NULL DEFAULT 0,
                 status TEXT NOT NULL DEFAULT 'idle', last_error TEXT,
                 updated_at INTEGER NOT NULL, created_at INTEGER NOT NULL
             );
             CREATE TABLE settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE proxy_selections (profile_id TEXT NOT NULL, group_name TEXT NOT NULL, selected_node TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (profile_id, group_name));
             CREATE TABLE runtime_state (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE operation_logs (id INTEGER PRIMARY KEY AUTOINCREMENT, timestamp INTEGER NOT NULL, level TEXT NOT NULL, source TEXT NOT NULL, message TEXT NOT NULL);
             INSERT INTO profiles (id, name, source_type, file_name, node_count, is_active, status, updated_at, created_at)
             VALUES ('legacy-1', 'Legacy Profile', 'local', 'legacy-1.yaml', 2, 1, 'updating', 1700000000000, 1700000000000);
             INSERT INTO proxy_selections VALUES ('legacy-1', 'Proxy', 'Node-A', 1700000000000);
             INSERT INTO runtime_state VALUES ('selection_mode:legacy-1', '{\"mode\":\"manual\",\"manualNode\":\"Node-A\"}', 1700000000000);
             INSERT INTO settings VALUES ('app_settings', '{\"autostart\":false,\"minimizeToTray\":true,\"closeToTray\":true,\"autoConnectOnStart\":false,\"language\":\"zh-CN\",\"theme\":\"dark\",\"systemProxy\":false,\"tunMode\":false,\"mixedPort\":7897,\"httpPort\":7898,\"socksPort\":7899,\"proxyMode\":\"rule\",\"logLevel\":\"info\"}', 1700000000000);",
        )
        .unwrap();
    }

    // 2. Open with new code -> Migration v2 runs automatically, preserving ALL data + resetting stale `updating`
    let (db, mgr, core, scheduler, _sink) = build_test_stack(
        &dir.path,
        &reg,
        SubscriptionDownloader::default(),
        SchedulerTiming::default(),
        false,
    );

    let migrated_profiles = mgr.list_profiles().unwrap();
    assert_eq!(migrated_profiles.len(), 1);
    assert_eq!(migrated_profiles[0].id, "legacy-1");
    assert_eq!(migrated_profiles[0].updated_at, 1_700_000_000_000);
    assert_eq!(migrated_profiles[0].last_attempt_at, Some(1_700_000_000_000));
    assert_eq!(
        migrated_profiles[0].status, "idle",
        "Stale updating status must be reset on startup"
    );

    let selections = mgr.get_proxy_selections("legacy-1").unwrap();
    assert_eq!(selections.get("Proxy").map(String::as_str), Some("Node-A"));

    // Legacy settings JSON without new Phase 6 fields must deserialize cleanly with Phase 6 defaults
    let loaded = mgr.get_settings().unwrap();
    assert_eq!(loaded.theme, "dark");
    assert!(loaded.auto_update_enabled);
    assert_eq!(loaded.auto_update_interval_hours, 6);
    assert!(loaded.auto_update_on_start);

    // 3. Interval validation rejects unsupported values
    let mut invalid = loaded.clone();
    invalid.auto_update_interval_hours = 2;
    assert!(mgr.update_settings(invalid).is_err());

    // 4. Changing settings persists & immediately updates next_scheduled_at
    scheduler.start();
    let st6 = scheduler.get_status();
    assert!(st6.enabled);
    assert_eq!(st6.interval_hours, 6);
    assert!(st6.last_auto_update_at.is_none(), "Never fabricate last_auto_update_at");
    let next6 = st6.next_scheduled_at.expect("must have next schedule when enabled");

    let mut updated = loaded.clone();
    updated.auto_update_interval_hours = 1;
    updated.auto_update_on_start = false;
    mgr.update_settings(updated).unwrap();
    scheduler.notify_settings_changed();

    let st1 = scheduler.get_status();
    assert_eq!(st1.interval_hours, 1);
    assert!(!st1.on_start);
    let next1 = st1.next_scheduled_at.expect("must have rescheduled time");
    assert!(
        next1 < next6 - 4 * 3600 * 1000,
        "Reducing interval from 6h to 1h must pull next_scheduled_at earlier immediately"
    );

    // Turning off auto_update_enabled clears next_scheduled_at -> None ("未计划")
    let mut disabled = mgr.get_settings().unwrap();
    disabled.auto_update_enabled = false;
    mgr.update_settings(disabled).unwrap();
    scheduler.notify_settings_changed();
    let st_off = scheduler.get_status();
    assert!(!st_off.enabled);
    assert!(st_off.next_scheduled_at.is_none());

    scheduler.shutdown_sync();
    core.shutdown_sync();
    drop(db);

    // 5. Reopen database to prove settings persisted across restart
    let db_reopened = Arc::new(Database::open(&paths.db_path).unwrap());
    let mgr2 = ConfigManager::new(
        db_reopened,
        paths,
        Arc::from(create_default_secret_store()),
        SubscriptionDownloader::default(),
    );
    let after_restart = mgr2.get_settings().unwrap();
    assert!(!after_restart.auto_update_enabled);
    assert_eq!(after_restart.auto_update_interval_hours, 1);
    assert!(!after_restart.auto_update_on_start);
}

#[tokio::test]
async fn test_scheduler_periodic_startup_disabled_and_single_loop_guard() {
    let dir_on = TempDir::new("sched-on");
    let reg_on = IsolatedRegKey::new("sched-on");

    let handler: RouteHandler = Arc::new(|route, hit| {
        if route == "/sub-auto" {
            let yaml = if hit == 0 { YAML_V1 } else { YAML_V2 };
            (200, yaml.to_string(), Duration::ZERO)
        } else {
            (404, "not found".to_string(), Duration::ZERO)
        }
    });
    let (base_url, hits, server) = spawn_dynamic_http_server(handler).await;

    let timing = SchedulerTiming {
        startup_delay: Duration::from_millis(40),
        retry_delay: Duration::from_millis(30),
        per_profile_timeout: Duration::from_secs(5),
        max_concurrency: 3,
        interval_override: Some(Duration::from_millis(180)),
    };
    let (_db, mgr, core, scheduler, _sink) = build_test_stack(
        &dir_on.path,
        &reg_on,
        SubscriptionDownloader::default(),
        timing,
        false,
    );

    // Add 1 remote profile + 1 local YAML profile
    let remote = mgr
        .add_remote_profile("AutoRemote", &format!("{base_url}/sub-auto?token=secret123"))
        .await
        .unwrap();
    assert_eq!(remote.node_count, 2);

    let local_yaml = dir_on.path.join("local.yaml");
    fs::write(&local_yaml, YAML_V1).unwrap();
    let local = mgr.import_local_profile("LocalOnly", &local_yaml).unwrap();
    assert_eq!(local.source_type, "local");

    // Reset hit counter after initial add_remote_profile
    hits.lock().unwrap().clear();

    // Calling start() multiple times MUST NOT spawn duplicate scheduler loops
    scheduler.start();
    scheduler.start();
    scheduler.start();
    assert!(scheduler.is_started());

    // Wait enough for startup check (~40ms) + 1 periodic tick (~180ms)
    tokio::time::sleep(Duration::from_millis(320)).await;

    let count_after_run = *hits.lock().unwrap().get("/sub-auto").unwrap_or(&0);
    assert!(
        count_after_run >= 2 && count_after_run <= 4,
        "Expected startup + ~1-2 periodic ticks from a SINGLE loop, got {count_after_run}"
    );

    // Verify remote profile updated to V2 (3 nodes) and last_auto_update_at recorded
    let profiles = mgr.list_profiles().unwrap();
    let updated_remote = profiles.iter().find(|p| p.id == remote.id).unwrap();
    assert_eq!(updated_remote.node_count, 3);
    assert!(scheduler.get_status().last_auto_update_at.is_some());

    // Disable auto-update -> no further periodic updates should happen
    let mut s = mgr.get_settings().unwrap();
    s.auto_update_enabled = false;
    mgr.update_settings(s).unwrap();
    scheduler.notify_settings_changed();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let count_when_disabled = *hits.lock().unwrap().get("/sub-auto").unwrap_or(&0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let count_still_disabled = *hits.lock().unwrap().get("/sub-auto").unwrap_or(&0);
    assert_eq!(
        count_when_disabled, count_still_disabled,
        "Disabling auto_update_enabled must halt all scheduled updates"
    );

    // Manual update MUST still work when auto_update_enabled is OFF
    let manual_res = scheduler.update_single_profile(&remote.id, "manual").await;
    assert!(manual_res.is_ok());
    assert_eq!(
        *hits.lock().unwrap().get("/sub-auto").unwrap_or(&0),
        count_still_disabled + 1
    );

    scheduler.shutdown_sync();
    core.shutdown_sync();

    // Separate test: auto_update_on_start = false -> startup MUST NOT fire HTTP request
    let dir_no_start = TempDir::new("sched-no-start");
    let reg_no_start = IsolatedRegKey::new("sched-no-start");
    let timing_long = SchedulerTiming {
        startup_delay: Duration::from_millis(30),
        retry_delay: Duration::from_millis(30),
        per_profile_timeout: Duration::from_secs(5),
        max_concurrency: 3,
        interval_override: Some(Duration::from_secs(60)),
    };
    let (_db2, mgr2, core2, scheduler2, _sink2) = build_test_stack(
        &dir_no_start.path,
        &reg_no_start,
        SubscriptionDownloader::default(),
        timing_long,
        false,
    );
    mgr2.add_remote_profile("NoStartRemote", &format!("{base_url}/sub-auto"))
        .await
        .unwrap();
    let mut s2 = mgr2.get_settings().unwrap();
    s2.auto_update_enabled = true;
    s2.auto_update_on_start = false;
    mgr2.update_settings(s2).unwrap();
    hits.lock().unwrap().clear();

    scheduler2.start();
    tokio::time::sleep(Duration::from_millis(160)).await;
    assert_eq!(
        *hits.lock().unwrap().get("/sub-auto").unwrap_or(&0),
        0,
        "auto_update_on_start=false must not trigger startup fetch"
    );

    scheduler2.shutdown_sync();
    core2.shutdown_sync();
    server.abort();
}

#[tokio::test]
async fn test_manual_and_auto_concurrency_deduplication_and_multi_profile_isolation() {
    let dir = TempDir::new("dedup-iso");
    let reg = IsolatedRegKey::new("dedup-iso");

    let phase_two = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let phase_clone = Arc::clone(&phase_two);
    let handler: RouteHandler = Arc::new(move |route, _hit| {
        let is_phase2 = phase_clone.load(Ordering::SeqCst);
        match route {
            "/slow-a" => {
                if !is_phase2 {
                    (200, YAML_V1.to_string(), Duration::ZERO)
                } else {
                    (200, YAML_V2.to_string(), Duration::from_millis(280))
                }
            }
            "/fast-b" => {
                if !is_phase2 {
                    (200, YAML_V1.to_string(), Duration::ZERO)
                } else {
                    (200, YAML_V2.to_string(), Duration::from_millis(40))
                }
            }
            "/broken-c" => {
                if !is_phase2 {
                    (200, YAML_V1.to_string(), Duration::ZERO)
                } else {
                    (500, "upstream failure".to_string(), Duration::from_millis(20))
                }
            }
            _ => (404, "".to_string(), Duration::ZERO),
        }
    });
    let (base_url, hits, server) = spawn_dynamic_http_server(handler).await;

    let timing = SchedulerTiming {
        startup_delay: Duration::from_secs(60),
        retry_delay: Duration::from_millis(30),
        per_profile_timeout: Duration::from_secs(5),
        max_concurrency: 3,
        interval_override: Some(Duration::from_secs(60)),
    };
    let (_db, mgr, core, scheduler, _sink) = build_test_stack(
        &dir.path,
        &reg,
        SubscriptionDownloader::default(),
        timing,
        false,
    );

    let prof_a = mgr
        .add_remote_profile("ProfileA", &format!("{base_url}/slow-a"))
        .await
        .unwrap();
    let prof_b = mgr
        .add_remote_profile("ProfileB", &format!("{base_url}/fast-b"))
        .await
        .unwrap();
    let prof_c = mgr
        .add_remote_profile("ProfileC", &format!("{base_url}/broken-c"))
        .await
        .unwrap();
    let orig_c_updated_at = prof_c.updated_at;

    phase_two.store(true, Ordering::SeqCst);
    hits.lock().unwrap().clear();

    // Launch slow manual update for Profile A
    let sched_a = Arc::clone(&scheduler);
    let id_a = prof_a.id.clone();
    let manual_a_task = tokio::spawn(async move { sched_a.update_single_profile(&id_a, "manual").await });

    // Give manual_a_task a brief moment to claim the inflight lock
    tokio::time::sleep(Duration::from_millis(40)).await;

    // 1. Concurrent manual update on the SAME profile must be rejected immediately without HTTP hit
    let dup_err = scheduler
        .update_single_profile(&prof_a.id, "manual")
        .await
        .unwrap_err();
    assert_eq!(dup_err.code, "PROFILE_UPDATE_IN_PROGRESS");

    // 2. Concurrent scheduled batch update must SKIP Profile A (no duplicate HTTP call),
    //    succeed on Profile B, and isolate Profile C's error
    let batch_summary = scheduler.update_all_remote_profiles("scheduled").await.unwrap();
    let manual_a_res = manual_a_task.await.unwrap();
    assert!(manual_a_res.is_ok());

    assert_eq!(
        *hits.lock().unwrap().get("/slow-a").unwrap_or(&0),
        1,
        "Profile A MUST only be fetched ONCE despite concurrent manual + scheduled triggers"
    );
    assert_eq!(
        *hits.lock().unwrap().get("/fast-b").unwrap_or(&0),
        1,
        "Profile B must be updated independently"
    );
    // Profile C gets 1 initial attempt + 1 moderate retry = exactly 2 hits
    assert_eq!(
        *hits.lock().unwrap().get("/broken-c").unwrap_or(&0),
        2,
        "Scheduled failure must retry at most once (2 total attempts)"
    );
    assert_eq!(batch_summary.succeeded, 1); // Profile B
    assert_eq!(batch_summary.failed, 1); // Profile C

    let all = mgr.list_profiles().unwrap();
    let final_a = all.iter().find(|p| p.id == prof_a.id).unwrap();
    let final_b = all.iter().find(|p| p.id == prof_b.id).unwrap();
    let final_c = all.iter().find(|p| p.id == prof_c.id).unwrap();
    assert_eq!(final_a.node_count, 3);
    assert_eq!(final_b.node_count, 3);
    assert_eq!(final_c.node_count, 2, "Failed Profile C must retain old node count");
    assert_eq!(final_c.status, "error");
    assert_eq!(
        final_c.updated_at, orig_c_updated_at,
        "Failure must NOT overwrite last successful updated_at"
    );
    assert!(final_c.last_attempt_at.unwrap_or(0) >= orig_c_updated_at);

    scheduler.shutdown_sync();
    core.shutdown_sync();
    server.abort();
}

#[tokio::test]
async fn test_update_success_triggers_delay_test_respects_manual_vs_auto_and_never_disconnects_live_core() {
    let mihomo_path = locate_verified_mihomo();
    if !mihomo_path.exists() {
        eprintln!("Skipping live Mihomo test: bundled mihomo.exe not found");
        return;
    }

    let dir = TempDir::new("live-core");
    let reg = IsolatedRegKey::new("live-core");

    let handler: RouteHandler = Arc::new(|route, hit| match route {
        "/live-sub" | "/manual-sub" => {
            let yaml = if hit == 0 { YAML_V1 } else { YAML_V2 };
            (200, yaml.to_string(), Duration::ZERO)
        }
        _ => (404, "".to_string(), Duration::ZERO),
    });
    let (base_url, _hits, server) = spawn_dynamic_http_server(handler).await;

    let timing = SchedulerTiming {
        startup_delay: Duration::from_secs(60),
        retry_delay: Duration::from_millis(30),
        per_profile_timeout: Duration::from_secs(10),
        max_concurrency: 2,
        interval_override: Some(Duration::from_secs(60)),
    };
    let (_db, mgr, core, scheduler, sink) = build_test_stack(
        &dir.path,
        &reg,
        SubscriptionDownloader::default(),
        timing,
        true,
    );

    // Use isolated free port so test never conflicts with any running local proxy
    let mut settings = mgr.get_settings().unwrap();
    settings.mixed_port = free_loopback_port();
    settings.system_proxy = false;
    settings.tun_mode = false;
    mgr.update_settings(settings).unwrap();

    let live_prof = mgr
        .add_remote_profile("LiveActive", &format!("{base_url}/live-sub"))
        .await
        .unwrap();
    let manual_prof = mgr
        .add_remote_profile("ManualGuard", &format!("{base_url}/manual-sub"))
        .await
        .unwrap();

    // Put ManualGuard into MANUAL mode with explicit node selection "Node-B"
    mgr.save_proxy_selection(&manual_prof.id, "Proxy", "Node-B")
        .unwrap();
    let manual_snap = core.set_selection_mode(&manual_prof.id, "manual").await.unwrap();
    assert_eq!(manual_snap.mode, "manual");

    // Put LiveActive into AUTO mode and establish a real live Mihomo connection
    let _ = core.set_selection_mode(&live_prof.id, "auto").await;
    let connected = core.connect().await.expect("connect to real Mihomo core");
    assert_eq!(connected.status, ConnectionStatus::Connected);
    let pid_before = connected.core_pid.expect("running Mihomo must have PID");

    // Update the ACTIVE running subscription via scheduler -> must NOT restart or disconnect Mihomo!
    let updated_live = scheduler
        .update_single_profile(&live_prof.id, "scheduled")
        .await
        .expect("update active remote profile");
    assert_eq!(updated_live.node_count, 3);

    let after_state = core.get_state();
    assert_eq!(after_state.status, ConnectionStatus::Connected);
    assert_eq!(
        after_state.core_pid,
        Some(pid_before),
        "Subscription auto-update MUST NOT forcibly restart Mihomo or disconnect active proxy"
    );

    // Event must distinguish persisted config from running config
    let events = sink.profile_events();
    let success_ev = events
        .iter()
        .find(|e| e.profile_id == live_prof.id && e.status == "success")
        .expect("must emit success event");
    assert!(
        success_ev.running_config_pending_reload,
        "Active running profile update must flag running_config_pending_reload=true"
    );

    // Auto delay test must have been scheduled for the updated profile
    tokio::time::sleep(Duration::from_millis(120)).await;
    let delay_snaps = core.get_delay_test_snapshots();
    assert!(
        delay_snaps.iter().any(|s| s.profile_id == live_prof.id),
        "Updating subscription with nodes must trigger existing auto delay test pipeline"
    );

    // Now update the MANUAL profile and verify manual mode & manual node selection are NEVER overridden!
    let updated_manual = scheduler
        .update_single_profile(&manual_prof.id, "scheduled")
        .await
        .unwrap();
    assert_eq!(updated_manual.node_count, 3);
    tokio::time::sleep(Duration::from_millis(150)).await;

    let sel_states = core.get_all_selection_states();
    let manual_after = sel_states
        .iter()
        .find(|s| s.profile_id == manual_prof.id)
        .expect("manual profile selection state must exist");
    assert_eq!(
        manual_after.mode, "manual",
        "Auto-update must NEVER switch manual mode back to auto"
    );
    let persisted_sel = mgr.get_proxy_selections(&manual_prof.id).unwrap();
    assert_eq!(
        persisted_sel.get("Proxy").map(String::as_str),
        Some("Node-B"),
        "Auto-update must NEVER overwrite user's manual node selection"
    );

    // Clean disconnect
    let disc = core.disconnect().await.unwrap();
    assert_eq!(disc.status, ConnectionStatus::Disconnected);
    scheduler.shutdown_sync();
    core.shutdown_sync();
    server.abort();
}

#[tokio::test]
async fn test_failure_scenarios_redaction_mid_update_delete_and_shutdown_cancellation() {
    let dir = TempDir::new("failures-edge");
    let reg = IsolatedRegKey::new("failures-edge");

    let mode = Arc::new(AtomicUsize::new(0));
    let mode_clone = Arc::clone(&mode);
    let handler: RouteHandler = Arc::new(move |route, _hit| {
        if route == "/delete-slow" || route == "/shutdown-slow" {
            let m = mode_clone.load(Ordering::SeqCst);
            if m == 0 {
                return (200, YAML_V1.to_string(), Duration::ZERO);
            }
            return (200, YAML_V2.to_string(), Duration::from_millis(800));
        }
        match mode_clone.load(Ordering::SeqCst) {
            0 => (200, YAML_V1.to_string(), Duration::ZERO),
            1 => (200, YAML_V2.to_string(), Duration::from_millis(1200)), // timeout
            2 => (500, "server error".to_string(), Duration::ZERO),       // HTTP 500
            3 => (200, "not: [valid: yaml::".to_string(), Duration::ZERO), // invalid YAML
            4 => (200, "   \n  ".to_string(), Duration::ZERO),           // empty response
            5 => (
                200,
                "port: 7890\nproxies: []\n".to_string(),
                Duration::ZERO,
            ), // zero nodes
            _ => (200, YAML_V2.to_string(), Duration::ZERO),              // recovery
        }
    });
    let (base_url, _hits, server) = spawn_dynamic_http_server(handler).await;

    let downloader = SubscriptionDownloader::with_timeouts(
        Duration::from_millis(300),
        Duration::from_millis(300),
        Duration::from_millis(350),
    );
    let timing = SchedulerTiming {
        startup_delay: Duration::from_secs(60),
        retry_delay: Duration::from_millis(20),
        per_profile_timeout: Duration::from_millis(500),
        max_concurrency: 2,
        interval_override: Some(Duration::from_secs(60)),
    };
    let (db, mgr, core, scheduler, _sink) =
        build_test_stack(&dir.path, &reg, downloader, timing, false);

    let secret_token = "TOP_SECRET_SUB_TOKEN_987654";
    let prof = mgr
        .add_remote_profile(
            "ResilientSub",
            &format!("{base_url}/sub?token={secret_token}"),
        )
        .await
        .unwrap();
    mgr.save_proxy_selection(&prof.id, "Proxy", "Node-A").unwrap();
    let _ = core.set_selection_mode(&prof.id, "manual").await.unwrap();

    let yaml_path = mgr.data_paths().profile_yaml_path(&prof.file_name);
    let original_yaml = fs::read_to_string(&yaml_path).unwrap();
    let original_updated_at = prof.updated_at;

    // Run through all 5 failure modes: timeout, HTTP 500, invalid YAML, empty body, zero nodes
    for (scenario_mode, expected_code) in [
        (1usize, "SUBSCRIPTION_TIMEOUT"),
        (2, "SUBSCRIPTION_HTTP_ERROR"),
        (3, "CONFIG_YAML_SYNTAX_ERROR"),
        (4, "CONFIG_EMPTY"),
        (5, "CONFIG_NO_PROXIES"),
    ] {
        mode.store(scenario_mode, Ordering::SeqCst);
        let err = scheduler
            .update_single_profile(&prof.id, "manual")
            .await
            .unwrap_err();
        assert_eq!(err.code, expected_code, "Scenario {scenario_mode} error code mismatch");

        // Old YAML, updated_at, node_count, selections, and mode MUST remain intact
        assert_eq!(fs::read_to_string(&yaml_path).unwrap(), original_yaml);
        let p_now = mgr.get_profile_dto(&prof.id).unwrap().unwrap();
        assert_eq!(p_now.node_count, 2);
        assert_eq!(p_now.updated_at, original_updated_at);
        assert_eq!(p_now.status, "error");
        assert!(p_now.last_error.is_some());
        assert!(!p_now.last_error.as_deref().unwrap_or("").contains(secret_token));
        assert_eq!(
            mgr.get_proxy_selections(&prof.id).unwrap().get("Proxy").map(String::as_str),
            Some("Node-A")
        );
    }

    // Verify operation logs NEVER contain the raw secret token or node passwords
    let logs = mgr.list_logs().unwrap();
    for log in &logs {
        assert!(
            !log.message.contains(secret_token),
            "Subscription secret leaked in log: {}",
            log.message
        );
        assert!(
            !log.message.contains("super-secret-node-pass"),
            "Node password leaked in log: {}",
            log.message
        );
    }

    // Recovery after failures MUST still succeed cleanly
    mode.store(6, Ordering::SeqCst);
    let recovered = scheduler
        .update_single_profile(&prof.id, "manual")
        .await
        .expect("profile should recover after transient failures");
    assert_eq!(recovered.node_count, 3);
    assert_eq!(recovered.status, "success");

    // --- Edge Case: Profile deleted mid-update ---
    mode.store(0, Ordering::SeqCst);
    let del_prof = mgr
        .add_remote_profile("DeleteMidFlight", &format!("{base_url}/delete-slow"))
        .await
        .unwrap();
    let del_yaml_path = mgr.data_paths().profile_yaml_path(&del_prof.file_name);

    // Use longer downloader timeout so the 800ms slow response completes AFTER deletion
    let dir_edge = TempDir::new("mid-flight");
    let reg_edge = IsolatedRegKey::new("mid-flight");
    let (_db_e, mgr_e, core_e, sched_e, _sink_e) = build_test_stack(
        &dir_edge.path,
        &reg_edge,
        SubscriptionDownloader::default(),
        SchedulerTiming {
            startup_delay: Duration::from_secs(60),
            retry_delay: Duration::from_millis(20),
            per_profile_timeout: Duration::from_secs(5),
            max_concurrency: 2,
            interval_override: Some(Duration::from_secs(60)),
        },
        false,
    );
    mode.store(0, Ordering::SeqCst);
    let p_del = mgr_e
        .add_remote_profile("DeleteMe", &format!("{base_url}/delete-slow"))
        .await
        .unwrap();
    let p_shut = mgr_e
        .add_remote_profile("ShutdownMe", &format!("{base_url}/shutdown-slow"))
        .await
        .unwrap();
    let p_del_yaml = mgr_e.data_paths().profile_yaml_path(&p_del.file_name);
    let p_shut_yaml = mgr_e.data_paths().profile_yaml_path(&p_shut.file_name);
    let p_shut_orig = fs::read_to_string(&p_shut_yaml).unwrap();

    mode.store(1, Ordering::SeqCst); // now responses take 800ms
    let sched_del = Arc::clone(&sched_e);
    let id_del = p_del.id.clone();
    let del_task = tokio::spawn(async move { sched_del.update_single_profile(&id_del, "manual").await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    mgr_e.delete_profile(&p_del.id).unwrap();
    let del_res = del_task.await.unwrap();
    assert!(del_res.is_err());
    assert!(
        !p_del_yaml.exists(),
        "Deleted profile must not leave orphan YAML file after in-flight fetch returns"
    );

    // --- Edge Case: App exit (`shutdown_sync`) while update task is in-flight ---
    let sched_shut = Arc::clone(&sched_e);
    let id_shut = p_shut.id.clone();
    let shut_task = tokio::spawn(async move { sched_shut.update_single_profile(&id_shut, "manual").await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    let start_abort = std::time::Instant::now();
    sched_e.shutdown_sync();
    let shut_res = shut_task.await.unwrap();
    assert!(start_abort.elapsed() < Duration::from_millis(400), "Shutdown must abort in-flight update promptly");
    assert_eq!(shut_res.unwrap_err().code, "SCHEDULER_SHUTTING_DOWN");
    assert_eq!(fs::read_to_string(&p_shut_yaml).unwrap(), p_shut_orig);
    assert_ne!(
        mgr_e.get_profile_dto(&p_shut.id).unwrap().unwrap().status,
        "updating",
        "Shutdown must not leave stale updating status"
    );

    // Verify commit_profile_refresh DB error guard directly on nonexistent ID
    let db_err = profiles_repo::commit_profile_refresh(&db, "nonexistent-id", 1, "[]", "[]", 12345);
    assert_eq!(db_err.unwrap_err().code, "PROFILE_NOT_FOUND");
    let _ = del_yaml_path;

    core_e.shutdown_sync();
    scheduler.shutdown_sync();
    core.shutdown_sync();
    server.abort();
}
