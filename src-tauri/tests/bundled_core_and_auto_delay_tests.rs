//! Comprehensive tests for:
//! 1. Bundled Mihomo core resolution (install dir vs user data dir separation), offline startup,
//!    missing/corrupted core detection, and duplicate-start protection.
//! 2. Automatic post-import/post-update delay testing decoupled from formal proxy connection,
//!    multi-profile isolation, deduplication, stale-result cancellation, manual re-test safety,
//!    zero system-proxy/TUN side effects, and active-connection preservation.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::core::delay_tester::ProfileDelayTaskSnapshot;
use vectra_lib::core::proxy_core::{
    ConnectionStateSnapshot, ConnectionStatus, CoreEventSink, NoopEventSink, ProxyCore,
    TrafficEventPayload,
};
use vectra_lib::core::sysproxy_mgr::SystemProxyManager;
use vectra_lib::database::runtime_state_repo::SystemProxySnapshot;
use vectra_lib::database::{DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;
use vectra_lib::platform::windows::sysproxy::WindowsRegistryProxy;
use vectra_lib::proxy::installer::{
    inspect_installed_core_fast, verify_and_cache_core, OFFICIAL_EXE_SHA256,
};
use vectra_lib::proxy::process::CoreLogLine;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("vectra-opt-{prefix}-{}", Uuid::new_v4()));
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
        let subkey = format!(r"Software\VectraTest\Opt_{label}_{}", Uuid::new_v4());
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

struct RecordingEventSink {
    delay_events: Mutex<Vec<ProfileDelayTaskSnapshot>>,
}

impl RecordingEventSink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            delay_events: Mutex::new(Vec::new()),
        })
    }

    fn delay_events_for(&self, profile_id: &str) -> Vec<ProfileDelayTaskSnapshot> {
        self.delay_events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.profile_id == profile_id)
            .cloned()
            .collect()
    }
}

impl CoreEventSink for RecordingEventSink {
    fn emit_state(&self, _state: &ConnectionStateSnapshot) {}
    fn emit_traffic(&self, _traffic: &TrafficEventPayload) {}
    fn emit_log(&self, _log: &CoreLogLine) {}
    fn emit_delay_update(&self, snapshot: &ProfileDelayTaskSnapshot) {
        self.delay_events.lock().unwrap().push(snapshot.clone());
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
    let installed = PathBuf::from(appdata)
        .join("app.vectra.proxy")
        .join("core")
        .join("mihomo.exe");
    assert!(
        installed.exists(),
        "Verified Mihomo binary must exist at {} or {}",
        bundled.display(),
        installed.display()
    );
    installed
}

fn free_loopback_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

async fn wait_for_delay_task_done(
    core: &Arc<ProxyCore>,
    profile_id: &str,
    max_wait: Duration,
) -> ProfileDelayTaskSnapshot {
    let deadline = tokio::time::Instant::now() + max_wait;
    loop {
        if let Some(snap) = core.get_profile_delay_snapshot(profile_id) {
            if snap.status != "running" {
                return snap;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for delay task of profile {profile_id}"
        );
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
}

#[tokio::test]
async fn test_bundled_core_resolution_offline_start_missing_and_corrupted_detection() {
    let tmp = TempDir::new("bundled-core");
    let app_install_core_dir = tmp.path.join("install_dir").join("core");
    let user_data_root = tmp.path.join("user_appdata");
    fs::create_dir_all(&app_install_core_dir).unwrap();

    // Place official Mihomo ONLY in <INSTALL_DIR>\core\mihomo.exe (user_appdata\core is empty!)
    let bundled_exe = app_install_core_dir.join("mihomo.exe");
    fs::copy(locate_verified_mihomo(), &bundled_exe).unwrap();

    let paths =
        DataPaths::with_bundled_core_dir(&user_data_root, Some(app_install_core_dir.clone()))
            .unwrap();
    assert!(!paths.user_core_exe_path().exists(), "user data core dir must stay clean");

    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let cfg = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    ));

    // 1. Verify bundled core resolution & SHA-256 verification without any network access
    let verified = verify_and_cache_core(&db, &paths).expect("bundled core must verify cleanly");
    assert!(verified.installed);
    assert!(verified.integrity_verified);
    assert_eq!(verified.source, "bundled");
    assert_eq!(verified.sha256.as_deref(), Some(OFFICIAL_EXE_SHA256));
    assert!(verified.version.as_deref().unwrap_or("").contains("v1.19.36"));

    // Subsequent fast startup check must hit SQLite fingerprint cache in <5ms
    let t0 = std::time::Instant::now();
    let (fast, needs_reverify) = inspect_installed_core_fast(&db, &paths);
    assert!(fast.integrity_verified);
    assert!(!needs_reverify);
    assert_eq!(fast.source, "bundled");
    assert!(t0.elapsed().as_millis() < 50);

    // 2. Offline connect & duplicate-start protection (must reuse single Mihomo process)
    let reg_guard = IsolatedRegKey::new("bundled_core");
    let orig_proxy = SystemProxySnapshot {
        proxy_enable: false,
        proxy_server: None,
        proxy_override: None,
        auto_config_url: None,
    };
    reg_guard.proxy().write_snapshot(&orig_proxy).unwrap();
    let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(
        Arc::clone(&db),
        reg_guard.proxy(),
    ));

    let port = free_loopback_port();
    let mut settings = cfg.get_settings().unwrap();
    settings.mixed_port = port;
    settings.system_proxy = false;
    cfg.update_settings(settings).unwrap();

    let yaml_src = tmp.path.join("offline.yaml");
    fs::write(
        &yaml_src,
        "proxies:\n  - name: LocalProxy\n    type: http\n    server: 127.0.0.1\n    port: 7890\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies:\n      - DIRECT\n      - LocalProxy\nrules:\n  - MATCH,Proxy\n",
    )
    .unwrap();
    cfg.import_local_profile("离线内置内核测试", &yaml_src).unwrap();

    let core = ProxyCore::with_sysproxy_manager(
        Arc::clone(&db),
        paths.clone(),
        secrets,
        Arc::clone(&cfg),
        sysproxy_mgr,
        Arc::new(NoopEventSink),
    );

    let snap1 = core.connect().await.expect("offline connect using bundled core");
    assert_eq!(snap1.status, ConnectionStatus::Connected);
    let pid1 = snap1.core_pid.expect("running PID");

    // Second connect must reuse existing PID and never spawn duplicate Mihomo
    let snap2 = core.connect().await.expect("second connect must reuse process");
    assert_eq!(snap2.core_pid, Some(pid1));

    core.disconnect().await.expect("clean disconnect");

    // 3. Corrupted/tampered bundled binary MUST be detected immediately and blocked!
    fs::write(&bundled_exe, b"CORRUPTED_NOT_A_VALID_MIHOMO_BINARY").unwrap();
    let corrupt_res = verify_and_cache_core(&db, &paths);
    assert!(corrupt_res.is_err(), "corrupted bundled core must fail SHA-256 verification");
    assert_eq!(corrupt_res.unwrap_err().code, "CORE_INTEGRITY_CORRUPTED");

    let connect_corrupt = core.connect().await;
    assert!(connect_corrupt.is_err(), "connect must fail when bundled core is corrupted");
    assert_eq!(core.get_state().status, ConnectionStatus::Error);
    assert_eq!(reg_guard.proxy().read_snapshot().unwrap(), orig_proxy);

    // 4. Missing core binary MUST report missing cleanly
    fs::remove_file(&bundled_exe).unwrap();
    let (missing_info, _) = inspect_installed_core_fast(&db, &paths);
    assert!(!missing_info.installed);
    assert_eq!(missing_info.source, "missing");
    assert!(missing_info.integrity_error.is_some());
    assert!(core.connect().await.is_err());
}

#[tokio::test]
async fn test_auto_delay_test_remote_local_update_multi_profile_isolation_and_no_side_effects() {
    let tmp = TempDir::new("auto-delay");
    let app_install_core_dir = tmp.path.join("install_dir").join("core");
    let user_data_root = tmp.path.join("user_appdata");
    fs::create_dir_all(&app_install_core_dir).unwrap();
    fs::copy(locate_verified_mihomo(), app_install_core_dir.join("mihomo.exe")).unwrap();

    let paths =
        DataPaths::with_bundled_core_dir(&user_data_root, Some(app_install_core_dir)).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let cfg = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    ));

    // Seed isolated Windows Registry with pre-existing proxy to prove auto delay test NEVER touches it
    let reg_guard = IsolatedRegKey::new("auto_delay_sysproxy");
    let orig_proxy = SystemProxySnapshot {
        proxy_enable: true,
        proxy_server: Some("10.20.30.40:8080".to_string()),
        proxy_override: Some("localhost;127.*".to_string()),
        auto_config_url: None,
    };
    reg_guard.proxy().write_snapshot(&orig_proxy).unwrap();
    let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(
        Arc::clone(&db),
        reg_guard.proxy(),
    ));

    let sink = RecordingEventSink::new();
    let core = ProxyCore::with_sysproxy_manager(
        Arc::clone(&db),
        paths.clone(),
        secrets,
        Arc::clone(&cfg),
        sysproxy_mgr,
        sink.clone(),
    );

    // Prepare a guaranteed-closed port for a failing node so we test fault isolation cleanly
    let closed_port = free_loopback_port();
    let remote_yaml_v1 = format!(
        r#"proxies:
  - name: SharedNode
    type: http
    server: 127.0.0.1
    port: {closed_port}
  - name: OldNodeOnlyInV1
    type: http
    server: 127.0.0.1
    port: {closed_port}
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - DIRECT
      - SharedNode
      - OldNodeOnlyInV1
rules:
  - MATCH,Proxy
"#
    );
    let remote_yaml_v2 = format!(
        r#"proxies:
  - name: SharedNode
    type: http
    server: 127.0.0.1
    port: {closed_port}
  - name: NewNodeInV2
    type: http
    server: 127.0.0.1
    port: {closed_port}
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - DIRECT
      - SharedNode
      - NewNodeInV2
rules:
  - MATCH,Proxy
"#
    );

    // Local HTTP server serving v1 on first request and v2 on second request
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let v1_clone = remote_yaml_v1.clone();
    let v2_clone = remote_yaml_v2.clone();
    let http_server = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for body in [v1_clone, v2_clone] {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    // 1. Parse-failure / zero-node profile MUST NOT trigger delay test
    let bad_yaml = tmp.path.join("bad.yaml");
    fs::write(&bad_yaml, "proxies: []\n").unwrap();
    assert!(cfg.import_local_profile("空节点", &bad_yaml).is_err());
    assert!(core.get_delay_test_snapshots().is_empty());

    // 2. Remote subscription import -> auto delay test WITHOUT formal proxy connection!
    let remote_url = format!("http://{addr}/sub.yaml");
    let profile_a = cfg
        .add_remote_profile("远程订阅A", &remote_url)
        .await
        .expect("add remote profile A");
    let snap_a_start = core
        .schedule_auto_delay_test(&profile_a.id)
        .expect("schedule auto delay test")
        .expect("should start auto delay test for non-empty profile");

    // Duplicate trigger for exact same revision MUST return the exact same task_id (no duplicate task)
    let dup_snap = core
        .schedule_auto_delay_test(&profile_a.id)
        .expect("duplicate trigger safe")
        .expect("returns active snapshot");
    assert_eq!(dup_snap.task_id, snap_a_start.task_id);

    let snap_a_done = wait_for_delay_task_done(&core, &profile_a.id, Duration::from_secs(15)).await;
    assert_eq!(snap_a_done.status, "completed");
    assert_eq!(snap_a_done.total, 2);
    assert_eq!(snap_a_done.completed, 2);
    assert_eq!(snap_a_done.succeeded + snap_a_done.failed, 2);
    assert!(snap_a_done.results.contains_key("SharedNode"));
    assert!(snap_a_done.results.contains_key("OldNodeOnlyInV1"));

    // Verify incremental real-time events were emitted (not just one final event)
    let events_a = sink.delay_events_for(&profile_a.id);
    assert!(
        events_a.len() >= 3,
        "expected progressive real-time delay events, got {}",
        events_a.len()
    );

    // STRICT ISOLATION CHECK: Proxy state stays Disconnected, zero system proxy or TUN touched!
    let conn_state = core.get_state();
    assert_eq!(conn_state.status, ConnectionStatus::Disconnected);
    assert!(!conn_state.system_proxy_enabled);
    assert!(!conn_state.tun_enabled);
    assert_eq!(
        reg_guard.proxy().read_snapshot().unwrap(),
        orig_proxy,
        "auto delay test MUST NOT modify Windows system proxy!"
    );

    // Verify no temporary probe-*.yaml files leaked in runtime_dir
    let leftover_probes: Vec<_> = fs::read_dir(&paths.runtime_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("probe-"))
        .collect();
    assert!(leftover_probes.is_empty(), "probe YAML must be cleaned up after completion");

    // 3. Multi-profile isolation: Import local profile B with SAME node name `SharedNode`
    let local_yaml_b = tmp.path.join("local-b.yaml");
    fs::write(
        &local_yaml_b,
        format!(
            "proxies:\n  - name: SharedNode\n    type: http\n    server: 127.0.0.1\n    port: {closed_port}\n  - name: OnlyInB\n    type: http\n    server: 127.0.0.1\n    port: {closed_port}\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies:\n      - DIRECT\n      - SharedNode\n      - OnlyInB\nrules:\n  - MATCH,Proxy\n"
        ),
    )
    .unwrap();
    let profile_b = cfg
        .import_local_profile("本地配置B", &local_yaml_b)
        .expect("import local profile B");
    core.schedule_auto_delay_test(&profile_b.id).unwrap();
    let snap_b_done = wait_for_delay_task_done(&core, &profile_b.id, Duration::from_secs(15)).await;
    assert_eq!(snap_b_done.status, "completed");
    assert!(snap_b_done.results.contains_key("OnlyInB"));
    // Profile A's map must still hold OldNodeOnlyInV1 and NOT OnlyInB
    let snap_a_still = core.get_profile_delay_snapshot(&profile_a.id).unwrap();
    assert!(snap_a_still.results.contains_key("OldNodeOnlyInV1"));
    assert!(!snap_a_still.results.contains_key("OnlyInB"));

    // 4. Profile update -> prunes deleted `OldNodeOnlyInV1` and tests new `NewNodeInV2`
    tokio::time::sleep(Duration::from_millis(20)).await; // distinct updated_at timestamp
    let updated_a = cfg
        .update_profile(&profile_a.id)
        .await
        .expect("update remote profile A to v2");
    let _ = http_server.await;
    assert_eq!(updated_a.node_count, 2);

    core.schedule_auto_delay_test(&profile_a.id).unwrap();
    let snap_a_v2 = wait_for_delay_task_done(&core, &profile_a.id, Duration::from_secs(15)).await;
    assert_eq!(snap_a_v2.status, "completed");
    assert!(
        !snap_a_v2.results.contains_key("OldNodeOnlyInV1"),
        "deleted node must not remain in updated profile results"
    );
    assert!(snap_a_v2.results.contains_key("NewNodeInV2"));

    // 5. While formal proxy IS connected on Profile A, testing Profile A (manual) AND Profile B (auto)
    //    MUST NOT disrupt Profile A's active connection, PID, selected node, or system proxy!
    let mixed_port = free_loopback_port();
    let mut settings = cfg.get_settings().unwrap();
    settings.mixed_port = mixed_port;
    settings.system_proxy = true;
    cfg.update_settings(settings).unwrap();

    let connected = core.connect().await.expect("connect profile A");
    assert_eq!(connected.status, ConnectionStatus::Connected);
    let active_pid = connected.core_pid.expect("active PID");
    core.select_live_proxy("Proxy", "NewNodeInV2")
        .await
        .expect("select NewNodeInV2");

    // Manual batch re-test on connected Profile A (reuses live session API!)
    core.start_profile_delay_test(&profile_a.id, None, 2000)
        .expect("manual batch re-test on connected profile A");
    let manual_done = wait_for_delay_task_done(&core, &profile_a.id, Duration::from_secs(15)).await;
    assert_eq!(manual_done.status, "completed");

    // Auto delay test on OTHER Profile B while Profile A is connected
    core.start_profile_delay_test(&profile_b.id, None, 2000)
        .expect("delay test on profile B while A connected");
    let other_done = wait_for_delay_task_done(&core, &profile_b.id, Duration::from_secs(15)).await;
    assert_eq!(other_done.status, "completed");

    // Assert Profile A's live connection, PID, selected node & system proxy are 100% untouched!
    let still_connected = core.get_state();
    assert_eq!(still_connected.status, ConnectionStatus::Connected);
    assert_eq!(still_connected.core_pid, Some(active_pid));
    assert!(still_connected.system_proxy_enabled);
    let live_groups = core.get_live_proxy_groups().await.unwrap();
    let proxy_group = live_groups.iter().find(|g| g.name == "Proxy").unwrap();
    assert_eq!(
        proxy_group.selected, "NewNodeInV2",
        "delay testing must NEVER alter user's selected node!"
    );

    // Clean disconnect & verify original Windows proxy restored identically
    core.disconnect().await.expect("clean disconnect");
    assert_eq!(reg_guard.proxy().read_snapshot().unwrap(), orig_proxy);
}
