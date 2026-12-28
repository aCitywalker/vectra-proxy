//! Phase 5 Final Stability, Backup/Restore Security, Crash Recovery & Soak Tests.
//! Uses real Mihomo v1.19.36 and isolated Windows Registry test keys (never alters host proxy).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::core::proxy_core::{ConnectionStatus, NoopEventSink, ProxyCore};
use vectra_lib::core::sysproxy_mgr::SystemProxyManager;
use vectra_lib::database::runtime_state_repo::SystemProxySnapshot;
use vectra_lib::database::{DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;
use vectra_lib::platform::windows::sysproxy::WindowsRegistryProxy;
use vectra_lib::proxy::process::MihomoProcessManager;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("vectra-p5-{prefix}-{}", Uuid::new_v4()));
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
        let subkey = format!(r"Software\VectraTest\P5_{label}_{}", Uuid::new_v4());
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

fn locate_real_mihomo() -> PathBuf {
    let appdata = std::env::var("APPDATA").expect("APPDATA must be set");
    let installed = PathBuf::from(appdata)
        .join("app.vectra.proxy")
        .join("core")
        .join("mihomo.exe");
    assert!(
        installed.exists(),
        "Real Mihomo binary must exist at {}",
        installed.display()
    );
    installed
}

fn free_loopback_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn sample_yaml(tag: &str) -> String {
    format!(
        r#"proxies:
  - name: Node-Alpha-{tag}
    type: http
    server: 127.0.0.1
    port: 7890
  - name: Node-Beta-{tag}
    type: http
    server: 127.0.0.1
    port: 7890
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - DIRECT
      - Node-Alpha-{tag}
      - Node-Beta-{tag}
rules:
  - DOMAIN-SUFFIX,example.com,Proxy
  - MATCH,Proxy
"#
    )
}

#[tokio::test]
async fn test_full_versioned_backup_export_import_security_and_failure_preservation() {
    let tmp = TempDir::new("backup");
    let paths = DataPaths::from_root(&tmp.path).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());

    // Start local HTTP server serving a valid Clash YAML to test real remote profile backup
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let yaml_body = sample_yaml("Remote");
    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                yaml_body.len(),
                yaml_body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let cfg = ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    );

    let secret_token = "SUPER_SECRET_BACKUP_TOKEN_98765";
    let remote_url = format!("http://{addr}/sub?token={secret_token}&flag=private");
    let remote = cfg
        .add_remote_profile("主远程订阅", &remote_url)
        .await
        .expect("add remote profile");
    let _ = server.await;

    let local_yaml = tmp.path.join("local.yaml");
    fs::write(&local_yaml, sample_yaml("Local")).unwrap();
    let local = cfg
        .import_local_profile("备用本地配置", &local_yaml)
        .expect("import local profile");

    // Customize settings & proxy selections
    let mut custom_settings = cfg.get_settings().unwrap();
    custom_settings.mixed_port = 17901;
    custom_settings.theme = "dark".to_string();
    custom_settings.proxy_mode = "global".to_string();
    cfg.update_settings(custom_settings.clone()).unwrap();

    cfg.save_proxy_selection(&remote.id, "Proxy", "Node-Beta-Remote")
        .unwrap();
    cfg.save_proxy_selection(&local.id, "Proxy", "Node-Alpha-Local")
        .unwrap();

    // 1. Export full backup
    let backup_file = tmp.path.join("vectra-full-backup-v1.json");
    let exported_count = cfg
        .export_full_backup_to_file(&backup_file)
        .expect("export full backup");
    assert_eq!(exported_count, 2);

    // 2. SECURITY: Backup file MUST NOT contain plaintext URL or secret token!
    let raw_backup = fs::read_to_string(&backup_file).unwrap();
    assert!(
        !raw_backup.contains(secret_token),
        "Backup JSON must NEVER expose plaintext subscription tokens!"
    );
    assert!(
        !raw_backup.contains(&remote_url),
        "Backup JSON must NEVER expose plaintext subscription URLs!"
    );
    assert!(raw_backup.contains("\"format\": \"vectra-backup\""));
    assert!(raw_backup.contains("\"schemaVersion\": 1"));
    assert!(raw_backup.contains("\"urlProtectedDpapiHex\""));

    // 3. FAILURE PRESERVATION: Invalid imports must reject cleanly and preserve existing state
    let corrupt_file = tmp.path.join("corrupt.json");
    fs::write(&corrupt_file, "{not-valid-json").unwrap();
    assert!(cfg.import_full_backup_from_file(&corrupt_file).is_err());

    let bad_ver_file = tmp.path.join("bad-ver.json");
    fs::write(&bad_ver_file, raw_backup.replace("\"schemaVersion\": 1", "\"schemaVersion\": 99"))
        .unwrap();
    assert!(cfg.import_full_backup_from_file(&bad_ver_file).is_err());

    let bad_yaml_file = tmp.path.join("bad-yaml.json");
    let mut parsed_json: serde_json::Value = serde_json::from_str(&raw_backup).unwrap();
    parsed_json["profiles"][0]["yamlContent"] = serde_json::Value::String("not: [valid".into());
    fs::write(&bad_yaml_file, serde_json::to_string(&parsed_json).unwrap()).unwrap();
    assert!(cfg.import_full_backup_from_file(&bad_yaml_file).is_err());

    let bad_port_file = tmp.path.join("bad-port.json");
    let mut bad_port_json: serde_json::Value = serde_json::from_str(&raw_backup).unwrap();
    bad_port_json["settings"]["mixedPort"] = serde_json::Value::Number(80.into());
    fs::write(&bad_port_file, serde_json::to_string(&bad_port_json).unwrap()).unwrap();
    assert!(cfg.import_full_backup_from_file(&bad_port_file).is_err());

    // Confirm existing DB state is 100% untouched after all failed import attempts
    assert_eq!(cfg.list_profiles().unwrap().len(), 2);
    assert_eq!(cfg.get_settings().unwrap().mixed_port, 17901);
    assert_eq!(
        cfg.get_proxy_selections(&remote.id)
            .unwrap()
            .get("Proxy")
            .map(String::as_str),
        Some("Node-Beta-Remote")
    );

    // 4. CLEAN RESTORE into a completely fresh Vectra database
    let tmp_restore = TempDir::new("backup-restore");
    let paths_restore = DataPaths::from_root(&tmp_restore.path).unwrap();
    let db_restore = Arc::new(Database::open(&paths_restore.db_path).unwrap());
    let cfg_restore = ConfigManager::new(
        Arc::clone(&db_restore),
        paths_restore.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    );

    let summary = cfg_restore
        .import_full_backup_from_file(&backup_file)
        .expect("import valid backup into fresh DB");
    assert_eq!(summary.profiles_restored, 2);
    assert_eq!(summary.selections_restored, 2);
    assert_eq!(summary.remote_fallback_to_local, 0);
    assert_eq!(summary.settings.mixed_port, 17901);
    assert_eq!(summary.settings.theme, "dark");
    assert_eq!(summary.settings.proxy_mode, "global");

    let restored_profiles = cfg_restore.list_profiles().unwrap();
    assert_eq!(restored_profiles.len(), 2);
    assert_eq!(
        cfg_restore
            .get_proxy_selections(&remote.id)
            .unwrap()
            .get("Proxy")
            .map(String::as_str),
        Some("Node-Beta-Remote")
    );
    assert!(paths_restore.profile_yaml_path(&format!("{}.yaml", remote.id)).exists());

    // 5. CROSS-MACHINE DPAPI FALLBACK: undecryptable DPAPI blob safely falls back to working local profile
    let mut cross_pc_json: serde_json::Value = serde_json::from_str(&raw_backup).unwrap();
    for p in cross_pc_json["profiles"].as_array_mut().unwrap() {
        if p["sourceType"] == "remote" {
            p["urlProtectedDpapiHex"] = serde_json::Value::String("deadbeef01020304".into());
        }
    }
    let cross_pc_file = tmp.path.join("cross-pc-backup.json");
    fs::write(&cross_pc_file, serde_json::to_string(&cross_pc_json).unwrap()).unwrap();

    let fallback_summary = cfg_restore
        .import_full_backup_from_file(&cross_pc_file)
        .expect("cross-PC backup should safely fall back to local profile");
    assert_eq!(fallback_summary.profiles_restored, 2);
    assert_eq!(fallback_summary.remote_fallback_to_local, 1);
    assert!(cfg_restore
        .list_profiles()
        .unwrap()
        .iter()
        .all(|p| p.source_type == "local"));
}

#[tokio::test]
async fn test_repeated_connect_disconnect_node_switching_crash_recovery_and_soak_stability() {
    let tmp = TempDir::new("stability");
    let paths = DataPaths::from_root(&tmp.path).unwrap();
    fs::copy(locate_real_mihomo(), paths.core_exe_path()).unwrap();

    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let cfg = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    ));

    // Isolated registry seeded with pre-existing corporate proxy + PAC to verify zero leaks!
    let reg_guard = IsolatedRegKey::new("soak");
    let orig_snapshot = SystemProxySnapshot {
        proxy_enable: true,
        proxy_server: Some("10.10.0.5:8080".to_string()),
        proxy_override: Some("localhost;127.*;*.corp.local".to_string()),
        auto_config_url: Some("http://pac.corp.local/proxy.pac".to_string()),
    };
    reg_guard.proxy().write_snapshot(&orig_snapshot).unwrap();

    let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(
        Arc::clone(&db),
        reg_guard.proxy(),
    ));

    let port = free_loopback_port();
    let mut settings = cfg.get_settings().unwrap();
    settings.mixed_port = port;
    settings.system_proxy = true;
    settings.tun_mode = false;
    cfg.update_settings(settings).unwrap();

    let yaml_src = tmp.path.join("stability.yaml");
    fs::write(&yaml_src, sample_yaml("Soak")).unwrap();
    let profile = cfg.import_local_profile("稳定性测试配置", &yaml_src).unwrap();

    let core = ProxyCore::with_sysproxy_manager(
        Arc::clone(&db),
        paths.clone(),
        secrets,
        Arc::clone(&cfg),
        sysproxy_mgr,
        Arc::new(NoopEventSink),
    );

    // 1. Repeated Connect & Disconnect (5 consecutive cycles) with system proxy restore check
    for cycle in 1..=5 {
        let snap = core
            .connect()
            .await
            .unwrap_or_else(|e| panic!("cycle {cycle} connect failed: {e:?}"));
        assert_eq!(snap.status, ConnectionStatus::Connected);
        assert!(snap.core_running);
        assert!(snap.local_proxy_ready);
        assert!(snap.system_proxy_enabled);
        let cur_os = reg_guard.proxy().read_snapshot().unwrap();
        assert_eq!(
            cur_os.proxy_server.as_deref(),
            Some(format!("127.0.0.1:{port}").as_str())
        );

        let stopped = core
            .disconnect()
            .await
            .unwrap_or_else(|e| panic!("cycle {cycle} disconnect failed: {e:?}"));
        assert_eq!(stopped.status, ConnectionStatus::Disconnected);
        assert!(!stopped.core_running);
        assert!(!stopped.system_proxy_enabled);

        // Pre-Vectra proxy MUST be restored identically after every cycle
        let restored_os = reg_guard.proxy().read_snapshot().unwrap();
        assert_eq!(
            restored_os, orig_snapshot,
            "cycle {cycle}: pre-Vectra proxy must be restored verbatim"
        );
    }

    // 2. Repeated node switching (10 iterations) + persistence verification
    let snap = core.connect().await.expect("connect for node switching");
    let pid_before_crash = snap.core_pid.expect("running core PID");
    let nodes = ["Node-Alpha-Soak", "Node-Beta-Soak", "DIRECT"];
    for i in 0..10 {
        let target = nodes[i % nodes.len()];
        core.select_live_proxy("Proxy", target)
            .await
            .unwrap_or_else(|e| panic!("switch {i} to {target} failed: {e:?}"));
        let groups = core.get_live_proxy_groups().await.unwrap();
        let g = groups.iter().find(|g| g.name == "Proxy").unwrap();
        assert_eq!(g.selected, target);
    }
    let persisted = cfg.get_proxy_selections(&profile.id).unwrap();
    assert_eq!(persisted.get("Proxy").map(String::as_str), Some(nodes[9 % nodes.len()]));

    // 3. Simulate unexpected Mihomo crash & verify detection + recovery
    let killed = vectra_lib::platform::windows::process_guard::terminate_if_exact_exe(
        pid_before_crash,
        &paths.core_exe_path(),
    );
    assert!(killed, "test harness must kill managed Mihomo process to simulate crash");

    let mut detected_crash = false;
    for _ in 0..25 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let st = core.get_state();
        if !st.core_running && st.status == ConnectionStatus::Error {
            detected_crash = true;
            break;
        }
    }
    assert!(detected_crash, "ProxyCore watcher must detect unexpected Mihomo exit");

    // Reconnect cleanly right after crash & run 10s live soak polling connections/traffic
    let recovered = core.connect().await.expect("clean reconnect after crash");
    assert_eq!(recovered.status, ConnectionStatus::Connected);
    assert_ne!(recovered.core_pid, Some(pid_before_crash));

    for _ in 0..10 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let _ = core.get_live_connections().await.expect("live connections during soak");
        let _ = core.get_traffic_snapshot();
        assert_eq!(core.get_state().status, ConnectionStatus::Connected);
    }

    // 4. Simulate uninstall cleanup while core + sysproxy are active
    let cleanup_proc = MihomoProcessManager::new(Arc::clone(&db), paths.clone());
    assert!(
        cleanup_proc.cleanup_stale_process(),
        "uninstall cleanup must stop Vectra-owned Mihomo process"
    );
    let cleanup_sp = SystemProxyManager::with_registry(Arc::clone(&db), reg_guard.proxy());
    cleanup_sp.disable_if_owned().expect("uninstall cleanup restores proxy");
    assert_eq!(reg_guard.proxy().read_snapshot().unwrap(), orig_snapshot);

    // 5. Verify SQLite database integrity after all stress operations
    let conn = db.lock().unwrap();
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok", "SQLite DB integrity_check must be ok");
    drop(conn);
    assert_eq!(cfg.list_profiles().unwrap().len(), 1);
}
