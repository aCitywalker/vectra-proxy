use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;
use vectra_lib::config::downloader::SubscriptionDownloader;
use vectra_lib::config::manager::ConfigManager;
use vectra_lib::database::models::AppSettings;
use vectra_lib::database::{DataPaths, Database};
use vectra_lib::platform::create_default_secret_store;

const SAMPLE_CLASH_YAML_V1: &str = r#"
port: 7890
proxies:
  - name: "香港 01"
    type: vless
    server: hk1.example.com
    port: 443
    uuid: 11111111-1111-1111-1111-111111111111
  - name: "日本 01"
    type: trojan
    server: jp1.example.com
    port: 443
    password: secret-node-password
proxy-groups:
  - name: "节点选择"
    type: select
    proxies:
      - "香港 01"
      - "日本 01"
rules:
  - GEOIP,CN,DIRECT
  - MATCH,节点选择
"#;

const SAMPLE_CLASH_YAML_V2: &str = r#"
proxies:
  - name: "香港 01"
    type: vless
    server: hk1.example.com
    port: 443
  - name: "新加坡 01"
    type: hysteria2
    server: sg1.example.com
    port: 443
  - name: "美国 01"
    type: ss
    server: us1.example.com
    port: 8388
proxy-groups:
  - name: "节点选择"
    type: select
    proxies:
      - "香港 01"
      - "新加坡 01"
      - "美国 01"
"#;

struct TempTestDir {
    path: PathBuf,
}

impl TempTestDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vectra-test-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn build_manager(root: &PathBuf, downloader: SubscriptionDownloader) -> ConfigManager {
    let paths = DataPaths::from_root(root).expect("init DataPaths");
    let db = Arc::new(Database::open(&paths.db_path).expect("open SQLite db"));
    let secrets: Arc<dyn vectra_lib::platform::SecretStore> =
        Arc::from(create_default_secret_store());
    ConfigManager::new(db, paths, secrets, downloader)
}

/// Spawns a lightweight local loopback HTTP server returning controlled responses per request.
async fn spawn_mock_http_server(
    responses: Vec<(u16, String, Duration)>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback listener");
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let counter = Arc::new(AtomicUsize::new(0));
    let responses = Arc::new(responses);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let idx = counter.fetch_add(1, Ordering::SeqCst);
            let resps = Arc::clone(&responses);
            tokio::spawn(async move {
                let mut req_buf = [0u8; 2048];
                let _ = socket.read(&mut req_buf).await;
                let (status, body, delay) = resps
                    .get(idx)
                    .or_else(|| resps.last())
                    .cloned()
                    .unwrap_or((500, "missing".to_string(), Duration::ZERO));
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    _ => "Internal Server Error",
                };
                let http_resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: text/yaml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(http_resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (base_url, handle)
}

#[tokio::test]
async fn test_add_edit_update_delete_and_duplicate_remote_profile() {
    let tmp = TempTestDir::new("crud");
    let (base, server) = spawn_mock_http_server(vec![
        (200, SAMPLE_CLASH_YAML_V1.to_string(), Duration::ZERO),
        (200, SAMPLE_CLASH_YAML_V2.to_string(), Duration::ZERO),
    ])
    .await;

    let mgr = build_manager(&tmp.path, SubscriptionDownloader::default());
    let sub_url = format!("{base}/sub?token=SECRET_TOKEN_ALPHA");

    // 1. Add remote profile
    let added = mgr
        .add_remote_profile("主力订阅", &sub_url)
        .await
        .expect("add remote profile");
    assert_eq!(added.name, "主力订阅");
    assert_eq!(added.node_count, 2);
    assert!(added.is_active);
    assert_eq!(added.url_masked.as_deref(), Some(format!("{base}/sub?***").as_str()));
    assert!(!added.url_masked.as_deref().unwrap().contains("SECRET_TOKEN_ALPHA"));

    // 2. Duplicate subscription rejected
    let dup_err = mgr
        .add_remote_profile("重复订阅", &sub_url)
        .await
        .expect_err("duplicate URL should fail");
    assert_eq!(dup_err.code, "PROFILE_DUPLICATE");

    // 3. Edit name & URL
    let new_url = format!("{base}/sub2?token=SECRET_TOKEN_BETA");
    let edited = mgr
        .edit_profile(&added.id, "主力订阅（已改名）", Some(&new_url))
        .expect("edit profile");
    assert_eq!(edited.name, "主力订阅（已改名）");
    assert_eq!(
        edited.url_masked.as_deref(),
        Some(format!("{base}/sub2?***").as_str())
    );

    // 4. Update subscription (2 -> 3 nodes)
    let updated = mgr
        .update_profile(&added.id)
        .await
        .expect("update profile");
    assert_eq!(updated.node_count, 3);
    assert_eq!(updated.status, "success");

    // Save a proxy selection so we can also verify CASCADE delete
    mgr.save_proxy_selection(&added.id, "节点选择", "新加坡 01")
        .expect("save selection");
    assert_eq!(
        mgr.get_proxy_selections(&added.id).unwrap().get("节点选择").map(String::as_str),
        Some("新加坡 01")
    );

    // 5. Delete profile removes DB row, YAML file, and cascaded selections
    let yaml_path = mgr.data_paths().profile_yaml_path(&updated.file_name);
    assert!(yaml_path.exists());
    let remaining = mgr.delete_profile(&added.id).expect("delete profile");
    assert!(remaining.is_empty());
    assert!(!yaml_path.exists());
    assert!(mgr.get_proxy_selections(&added.id).unwrap().is_empty());

    server.abort();
}

#[tokio::test]
async fn test_failed_update_preserves_existing_yaml_and_node_count() {
    let tmp = TempTestDir::new("preserve");
    let (base, server) = spawn_mock_http_server(vec![
        (200, SAMPLE_CLASH_YAML_V1.to_string(), Duration::ZERO),
        (500, "<html>500 Bad Gateway</html>".to_string(), Duration::ZERO),
        (200, "proxies:\n  - name: [unclosed".to_string(), Duration::ZERO),
    ])
    .await;

    let mgr = build_manager(&tmp.path, SubscriptionDownloader::default());
    let sub_url = format!("{base}/sub?token=KEEP_OLD_ON_FAIL");

    let added = mgr
        .add_remote_profile("稳定订阅", &sub_url)
        .await
        .expect("initial add succeeds");
    let yaml_path = mgr.data_paths().profile_yaml_path(&added.file_name);
    let original_yaml = fs::read_to_string(&yaml_path).unwrap();
    assert_eq!(added.node_count, 2);

    // Failure 1: HTTP 500
    let err1 = mgr.update_profile(&added.id).await.expect_err("HTTP 500 must fail");
    assert_eq!(err1.code, "SUBSCRIPTION_HTTP_ERROR");

    // Failure 2: Invalid YAML
    let err2 = mgr.update_profile(&added.id).await.expect_err("invalid YAML must fail");
    assert_eq!(err2.code, "CONFIG_YAML_SYNTAX_ERROR");

    // Verify original YAML and node_count are 100% preserved
    assert_eq!(fs::read_to_string(&yaml_path).unwrap(), original_yaml);
    let list = mgr.list_profiles().unwrap();
    assert_eq!(list[0].node_count, 2);
    assert_eq!(list[0].status, "error");
    assert!(list[0].last_error.is_some());

    server.abort();
}

#[tokio::test]
async fn test_network_timeout_invalid_yaml_and_empty_subscription() {
    let tmp = TempTestDir::new("errors");
    let (base, server) = spawn_mock_http_server(vec![
        // 1. Slow response exceeding 300ms timeout
        (200, SAMPLE_CLASH_YAML_V1.to_string(), Duration::from_secs(2)),
        // 2. Empty body
        (200, "   ".to_string(), Duration::ZERO),
        // 3. Valid YAML but zero proxies & zero providers
        (200, "port: 7890\nproxies: []\n".to_string(), Duration::ZERO),
        // 4. HTML challenge page
        (200, "<!DOCTYPE html><html><body>Access Denied</body></html>".to_string(), Duration::ZERO),
    ])
    .await;

    let fast_timeout_downloader = SubscriptionDownloader::with_timeouts(
        Duration::from_millis(300),
        Duration::from_millis(300),
        Duration::from_millis(300),
    );
    let mgr = build_manager(&tmp.path, fast_timeout_downloader);

    let e_timeout = mgr
        .add_remote_profile("超时测试", &format!("{base}/slow?token=T1"))
        .await
        .expect_err("slow endpoint must time out");
    assert_eq!(e_timeout.code, "SUBSCRIPTION_TIMEOUT");

    let e_empty = mgr
        .add_remote_profile("空文件测试", &format!("{base}/empty?token=T2"))
        .await
        .expect_err("empty body must fail");
    assert_eq!(e_empty.code, "CONFIG_EMPTY");

    let e_no_nodes = mgr
        .add_remote_profile("空节点测试", &format!("{base}/nonodes?token=T3"))
        .await
        .expect_err("zero proxies must fail");
    assert_eq!(e_no_nodes.code, "CONFIG_NO_PROXIES");

    let e_html = mgr
        .add_remote_profile("网页响应测试", &format!("{base}/html?token=T4"))
        .await
        .expect_err("HTML response must fail");
    assert_eq!(e_html.code, "CONFIG_NOT_YAML");

    // Nothing should have been persisted
    assert!(mgr.list_profiles().unwrap().is_empty());

    server.abort();
}

#[tokio::test]
async fn test_restart_persistence_and_sensitive_data_protection() {
    let tmp = TempTestDir::new("restart");
    let (base, server) = spawn_mock_http_server(vec![
        (200, SAMPLE_CLASH_YAML_V1.to_string(), Duration::ZERO),
        (200, SAMPLE_CLASH_YAML_V2.to_string(), Duration::ZERO),
    ])
    .await;

    let secret_token = "ULTRA_PRIVATE_SUB_TOKEN_987654";
    let sub_url = format!("{base}/link?token={secret_token}");
    let profile_id: String;

    // --- Session 1: Add profile, save settings, save selection ---
    {
        let mgr = build_manager(&tmp.path, SubscriptionDownloader::default());
        let added = mgr
            .add_remote_profile("持久化测试订阅", &sub_url)
            .await
            .expect("add profile in session 1");
        profile_id = added.id.clone();

        let mut custom_settings = AppSettings::default();
        custom_settings.theme = "dark".to_string();
        custom_settings.mixed_port = 8897;
        custom_settings.proxy_mode = "global".to_string();
        mgr.update_settings(custom_settings).expect("save custom settings");

        mgr.save_proxy_selection(&profile_id, "节点选择", "日本 01")
            .expect("save selection");
    } // Drop ConfigManager + SQLite connection (simulating full app exit)

    // Verify raw SQLite file does NOT contain plaintext secret token
    let raw_db_bytes = fs::read(tmp.path.join("vectra.db")).expect("read raw sqlite file");
    let raw_db_str = String::from_utf8_lossy(&raw_db_bytes);
    assert!(
        !raw_db_str.contains(secret_token),
        "SQLite database must never contain plaintext subscription token"
    );

    // --- Session 2: Reopen database from disk (simulating app restart) ---
    {
        let mgr2 = build_manager(&tmp.path, SubscriptionDownloader::default());
        let profiles = mgr2.list_profiles().expect("list profiles after restart");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].id, profile_id);
        assert_eq!(profiles[0].name, "持久化测试订阅");
        assert!(profiles[0].is_active);

        // Verify DPAPI decryption still works after restart by performing a real update
        let updated = mgr2
            .update_profile(&profile_id)
            .await
            .expect("update after restart using DPAPI decrypted URL");
        assert_eq!(updated.node_count, 3);

        // Verify settings restored
        let restored_settings = mgr2.get_settings().expect("load settings after restart");
        assert_eq!(restored_settings.theme, "dark");
        assert_eq!(restored_settings.mixed_port, 8897);
        assert_eq!(restored_settings.proxy_mode, "global");

        // Verify selections restored
        let selections = mgr2
            .get_proxy_selections(&profile_id)
            .expect("load selections after restart");
        assert_eq!(selections.get("节点选择").map(String::as_str), Some("日本 01"));

        // Verify operation logs contain zero plaintext secret token
        let logs = mgr2.list_logs().expect("list logs");
        assert!(!logs.is_empty());
        for entry in &logs {
            assert!(
                !entry.message.contains(secret_token),
                "Logs must never leak subscription token: {}",
                entry.message
            );
        }

        // Verify Phase 3 stable runtime inputs handoff interface
        let runtime_inputs = mgr2
            .get_active_runtime_inputs()
            .expect("get active runtime inputs for Phase 3");
        assert_eq!(runtime_inputs.profile_id, profile_id);
        assert!(runtime_inputs.raw_yaml_path.exists());
        assert_ne!(runtime_inputs.raw_yaml_path, runtime_inputs.runtime_yaml_path);
    }

    server.abort();
}

#[test]
fn test_local_yaml_import_and_settings_export_import() {
    let tmp = TempTestDir::new("local-and-settings");
    let mgr = build_manager(&tmp.path, SubscriptionDownloader::default());

    // 1. Local YAML import
    let local_yaml = tmp.path.join("my-local-config.yaml");
    fs::write(&local_yaml, SAMPLE_CLASH_YAML_V1).unwrap();

    let imported = mgr
        .import_local_profile("", &local_yaml)
        .expect("import local yaml");
    assert_eq!(imported.name, "my-local-config");
    assert_eq!(imported.source_type, "local");
    assert_eq!(imported.node_count, 2);
    assert!(imported.is_active);

    // Preview parsed nodes (read-only metadata for Proxies / Phase 3)
    let preview = mgr
        .get_profile_nodes_preview(&imported.id)
        .expect("nodes preview");
    assert_eq!(preview.nodes.len(), 2);
    assert_eq!(preview.groups.len(), 1);

    // 2. Settings export -> reset -> import
    let mut custom = AppSettings::default();
    custom.theme = "light".to_string();
    custom.mixed_port = 9001;
    custom.auto_connect_on_start = true;
    mgr.update_settings(custom.clone()).expect("save settings");

    let export_path = tmp.path.join("vectra-backup.json");
    mgr.export_settings_to_file(&export_path)
        .expect("export settings");

    let reset = mgr.reset_settings().expect("reset settings");
    assert_eq!(reset.mixed_port, 7897);
    assert!(!reset.auto_connect_on_start);

    // Invalid import file must not corrupt current settings
    let broken_path = tmp.path.join("broken.json");
    fs::write(&broken_path, "{ not valid json").unwrap();
    let err = mgr
        .import_settings_from_file(&broken_path)
        .expect_err("broken import must fail");
    assert_eq!(err.code, "IMPORT_FORMAT_INVALID");
    assert_eq!(mgr.get_settings().unwrap().mixed_port, 7897);

    // Valid import restores exported settings
    let restored = mgr
        .import_settings_from_file(&export_path)
        .expect("import valid settings backup");
    assert_eq!(restored.mixed_port, 9001);
    assert_eq!(restored.theme, "light");
    assert!(restored.auto_connect_on_start);
}
