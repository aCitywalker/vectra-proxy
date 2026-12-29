//! Comprehensive Automated Tests for Auto-Select Best Node (Section 9):
//! - 9.1 Algorithm rules (filtering, single/multi-sample, flakiness, hysteresis, cooldown, expiry, empty)
//! - 9.2 Auto vs Manual mode priority, delay-update immunity in manual mode, restart recovery
//! - 9.3 Multi-profile isolation (identical node names, profile update removing active node, deletion)
//! - 9.4 Real Mihomo Selector integration (applied via API, original YAML untouched, zero duplicate core)

use chrono::Utc;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::core::auto_selector::{
    evaluate_best_node, AutoSelectError, CandidateMetric, NodeDelaySample, DELAY_EXPIRY_MS,
    SWITCH_COOLDOWN_MS,
};
use vectra_lib::core::proxy_core::{ConnectionStatus, NoopEventSink, ProxyCore};
use vectra_lib::core::sysproxy_mgr::SystemProxyManager;
use vectra_lib::database::{DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;
use vectra_lib::platform::windows::sysproxy::WindowsRegistryProxy;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("vectra-auto-{prefix}-{}", Uuid::new_v4()));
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
        let subkey = format!(r"Software\VectraTest\AutoSel_{label}_{}", Uuid::new_v4());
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

fn ok_metric(name: &str, delay_ms: u32, ts: i64) -> CandidateMetric {
    CandidateMetric {
        node_name: name.to_string(),
        latest_status: "ok".to_string(),
        latest_delay_ms: Some(delay_ms),
        latest_updated_at: ts,
        consecutive_failures: 0,
        recent_samples: vec![NodeDelaySample {
            status: "ok".to_string(),
            delay_ms: Some(delay_ms),
            tested_at: ts,
        }],
    }
}

#[test]
fn test_auto_select_algorithm_rules_hysteresis_cooldown_expiry_and_stability() {
    let now = 1_700_000_000_000i64;
    let candidates = vec![
        "Node-Failed".to_string(),
        "Node-Timeout".to_string(),
        "Node-Untested".to_string(),
        "Node-Expired".to_string(),
        "Node-Flaky".to_string(),
        "Node-Stable".to_string(),
        "Node-Fast".to_string(),
    ];

    let mut metrics = HashMap::new();
    metrics.insert(
        "Node-Failed".into(),
        CandidateMetric {
            node_name: "Node-Failed".into(),
            latest_status: "error".into(),
            latest_delay_ms: None,
            latest_updated_at: now,
            consecutive_failures: 1,
            recent_samples: vec![],
        },
    );
    metrics.insert(
        "Node-Timeout".into(),
        CandidateMetric {
            node_name: "Node-Timeout".into(),
            latest_status: "timeout".into(),
            latest_delay_ms: None,
            latest_updated_at: now,
            consecutive_failures: 1,
            recent_samples: vec![],
        },
    );
    // Node-Untested intentionally absent
    metrics.insert(
        "Node-Expired".into(),
        ok_metric("Node-Expired", 10, now - DELAY_EXPIRY_MS - 1000),
    );
    // Flaky node: 55ms now, but had a recent failure (+40ms flakiness penalty -> 95ms effective)
    metrics.insert(
        "Node-Flaky".into(),
        CandidateMetric {
            node_name: "Node-Flaky".into(),
            latest_status: "ok".into(),
            latest_delay_ms: Some(55),
            latest_updated_at: now,
            consecutive_failures: 0,
            recent_samples: vec![
                NodeDelaySample {
                    status: "timeout".into(),
                    delay_ms: None,
                    tested_at: now - 5000,
                },
                NodeDelaySample {
                    status: "ok".into(),
                    delay_ms: Some(55),
                    tested_at: now,
                },
            ],
        },
    );
    // Stable node: consistent 70ms -> 70ms effective (beats 95ms flaky node!)
    metrics.insert(
        "Node-Stable".into(),
        CandidateMetric {
            node_name: "Node-Stable".into(),
            latest_status: "ok".into(),
            latest_delay_ms: Some(70),
            latest_updated_at: now,
            consecutive_failures: 0,
            recent_samples: vec![
                NodeDelaySample {
                    status: "ok".into(),
                    delay_ms: Some(72),
                    tested_at: now - 5000,
                },
                NodeDelaySample {
                    status: "ok".into(),
                    delay_ms: Some(68),
                    tested_at: now - 2000,
                },
                NodeDelaySample {
                    status: "ok".into(),
                    delay_ms: Some(70),
                    tested_at: now,
                },
            ],
        },
    );
    metrics.insert("Node-Fast".into(), ok_metric("Node-Fast", 40, now));

    // 1. Fresh pick chooses Node-Fast (40ms), ignoring expired 10ms, failed, timeout, untested
    let d1 = evaluate_best_node(&candidates, &metrics, None, None, now).expect("should select best");
    assert_eq!(d1.selected_node, "Node-Fast");
    assert_eq!(d1.delay_ms, 40);
    assert!(!d1.kept_current);

    // 2. Without Node-Fast, stable 70ms beats flaky 55ms (+40ms penalty = 95ms)
    let no_fast: Vec<String> = candidates
        .iter()
        .filter(|n| n.as_str() != "Node-Fast")
        .cloned()
        .collect();
    let d_stable = evaluate_best_node(&no_fast, &metrics, None, None, now).expect("pick stable");
    assert_eq!(d_stable.selected_node, "Node-Stable");

    // 3. Hysteresis: current node 70ms vs 40ms is only 30ms gain (< 35ms threshold) -> keep current!
    let d_hyst = evaluate_best_node(
        &candidates,
        &metrics,
        Some("Node-Stable"),
        Some(now - SWITCH_COOLDOWN_MS - 5000),
        now,
    )
    .expect("hysteresis keep");
    assert_eq!(d_hyst.selected_node, "Node-Stable");
    assert!(d_hyst.kept_current);

    // 4. Cooldown: even when Node-Fast improves to 15ms (55ms gain & >25%), stay on healthy current within cooldown
    metrics.insert("Node-Fast".into(), ok_metric("Node-Fast", 15, now));
    let d_cool = evaluate_best_node(
        &candidates,
        &metrics,
        Some("Node-Stable"),
        Some(now - 5000), // 5s ago < 30s cooldown
        now,
    )
    .expect("cooldown keep");
    assert_eq!(d_cool.selected_node, "Node-Stable");
    assert!(d_cool.kept_current);

    // 5. After cooldown expires, significant improvement (70ms -> 15ms) triggers switch to Node-Fast!
    let d_switch = evaluate_best_node(
        &candidates,
        &metrics,
        Some("Node-Stable"),
        Some(now - SWITCH_COOLDOWN_MS - 1000),
        now,
    )
    .expect("switch after cooldown");
    assert_eq!(d_switch.selected_node, "Node-Fast");
    assert!(!d_switch.kept_current);

    // 6. Current node fails -> IMMEDIATELY bypasses cooldown!
    metrics.insert(
        "Node-Stable".into(),
        CandidateMetric {
            node_name: "Node-Stable".into(),
            latest_status: "timeout".into(),
            latest_delay_ms: None,
            latest_updated_at: now,
            consecutive_failures: 1,
            recent_samples: vec![],
        },
    );
    let d_failover = evaluate_best_node(
        &candidates,
        &metrics,
        Some("Node-Stable"),
        Some(now - 1000), // just 1s ago, but current failed!
        now,
    )
    .expect("failover bypasses cooldown");
    assert_eq!(d_failover.selected_node, "Node-Fast");
    assert!(!d_failover.kept_current);

    // 7. All failed or expired -> explicit errors, never random node!
    let only_failed = vec!["Node-Failed".to_string(), "Node-Timeout".to_string()];
    assert_eq!(
        evaluate_best_node(&only_failed, &metrics, None, None, now),
        Err(AutoSelectError::NoValidMeasurements)
    );
    let only_expired = vec!["Node-Expired".to_string()];
    assert_eq!(
        evaluate_best_node(&only_expired, &metrics, None, None, now),
        Err(AutoSelectError::AllMeasurementsExpired)
    );
}

#[tokio::test]
async fn test_auto_and_manual_modes_mihomo_integration_restart_and_multi_profile_isolation() {
    let tmp = TempDir::new("mihomo-int");
    let app_core_dir = tmp.path.join("install_core");
    let user_root = tmp.path.join("appdata");
    fs::create_dir_all(&app_core_dir).unwrap();
    fs::copy(locate_verified_mihomo(), app_core_dir.join("mihomo.exe")).unwrap();

    let paths = DataPaths::with_bundled_core_dir(&user_root, Some(app_core_dir.clone())).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let cfg = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    ));

    let reg_guard = IsolatedRegKey::new("auto_mihomo");
    let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(
        Arc::clone(&db),
        reg_guard.proxy(),
    ));

    let port = free_loopback_port();
    let mut settings = cfg.get_settings().unwrap();
    settings.mixed_port = port;
    settings.system_proxy = false;
    cfg.update_settings(settings).unwrap();

    // Profile A (remote, supports update test later!)
    let yaml_a_v1 = r#"proxies:
  - name: SharedNode
    type: http
    server: 127.0.0.1
    port: 7890
  - name: Node-Fast
    type: http
    server: 127.0.0.1
    port: 7890
  - name: Node-Slow
    type: http
    server: 127.0.0.1
    port: 7890
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - SharedNode
      - Node-Fast
      - Node-Slow
      - DIRECT
rules:
  - MATCH,Proxy
"#;
    let yaml_a_v2 = r#"proxies:
  - name: SharedNode
    type: http
    server: 127.0.0.1
    port: 7890
  - name: Node-V2-Best
    type: http
    server: 127.0.0.1
    port: 7890
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - SharedNode
      - Node-V2-Best
      - DIRECT
rules:
  - MATCH,Proxy
"#;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let v1 = yaml_a_v1.to_string();
    let v2 = yaml_a_v2.to_string();
    let server = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for body in [v1, v2] {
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

    let profile_a = cfg
        .add_remote_profile("订阅A", &format!("http://{addr}/a.yaml"))
        .await
        .expect("add profile A");
    let raw_a_before = fs::read_to_string(paths.profile_yaml_path(&profile_a.file_name)).unwrap();

    // Profile B (local) with SAME node names (`SharedNode`, `Node-Fast`, `Node-Slow`)
    let yaml_b_path = tmp.path.join("b.yaml");
    fs::write(&yaml_b_path, yaml_a_v1).unwrap();
    let profile_b = cfg
        .import_local_profile("订阅B", &yaml_b_path)
        .expect("import profile B");

    let core = ProxyCore::with_sysproxy_manager(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        Arc::clone(&cfg),
        Arc::clone(&sysproxy_mgr),
        Arc::new(NoopEventSink),
    );

    // 1. Seed fresh measurements for Profile A (Node-Fast=35ms, SharedNode=140ms, Node-Slow=260ms)
    //    and DIFFERENT measurements for Profile B (SharedNode=25ms, Node-Fast=300ms) to test multi-profile isolation!
    let now = Utc::now().timestamp_millis();
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "SharedNode", "ok", Some(140), now);
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "Node-Fast", "ok", Some(35), now);
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "Node-Slow", "ok", Some(260), now);

    core.delay_tester()
        .record_node_measurement(&profile_b.id, "SharedNode", "ok", Some(25), now);
    core.delay_tester()
        .record_node_measurement(&profile_b.id, "Node-Fast", "ok", Some(300), now);

    // Connect Profile A (defaults to `auto` mode!) -> Mihomo must automatically pick `Node-Fast`!
    let snap = core.connect().await.expect("connect profile A");
    assert_eq!(snap.status, ConnectionStatus::Connected);
    assert_eq!(snap.selection_mode, "auto");
    let pid = snap.core_pid.expect("running core PID");
    let live_groups = core.get_live_proxy_groups().await.unwrap();
    let proxy_grp = live_groups.iter().find(|g| g.name == "Proxy").unwrap();
    assert_eq!(
        proxy_grp.selected, "Node-Fast",
        "Auto mode must apply best node Node-Fast directly to Mihomo Selector group"
    );

    // Profile B auto-evaluation must pick `SharedNode` (25ms) without interfering with Profile A!
    let sel_b = core
        .set_selection_mode(&profile_b.id, "auto")
        .await
        .expect("auto select profile B");
    assert_eq!(sel_b.active_node.as_deref(), Some("SharedNode"));
    // Confirm Profile A's live Mihomo selection is STILL Node-Fast!
    let live_groups_after_b = core.get_live_proxy_groups().await.unwrap();
    assert_eq!(
        live_groups_after_b
            .iter()
            .find(|g| g.name == "Proxy")
            .unwrap()
            .selected,
        "Node-Fast"
    );
    assert_eq!(core.get_state().core_pid, Some(pid), "must never duplicate Mihomo");

    // 2. Manual selection priority: user clicks `Node-Slow` -> switches to `manual` mode!
    core.select_live_proxy("Proxy", "Node-Slow")
        .await
        .expect("manual select Node-Slow");
    let sel_a_manual = core.get_profile_selection_state(&profile_a.id);
    assert_eq!(sel_a_manual.mode, "manual");
    assert_eq!(sel_a_manual.active_node.as_deref(), Some("Node-Slow"));

    // Even if `Node-Slow` fails and `Node-Fast` gets 20ms, batch completion in MANUAL mode MUST NOT switch!
    let now2 = Utc::now().timestamp_millis();
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "Node-Slow", "timeout", None, now2);
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "Node-Fast", "ok", Some(20), now2);
    core.on_delay_batch_completed(&profile_a.id).await.unwrap();
    let live_still_manual = core.get_live_proxy_groups().await.unwrap();
    assert_eq!(
        live_still_manual
            .iter()
            .find(|g| g.name == "Proxy")
            .unwrap()
            .selected,
        "Node-Slow",
        "Manual mode MUST NEVER be overridden by auto-select or delay updates!"
    );

    // 3. Re-enable `auto` mode -> immediately switches Mihomo back to `Node-Fast` (20ms)!
    let sel_a_auto = core
        .set_selection_mode(&profile_a.id, "auto")
        .await
        .expect("re-enable auto mode");
    assert_eq!(sel_a_auto.mode, "auto");
    assert_eq!(sel_a_auto.auto_status, "selected");
    assert_eq!(sel_a_auto.active_node.as_deref(), Some("Node-Fast"));
    let live_auto_again = core.get_live_proxy_groups().await.unwrap();
    assert_eq!(
        live_auto_again
            .iter()
            .find(|g| g.name == "Proxy")
            .unwrap()
            .selected,
        "Node-Fast"
    );

    // Confirm original raw YAML was NEVER modified!
    let raw_a_after = fs::read_to_string(paths.profile_yaml_path(&profile_a.file_name)).unwrap();
    assert_eq!(raw_a_before, raw_a_after, "original subscription YAML must stay untouched");

    // 4. Subscription update removes `Node-Fast` and adds `Node-V2-Best` -> auto-select switches to `Node-V2-Best`!
    cfg.update_profile(&profile_a.id)
        .await
        .expect("update profile A to v2");
    let _ = server.await;
    let now3 = Utc::now().timestamp_millis();
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "SharedNode", "ok", Some(150), now3);
    core.delay_tester()
        .record_node_measurement(&profile_a.id, "Node-V2-Best", "ok", Some(45), now3);
    // Restart core with updated v2 YAML so Mihomo loads Node-V2-Best
    let restarted = core.restart().await.expect("restart with v2 profile");
    assert_eq!(restarted.status, ConnectionStatus::Connected);
    let live_v2 = core.get_live_proxy_groups().await.unwrap();
    assert_eq!(
        live_v2.iter().find(|g| g.name == "Proxy").unwrap().selected,
        "Node-V2-Best",
        "Auto mode must re-select valid new node when old active node disappears after update"
    );

    // 5. Delete Profile B -> selection state removed cleanly
    core.remove_profile_delay_state(&profile_b.id);
    cfg.delete_profile(&profile_b.id).unwrap();

    // 6. Restart recovery: switch Profile A to manual (`SharedNode`), disconnect, recreate ProxyCore
    core.select_live_proxy("Proxy", "SharedNode").await.unwrap();
    core.disconnect().await.unwrap();
    drop(core);

    let core_restarted = ProxyCore::with_sysproxy_manager(
        Arc::clone(&db),
        paths.clone(),
        secrets,
        cfg,
        sysproxy_mgr,
        Arc::new(NoopEventSink),
    );
    let restored_sel = core_restarted.get_profile_selection_state(&profile_a.id);
    assert_eq!(
        restored_sel.mode, "manual",
        "Persisted manual selection mode must survive app restart"
    );
    assert_eq!(restored_sel.manual_node.as_deref(), Some("SharedNode"));
}

/// Regression test: calling `start_profile_delay_test` from a SYNCHRONOUS non-Tokio thread
/// MUST NOT panic with "there is no reactor running" (uses `tauri::async_runtime::spawn` fallback).
#[test]
fn test_start_profile_delay_test_from_sync_thread_never_panics() {
    let tmp = TempDir::new("sync-spawn");
    let paths = DataPaths::from_root(&tmp.path).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let cfg = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    ));
    let reg_guard = IsolatedRegKey::new("sync_spawn");
    let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(
        Arc::clone(&db),
        reg_guard.proxy(),
    ));
    let yaml_path = tmp.path.join("sync.yaml");
    fs::write(
        &yaml_path,
        "proxies:\n  - name: SyncNode\n    type: http\n    server: 127.0.0.1\n    port: 7890\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies:\n      - SyncNode\nrules:\n  - MATCH,Proxy\n",
    )
    .unwrap();
    let profile = cfg.import_local_profile("同步线程测试", &yaml_path).unwrap();

    let core = ProxyCore::with_sysproxy_manager(
        db,
        paths,
        secrets,
        cfg,
        sysproxy_mgr,
        Arc::new(NoopEventSink),
    );

    // Must succeed cleanly from a plain non-Tokio thread without panicking!
    let snap = core
        .start_profile_delay_test(&profile.id, None, 2000)
        .expect("start_profile_delay_test from sync thread must not panic");
    assert_eq!(snap.status, "running");
    assert_eq!(snap.total, 1);
    core.shutdown_sync();
}
