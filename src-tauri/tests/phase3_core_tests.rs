use reqwest::{Client, Proxy};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener as AsyncTcpListener;
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::core::proxy_core::{
    ConnectionStateSnapshot, ConnectionStatus, CoreEventSink, ProxyCore, TrafficEventPayload,
    find_free_loopback_port,
};
use vectra_lib::core::sysproxy_mgr::SystemProxyManager;
use vectra_lib::database::{DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;
use vectra_lib::platform::windows::sysproxy::WindowsRegistryProxy;
use vectra_lib::proxy::api_client::MihomoApiClient;
use vectra_lib::proxy::process::CoreLogLine;
use vectra_lib::proxy::runtime_config::RuntimeConfigBuilder;

struct RecordingSink {
    states: Mutex<Vec<ConnectionStateSnapshot>>,
    traffic: Mutex<Vec<TrafficEventPayload>>,
    logs: Mutex<Vec<CoreLogLine>>,
}

impl RecordingSink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            states: Mutex::new(Vec::new()),
            traffic: Mutex::new(Vec::new()),
            logs: Mutex::new(Vec::new()),
        })
    }
}

impl CoreEventSink for RecordingSink {
    fn emit_state(&self, state: &ConnectionStateSnapshot) {
        self.states.lock().unwrap().push(state.clone());
    }
    fn emit_traffic(&self, traffic: &TrafficEventPayload) {
        self.traffic.lock().unwrap().push(traffic.clone());
    }
    fn emit_log(&self, log: &CoreLogLine) {
        self.logs.lock().unwrap().push(log.clone());
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("vectra-p3-{tag}-{}", Uuid::new_v4()));
        fs::create_dir_all(&p).expect("create temp test dir");
        Self { path: p }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Locates the verified official Mihomo binary downloaded into `%APPDATA%\app.vectra.proxy\core\mihomo.exe`.
fn locate_installed_mihomo() -> PathBuf {
    let appdata = std::env::var("APPDATA").expect("APPDATA env var should exist on Windows");
    let exe = PathBuf::from(appdata)
        .join("app.vectra.proxy")
        .join("core")
        .join("mihomo.exe");
    assert!(
        exe.exists(),
        "Real Mihomo binary must exist at {:?} for Phase 3 real-kernel integration tests",
        exe
    );
    exe
}

fn copy_real_mihomo_into(paths: &DataPaths) {
    let src = locate_installed_mihomo();
    let dst = paths.core_exe_path();
    fs::copy(&src, &dst).expect("copy official mihomo.exe into isolated test core_dir");
}

fn pick_ephemeral_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let p = l.local_addr().unwrap().port();
    drop(l);
    p
}

fn build_sample_yaml(dead_port: u16) -> String {
    format!(
        r#"mixed-port: 7890
external-controller: 0.0.0.0:9090
dns:
  enable: true
  nameserver:
    - 223.5.5.5
proxies:
  - name: "DeadNodeA"
    type: http
    server: 127.0.0.1
    port: {dead_port}
  - name: "DeadNodeB"
    type: socks5
    server: 127.0.0.1
    port: {dead_port}
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "DIRECT"
      - "DeadNodeA"
      - "DeadNodeB"
rules:
  - DOMAIN-SUFFIX,example.invalid,Proxy
  - MATCH,Proxy
"#
    )
}

fn create_stack(
    root: &Path,
    install_core: bool,
    mixed_port: u16,
) -> (Arc<ConfigManager>, Arc<ProxyCore>, Arc<RecordingSink>) {
    let paths = DataPaths::from_root(root).expect("init DataPaths");
    if install_core {
        copy_real_mihomo_into(&paths);
    }
    let db = Arc::new(Database::open(&paths.db_path).expect("open SQLite"));
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    let config_mgr = Arc::new(ConfigManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&secrets),
        SubscriptionDownloader::default(),
    ));

    let mut settings = config_mgr.get_settings().unwrap();
    settings.mixed_port = mixed_port;
    config_mgr.update_settings(settings).unwrap();

    let sink = RecordingSink::new();
    let test_reg = WindowsRegistryProxy::with_test_subkey(format!(
        r"Software\VectraTest\P3_{}",
        Uuid::new_v4()
    ));
    let sysproxy_mgr = Arc::new(SystemProxyManager::with_registry(Arc::clone(&db), test_reg));
    let core = ProxyCore::with_sysproxy_manager(
        db,
        paths,
        secrets,
        Arc::clone(&config_mgr),
        sysproxy_mgr,
        sink.clone(),
    );
    (config_mgr, core, sink)
}

fn import_yaml(config_mgr: &ConfigManager, root: &Path, yaml: &str) -> String {
    let src = root.join(format!("src-{}.yaml", Uuid::new_v4()));
    fs::write(&src, yaml).unwrap();
    let prof = config_mgr.import_local_profile("实测配置", &src).unwrap();
    prof.id
}

#[tokio::test]
async fn test_real_mihomo_lifecycle_isolation_auth_nodes_delay_traffic_connections_and_restart() {
    let tmp = TempDir::new("full-lifecycle");
    let dead_port = pick_ephemeral_port();
    let mixed_port = pick_ephemeral_port();

    let (config_mgr, core, sink) = create_stack(&tmp.path, true, mixed_port);
    let raw_yaml_text = build_sample_yaml(dead_port);
    let profile_id = import_yaml(&config_mgr, &tmp.path, &raw_yaml_text);

    // Record exact raw YAML bytes before connecting (must NEVER be mutated by Mihomo or Vectra)
    let raw_file = config_mgr
        .get_active_runtime_inputs()
        .unwrap()
        .raw_yaml_path;
    let raw_before = fs::read_to_string(&raw_file).unwrap();

    // 1. Real Mihomo start & verified Connected state
    let connected = core.connect().await.expect("connect with real Mihomo v1.19.36");
    assert_eq!(connected.status, ConnectionStatus::Connected);
    assert!(connected.core_running);
    assert!(connected.core_pid.is_some());
    assert_eq!(connected.mixed_port, Some(mixed_port));
    assert!(connected
        .core_version
        .as_deref()
        .unwrap_or("")
        .contains("v1.19"));

    // 2. Duplicate start protection
    let dup_err = core
        .process_manager()
        .start(
            &config_mgr.data_paths().runtime_dir.join("runtime.yaml"),
            None,
        )
        .await
        .expect_err("duplicate process start must be rejected");
    assert_eq!(dup_err.code, "CORE_ALREADY_RUNNING");

    // 3. Verify original YAML is byte-for-byte untouched & runtime.yaml preserved user dns/rules
    assert_eq!(fs::read_to_string(&raw_file).unwrap(), raw_before);
    let runtime_yaml_text =
        fs::read_to_string(config_mgr.data_paths().runtime_dir.join("runtime.yaml")).unwrap();
    assert!(runtime_yaml_text.contains("223.5.5.5"), "DNS must be preserved");
    assert!(
        runtime_yaml_text.contains("example.invalid"),
        "Rules must be preserved"
    );
    assert!(
        runtime_yaml_text.contains("127.0.0.1:"),
        "API must bind strictly to 127.0.0.1"
    );
    assert!(
        !runtime_yaml_text.contains("0.0.0.0:9090"),
        "Unsafe 0.0.0.0 controller must be replaced"
    );

    // 4. API Secret enforcement: wrong secret MUST get HTTP 401
    let ctrl_port = connected.controller_port.unwrap();
    let bad_client = MihomoApiClient::new(ctrl_port, "wrong-secret".to_string()).unwrap();
    let auth_err = bad_client
        .get_version()
        .await
        .expect_err("wrong API secret must fail with 401");
    assert_eq!(auth_err.code, "API_UNAUTHORIZED");

    // 5. Real proxy groups & nodes retrieval + real node switching + persistence
    let groups = core
        .get_live_proxy_groups()
        .await
        .expect("get live proxy groups");
    let proxy_group = groups
        .iter()
        .find(|g| g.name == "Proxy")
        .expect("Proxy group must exist");
    assert!(proxy_group.nodes.iter().any(|n| n.name == "DeadNodeA"));
    assert!(proxy_group.nodes.iter().any(|n| n.name == "DeadNodeB"));

    core.select_live_proxy("Proxy", "DeadNodeB")
        .await
        .expect("switch to DeadNodeB");
    let groups_after = core.get_live_proxy_groups().await.unwrap();
    assert_eq!(
        groups_after
            .iter()
            .find(|g| g.name == "Proxy")
            .unwrap()
            .selected,
        "DeadNodeB"
    );

    // Verify switching to Global mode syncs Mihomo's GLOBAL group to DeadNodeB (NOT stuck on DIRECT)
    core.set_live_mode("global")
        .await
        .expect("switch to global mode");
    let rt_doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(&runtime_yaml_text).unwrap();
    let api_secret = rt_doc["secret"].as_str().unwrap().to_string();
    let good_api = MihomoApiClient::new(ctrl_port, api_secret).unwrap();
    let global_proxy = good_api
        .get_single_proxy("GLOBAL")
        .await
        .expect("query GLOBAL group");
    assert_eq!(
        global_proxy.now.as_deref(),
        Some("DeadNodeB"),
        "GLOBAL group must sync with active selected node so Global mode actually routes through it"
    );
    core.set_live_mode("rule")
        .await
        .expect("restore rule mode");

    // Switch back to DIRECT for real loopback proxy forwarding & delay test
    core.select_live_proxy("Proxy", "DIRECT")
        .await
        .expect("switch to DIRECT");

    // 6. Real live delay test via Mihomo API (both reachable 204 endpoint and unreachable node)
    let delay_listener = AsyncTcpListener::bind("127.0.0.1:0").await.unwrap();
    let delay_port = delay_listener.local_addr().unwrap().port();
    let delay_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = delay_listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            });
        }
    });

    let ok_delay = core
        .test_live_node_delay(
            "DIRECT",
            Some(&format!("http://127.0.0.1:{delay_port}/generate_204")),
            3000,
        )
        .await
        .expect("live delay call should return");
    assert_eq!(ok_delay.status, "ok", "DIRECT to local 204 must succeed: {ok_delay:?}");
    assert!(ok_delay.delay_ms.is_some());

    let bad_delay = core
        .test_live_node_delay(
            "DeadNodeA",
            Some(&format!("http://127.0.0.1:{delay_port}/generate_204")),
            1500,
        )
        .await
        .expect("delay call on dead node should return structured result");
    assert_ne!(bad_delay.status, "ok", "Unreachable node must fail/timeout");
    assert!(bad_delay.delay_ms.is_none());
    delay_srv.abort();

    // 7. Real HTTP proxy forwarding through Mihomo mixed-port + live WebSocket traffic + live connections
    let payload_body = "V".repeat(196 * 1024); // 196 KB response to generate measurable traffic
    let target_listener = AsyncTcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_port = target_listener.local_addr().unwrap().port();
    let body_clone = payload_body.clone();
    let target_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = target_listener.accept().await else {
                break;
            };
            let body = body_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                if req_str.contains("/hold") {
                    // Hold connection open so we can inspect it in GET /connections and close it
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhello";
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    tokio::time::sleep(Duration::from_secs(10)).await;
                } else {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
        }
    });

    let proxied_client = Client::builder()
        .proxy(Proxy::http(format!("http://127.0.0.1:{mixed_port}")).unwrap())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    // Send real HTTP request through Mihomo mixed port
    let resp = proxied_client
        .get(format!("http://127.0.0.1:{target_port}/big"))
        .send()
        .await
        .expect("real HTTP request via Mihomo mixed-port must succeed");
    assert_eq!(resp.status().as_u16(), 200);
    let text = resp.text().await.unwrap();
    assert_eq!(text.len(), payload_body.len());

    // Open a held connection via proxy so GET /connections captures a live connection
    let hold_client = Client::builder()
        .proxy(Proxy::http(format!("http://127.0.0.1:{mixed_port}")).unwrap())
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let hold_task = tokio::spawn(async move {
        let _ = hold_client
            .get(format!("http://127.0.0.1:{target_port}/hold"))
            .send()
            .await;
    });

    tokio::time::sleep(Duration::from_millis(600)).await;
    let conns_snap = core
        .get_live_connections()
        .await
        .expect("get live connections");
    assert!(
        !conns_snap.connections.is_empty(),
        "Live connections list must show active proxied connection"
    );
    let first_conn_id = conns_snap.connections[0].id.clone();
    core.close_live_connection(&first_conn_id)
        .await
        .expect("close specific connection via Mihomo API");
    hold_task.abort();
    target_srv.abort();

    // Wait briefly for 1Hz WebSocket /traffic tick to report real session bytes
    tokio::time::sleep(Duration::from_millis(1400)).await;
    let traffic_events = sink.traffic.lock().unwrap().clone();
    assert!(
        traffic_events.iter().any(|t| t.ws_connected && t.session_down > 0),
        "WebSocket /traffic must emit real session download traffic > 0; got {:?}",
        traffic_events.last()
    );

    // 8. Switch mode live (rule -> global) & persist
    core.set_live_mode("global")
        .await
        .expect("live mode switch to global");
    assert_eq!(core.get_state().mode, "global");

    // Persist node selection DeadNodeA before disconnecting to test restart restoration
    core.select_live_proxy("Proxy", "DeadNodeA")
        .await
        .expect("select DeadNodeA before restart");

    // 9. Clean disconnect & verify Mihomo stopped + historical traffic persisted
    let disc = core.disconnect().await.expect("clean disconnect");
    assert_eq!(disc.status, ConnectionStatus::Disconnected);
    assert!(!core.process_manager().is_running().await);
    assert!(
        core.get_traffic_snapshot().history_down > 0,
        "Historical cumulative traffic must persist after disconnect"
    );

    // 10. Simulate full app restart (drop everything, reopen SQLite, reconnect)
    drop(core);
    drop(config_mgr);

    let (_config_mgr2, core2, _sink2) = create_stack(&tmp.path, false, pick_ephemeral_port());
    assert_eq!(core2.get_state().mode, "global");
    let reconnected = core2.connect().await.expect("reconnect after app restart");
    assert_eq!(reconnected.status, ConnectionStatus::Connected);

    // Verify persisted node selection ("DeadNodeA") was restored on Mihomo!
    let restored_groups = core2.get_live_proxy_groups().await.unwrap();
    assert_eq!(
        restored_groups
            .iter()
            .find(|g| g.name == "Proxy")
            .unwrap()
            .selected,
        "DeadNodeA"
    );
    // Verify profile id matches
    assert_eq!(reconnected.active_profile_id.as_deref(), Some(profile_id.as_str()));

    core2.disconnect().await.unwrap();
}

#[tokio::test]
async fn test_error_paths_missing_core_port_conflict_preflight_fail_and_unexpected_crash() {
    // A. Missing core binary -> clear CORE_NOT_INSTALLED error
    {
        let tmp = TempDir::new("missing-core");
        let port = pick_ephemeral_port();
        let (cfg, core, _) = create_stack(&tmp.path, false, port);
        import_yaml(&cfg, &tmp.path, &build_sample_yaml(pick_ephemeral_port()));
        let err = core.connect().await.expect_err("missing core must fail");
        assert_eq!(err.code, "CORE_NOT_INSTALLED");
        assert_eq!(core.get_state().status, ConnectionStatus::Error);
    }

    // B. Local proxy port conflict -> PORT_IN_USE + controller port conflict auto-fallback
    {
        let tmp = TempDir::new("port-conflict");
        let busy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let busy_port = busy_listener.local_addr().unwrap().port();
        let (cfg, core, _) = create_stack(&tmp.path, true, busy_port);
        import_yaml(&cfg, &tmp.path, &build_sample_yaml(pick_ephemeral_port()));

        let err = core.connect().await.expect_err("occupied mixed port must fail");
        assert_eq!(err.code, "PORT_IN_USE");

        // Controller port allocator skips busy port cleanly
        let free_ctrl = find_free_loopback_port(busy_port).unwrap();
        assert_ne!(free_ctrl, busy_port);
        drop(busy_listener);
    }

    // C. Mihomo `-t` preflight config failure
    {
        let tmp = TempDir::new("preflight-fail");
        let paths = DataPaths::from_root(&tmp.path).unwrap();
        copy_real_mihomo_into(&paths);
        let bad_yaml = paths.runtime_dir.join("bad.yaml");
        fs::write(
            &bad_yaml,
            "mixed-port: 7897\nproxies:\n  - name: Broken\n    type: unknown_protocol_xyz\n    server: 1.1.1.1\n    port: 443\n",
        )
        .unwrap();
        let err = RuntimeConfigBuilder::validate_with_mihomo(
            &paths.core_exe_path(),
            &paths.runtime_dir,
            &bad_yaml,
        )
        .expect_err("invalid protocol must fail mihomo -t preflight");
        assert_eq!(err.code, "CORE_CONFIG_PREFLIGHT_FAILED");
    }

    // D. Unexpected Mihomo crash detection -> transitions state to Error automatically
    {
        let tmp = TempDir::new("crash-detect");
        let port = pick_ephemeral_port();
        let (cfg, core, _) = create_stack(&tmp.path, true, port);
        import_yaml(&cfg, &tmp.path, &build_sample_yaml(pick_ephemeral_port()));

        let snap = core.connect().await.expect("connect before simulated crash");
        let pid = snap.core_pid.expect("pid must be present");

        // Externally kill the Mihomo child process
        let exe_path = cfg.data_paths().core_exe_path();
        #[cfg(target_os = "windows")]
        let killed = vectra_lib::platform::windows::process_guard::terminate_if_exact_exe(pid, &exe_path);
        assert!(killed, "simulated crash kill should succeed");

        // Wait up to 4s for watcher to detect unexpected exit and transition to Error
        let mut saw_error = false;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let st = core.get_state();
            if st.status == ConnectionStatus::Error && !st.core_running {
                saw_error = true;
                break;
            }
        }
        assert!(saw_error, "ProxyCore must detect unexpected Mihomo exit and enter Error state");
        let _ = core.disconnect().await;
    }
}
