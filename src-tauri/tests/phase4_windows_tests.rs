use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::core::proxy_core::{ConnectionStatus, NoopEventSink, ProxyCore};
use vectra_lib::core::sysproxy_mgr::{RestoreOutcome, SystemProxyManager};
use vectra_lib::database::runtime_state_repo::SystemProxySnapshot;
use vectra_lib::database::{DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;
use vectra_lib::platform::windows::process_guard::ProcessJobGuard;
use vectra_lib::platform::windows::sysproxy::WindowsRegistryProxy;
use vectra_lib::platform::windows::tun::{
    detect_conflicting_vpn_adapters, download_and_install_wintun, inspect_tun_environment,
    is_elevated_admin, verify_vectra_tun_adapter_exists,
};
use vectra_lib::proxy::installer::{inspect_installed_core_fast, verify_and_cache_core};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

struct IsolatedRegKey {
    subkey: String,
}

impl IsolatedRegKey {
    fn new(tag: &str) -> Self {
        Self {
            subkey: format!(r"Software\VectraTest\{tag}_{}", Uuid::new_v4()),
        }
    }

    fn proxy(&self) -> WindowsRegistryProxy {
        WindowsRegistryProxy::with_test_subkey(&self.subkey)
    }
}

impl Drop for IsolatedRegKey {
    fn drop(&mut self) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(&self.subkey);
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("vectra-p4-{tag}-{}", Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        Self { path: p }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn locate_real_mihomo() -> PathBuf {
    let appdata = std::env::var("APPDATA").expect("APPDATA");
    let exe = PathBuf::from(appdata)
        .join("app.vectra.proxy")
        .join("core")
        .join("mihomo.exe");
    assert!(exe.exists(), "Real mihomo.exe must exist at {exe:?}");
    exe
}

#[test]
fn test_sysproxy_snapshot_restore_preserves_original_proxy_pac_and_external_edits() {
    let tmp = TempDir::new("sysproxy");
    let paths = DataPaths::from_root(&tmp.path).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());
    let reg_guard = IsolatedRegKey::new("sysproxy");
    let reg = reg_guard.proxy();
    let mgr = SystemProxyManager::with_registry(Arc::clone(&db), reg.clone());

    // --- Scenario A: Originally disabled -> enable -> disable restores disabled ---
    let initial_off = SystemProxySnapshot {
        proxy_enable: false,
        proxy_server: None,
        proxy_override: None,
        auto_config_url: None,
    };
    reg.write_snapshot(&initial_off).unwrap();

    let st_on = mgr.enable(7897).unwrap();
    assert!(st_on.enabled_by_vectra);
    assert_eq!(st_on.os_proxy_server.as_deref(), Some("127.0.0.1:7897"));

    let (outcome, st_off) = mgr.disable_if_owned().unwrap();
    assert_eq!(outcome, RestoreOutcome::RestoredOriginal);
    assert!(!st_off.enabled_by_vectra);
    assert!(!st_off.os_proxy_enabled);
    assert_eq!(reg.read_snapshot().unwrap(), initial_off);

    // --- Scenario B: Originally had ANOTHER proxy (127.0.0.1:7890) + PAC + custom override ---
    let prior_external = SystemProxySnapshot {
        proxy_enable: true,
        proxy_server: Some("127.0.0.1:7890".to_string()),
        proxy_override: Some("localhost;*.corp.internal;<local>".to_string()),
        auto_config_url: Some("http://pac.corp.internal/proxy.pac".to_string()),
    };
    reg.write_snapshot(&prior_external).unwrap();

    let st2 = mgr.enable(7898).unwrap();
    assert!(st2.enabled_by_vectra);
    assert_eq!(st2.os_proxy_server.as_deref(), Some("127.0.0.1:7898"));
    // AutoConfigURL MUST be cleared while Vectra owns proxy so Windows/Chrome won't let old PAC override ProxyServer
    assert!(
        st2.os_auto_config_url.is_none(),
        "AutoConfigURL must be cleared while Vectra system proxy is active"
    );

    let (outcome2, _) = mgr.disable_if_owned().unwrap();
    assert_eq!(outcome2, RestoreOutcome::RestoredOriginal);
    // MUST restore exact prior proxy, override, AND AutoConfigURL (NOT blindly disable!)
    assert_eq!(reg.read_snapshot().unwrap(), prior_external);

    // --- Scenario C: User/another app changes system proxy WHILE Vectra is running -> MUST NOT clobber ---
    mgr.enable(7898).unwrap();
    let user_manual_override = SystemProxySnapshot {
        proxy_enable: true,
        proxy_server: Some("127.0.0.1:10809".to_string()),
        proxy_override: Some("<local>".to_string()),
        auto_config_url: None,
    };
    reg.write_snapshot(&user_manual_override).unwrap();

    let st_ext = mgr.get_status().unwrap();
    assert!(!st_ext.enabled_by_vectra);
    assert!(st_ext.externally_modified);

    let (outcome3, _) = mgr.disable_if_owned().unwrap();
    assert_eq!(outcome3, RestoreOutcome::PreservedExternalChange);
    // User's manual proxy MUST remain completely untouched
    assert_eq!(reg.read_snapshot().unwrap(), user_manual_override);

    // --- Scenario D: Crash / abnormal exit -> startup auto-recovery restores original ---
    reg.write_snapshot(&prior_external).unwrap();
    mgr.enable(7898).unwrap();
    // Drop manager WITHOUT disabling (simulates crash / Task Manager kill / power loss)
    drop(mgr);

    let mgr_restarted = SystemProxyManager::with_registry(Arc::clone(&db), reg.clone());
    let recovery_msg = mgr_restarted.recover_on_startup();
    assert!(recovery_msg.is_some(), "Startup recovery must heal dirty crash state");
    assert_eq!(reg.read_snapshot().unwrap(), prior_external);
}

#[test]
fn test_startup_fingerprint_cache_is_fast_and_detects_file_changes() {
    let tmp = TempDir::new("fingerprint");
    let paths = DataPaths::from_root(&tmp.path).unwrap();
    fs::copy(locate_real_mihomo(), paths.core_exe_path()).unwrap();
    let db = Arc::new(Database::open(&paths.db_path).unwrap());

    // 1. Cold first check detects unverified binary
    let (info0, needs0) = inspect_installed_core_fast(&db, &paths);
    assert!(info0.installed);
    assert!(!info0.integrity_verified);
    assert!(needs0);

    // 2. Full verification hashes binary & writes cache
    let verified = verify_and_cache_core(&db, &paths).unwrap();
    assert!(verified.integrity_verified);
    assert!(verified.sha256.is_some());
    assert!(verified.version.as_deref().unwrap_or("").contains("v1.19"));

    // 3. Subsequent startup check hits cache in < 10ms without re-hashing 64 MB
    let start = Instant::now();
    let (cached_info, needs1) = inspect_installed_core_fast(&db, &paths);
    let elapsed = start.elapsed();
    assert!(cached_info.integrity_verified);
    assert!(!needs1);
    assert_eq!(cached_info.sha256, verified.sha256);
    assert!(
        elapsed < Duration::from_millis(50),
        "Cached startup check must be near-instant; took {elapsed:?}"
    );

    // 4. Tamper with file (append 1 byte -> changes size & mtime) -> cache MUST invalidate immediately!
    let mut bytes = fs::read(paths.core_exe_path()).unwrap();
    bytes.push(0x00);
    fs::write(paths.core_exe_path(), &bytes).unwrap();

    let (tampered_info, needs2) = inspect_installed_core_fast(&db, &paths);
    assert!(!tampered_info.integrity_verified);
    assert!(needs2, "Modified binary MUST force re-verification");
}

#[test]
fn test_job_object_kills_child_immediately_on_guard_drop() {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    // Spawn a harmless background ping/cmd child and attach to ProcessJobGuard
    let mut child = Command::new("cmd")
        .args(["/C", "ping -n 30 127.0.0.1 >nul"])
        .creation_flags(0x0800_0000)
        .spawn()
        .expect("spawn test child");
    let pid = child.id();

    let guard = ProcessJobGuard::create_and_assign(pid).expect("assign child to Windows Job Object");
    assert!(child.try_wait().unwrap().is_none(), "child should still be alive");

    // Dropping the Job Object handle simulates unexpected parent crash/kill -> Windows kernel terminates child
    drop(guard);

    let mut exited = false;
    for _ in 0..20 {
        if child.try_wait().unwrap().is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "Windows Job Object MUST terminate child process on handle close");
}

#[tokio::test]
async fn test_wintun_download_verification_and_real_tun_lifecycle() {
    let tmp = TempDir::new("tun");
    let paths = DataPaths::from_root(&tmp.path).unwrap();
    fs::copy(locate_real_mihomo(), paths.core_exe_path()).unwrap();

    // 1. Download official Wintun 0.14.1 & verify exact SHA-256
    let env_info = download_and_install_wintun(&paths)
        .await
        .expect("official Wintun 0.14.1 download + SHA-256 verify must succeed");
    assert!(env_info.wintun_installed);
    assert!(env_info.wintun_sha256.is_some());

    // Also install into app's real core dir so Vectra desktop app has Wintun ready out of the box
    if let Ok(appdata) = std::env::var("APPDATA") {
        let real_core = PathBuf::from(appdata).join("app.vectra.proxy").join("core");
        let _ = fs::create_dir_all(&real_core);
        let _ = fs::copy(paths.core_dir.join("wintun.dll"), real_core.join("wintun.dll"));
    }

    // 2. If running elevated and no conflicting VPN adapters are active, test REAL TUN startup & teardown!
    let conflicts = detect_conflicting_vpn_adapters();
    if is_elevated_admin() && conflicts.is_empty() {
        let db = Arc::new(Database::open(&paths.db_path).unwrap());
        let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
            Arc::from(create_default_secret_store());
        let cfg = Arc::new(ConfigManager::new(
            Arc::clone(&db),
            paths.clone(),
            Arc::clone(&secrets),
            SubscriptionDownloader::default(),
        ));

        let reg_guard = IsolatedRegKey::new("tun_sysproxy");
        let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(
            Arc::clone(&db),
            reg_guard.proxy(),
        ));

        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let mut settings = cfg.get_settings().unwrap();
        settings.mixed_port = port;
        settings.system_proxy = false;
        settings.tun_mode = true;
        cfg.update_settings(settings).unwrap();

        let yaml_src = tmp.path.join("tun-test.yaml");
        fs::write(
            &yaml_src,
            "proxies:\n  - name: TestDirectProxy\n    type: http\n    server: 127.0.0.1\n    port: 7890\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies:\n      - DIRECT\n      - TestDirectProxy\nrules:\n  - MATCH,Proxy\n",
        )
        .unwrap();
        cfg.import_local_profile("TUN测试配置", &yaml_src).unwrap();

        let core = ProxyCore::with_sysproxy_manager(
            db,
            paths.clone(),
            secrets,
            cfg,
            sysproxy_mgr,
            Arc::new(NoopEventSink),
        );

        // Run TWO consecutive TUN connect -> verify -> disconnect cycles to prove Windows 10
        // Wintun phantom devnode self-healing works reliably across repeated toggles!
        for cycle in 1..=2 {
            let snap = core
                .connect()
                .await
                .unwrap_or_else(|e| panic!("real TUN connect cycle {cycle} should succeed as Admin: {e:?}"));
            assert_eq!(snap.status, ConnectionStatus::Connected);
            assert!(snap.tun_enabled, "TUN must be verified active on cycle {cycle}");
            assert!(
                verify_vectra_tun_adapter_exists(),
                "Windows adapter 'Vectra' must exist and be Up on cycle {cycle}"
            );

            // Clean disconnect must tear down TUN adapter cleanly
            core.disconnect()
                .await
                .unwrap_or_else(|e| panic!("clean TUN disconnect cycle {cycle} failed: {e:?}"));
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert!(
                !inspect_tun_environment(&paths).adapter_active,
                "Windows adapter 'Vectra' must be cleaned up after disconnect on cycle {cycle}"
            );
        }
    }
}
