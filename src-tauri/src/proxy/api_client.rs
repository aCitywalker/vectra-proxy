use crate::utils::error::{AppError, AppResult};
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

const DEFAULT_DELAY_TEST_URL: &str = "https://www.gstatic.com/generate_204";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoVersion {
    #[serde(default)]
    pub meta: bool,
    pub version: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MihomoTunConfig {
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub device: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MihomoRunningConfig {
    #[serde(rename = "mixed-port", default)]
    pub mixed_port: u16,
    #[serde(default)]
    pub port: u16,
    #[serde(rename = "socks-port", default)]
    pub socks_port: u16,
    #[serde(rename = "allow-lan", default)]
    pub allow_lan: bool,
    #[serde(rename = "bind-address", default)]
    pub bind_address: String,
    #[serde(default)]
    pub mode: String,
    #[serde(rename = "log-level", default)]
    pub log_level: String,
    #[serde(default)]
    pub tun: Option<MihomoTunConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoProxiesEnvelope {
    pub proxies: HashMap<String, MihomoProxyItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoProxyItem {
    pub name: String,
    #[serde(rename = "type")]
    pub proxy_type: String,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub all: Option<Vec<String>>,
    #[serde(default)]
    pub alive: Option<bool>,
    #[serde(default)]
    pub hidden: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayTestResult {
    pub node_name: String,
    pub status: String, // "ok" | "timeout" | "error"
    pub delay_ms: Option<u32>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawDelayResponse {
    delay: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoTrafficTick {
    pub up: u64,
    pub down: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoConnectionsEnvelope {
    #[serde(rename = "downloadTotal", default)]
    pub download_total: u64,
    #[serde(rename = "uploadTotal", default)]
    pub upload_total: u64,
    #[serde(default)]
    pub connections: Option<Vec<MihomoRawConnection>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoRawConnection {
    pub id: String,
    pub metadata: MihomoConnectionMetadata,
    #[serde(default)]
    pub upload: u64,
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub chains: Vec<String>,
    #[serde(default)]
    pub rule: String,
    #[serde(rename = "rulePayload", default)]
    pub rule_payload: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoConnectionMetadata {
    #[serde(default)]
    pub network: String,
    #[serde(default)]
    pub host: String,
    #[serde(rename = "destinationIP", default)]
    pub destination_ip: String,
    #[serde(rename = "destinationPort", default)]
    pub destination_port: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MihomoRulesEnvelope {
    #[serde(default)]
    pub rules: Vec<MihomoRawRule>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MihomoRawRule {
    #[serde(rename = "type", default)]
    pub rule_type: String,
    #[serde(default)]
    pub payload: String,
    #[serde(default)]
    pub proxy: String,
}

/// Strictly loopback-only (`127.0.0.1`) HTTP & WebSocket client for Mihomo's external controller.
/// Uses `.no_proxy()` so local loopback API traffic is never misrouted through system proxies.
/// Bearer secret is kept strictly inside Rust and never exposed to Vue or ordinary logs.
#[derive(Clone)]
pub struct MihomoApiClient {
    base_http: String,
    base_ws: String,
    secret: String,
    http: Client,
}

impl MihomoApiClient {
    pub fn new(controller_port: u16, secret: String) -> AppResult<Self> {
        let mut headers = HeaderMap::new();
        let auth_val = HeaderValue::from_str(&format!("Bearer {secret}")).map_err(|_| {
            AppError::new("API_SECRET_INVALID", "本地控制密钥格式无效")
        })?;
        headers.insert(AUTHORIZATION, auth_val);

        let http = Client::builder()
            .no_proxy()
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(6))
            .build()
            .map_err(|e| {
                AppError::with_detail("API_CLIENT_INIT_FAILED", "初始化内核 API 客户端失败", e.to_string())
            })?;

        Ok(Self {
            base_http: format!("http://127.0.0.1:{controller_port}"),
            base_ws: format!("ws://127.0.0.1:{controller_port}"),
            secret,
            http,
        })
    }

    pub async fn get_version(&self) -> AppResult<MihomoVersion> {
        let resp = self
            .http
            .get(format!("{}/version", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_UNREACHABLE", "无法连接代理内核控制接口", e))?;
        self.check_status(&resp)?;
        resp.json::<MihomoVersion>().await.map_err(|e| {
            AppError::with_detail("API_PARSE_FAILED", "解析内核版本响应失败", e.to_string())
        })
    }

    pub async fn get_configs(&self) -> AppResult<MihomoRunningConfig> {
        let resp = self
            .http
            .get(format!("{}/configs", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_CONFIGS_FAILED", "获取内核运行配置失败", e))?;
        self.check_status(&resp)?;
        resp.json::<MihomoRunningConfig>().await.map_err(|e| {
            AppError::with_detail("API_PARSE_FAILED", "解析内核配置响应失败", e.to_string())
        })
    }

    pub async fn patch_mode(&self, mode: &str) -> AppResult<()> {
        let body = serde_json::json!({ "mode": mode });
        let resp = self
            .http
            .patch(format!("{}/configs", self.base_http))
            .json(&body)
            .send()
            .await
            .map_err(|e| self.map_api_err("API_PATCH_MODE_FAILED", "切换内核代理模式失败", e))?;
        self.check_status(&resp)?;
        Ok(())
    }

    pub async fn patch_tun_enabled(&self, enabled: bool) -> AppResult<()> {
        let body = serde_json::json!({ "tun": { "enable": enabled } });
        let resp = self
            .http
            .patch(format!("{}/configs", self.base_http))
            .json(&body)
            .send()
            .await
            .map_err(|e| self.map_api_err("API_PATCH_TUN_FAILED", "更新内核 TUN 开关失败", e))?;
        self.check_status(&resp)?;
        Ok(())
    }

    pub async fn get_proxies(&self) -> AppResult<MihomoProxiesEnvelope> {
        let resp = self
            .http
            .get(format!("{}/proxies", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_PROXIES_FAILED", "获取代理节点列表失败", e))?;
        self.check_status(&resp)?;
        resp.json::<MihomoProxiesEnvelope>().await.map_err(|e| {
            AppError::with_detail("API_PARSE_FAILED", "解析代理节点数据失败", e.to_string())
        })
    }

    pub async fn get_single_proxy(&self, name: &str) -> AppResult<MihomoProxyItem> {
        let encoded = urlencoding::encode(name);
        let resp = self
            .http
            .get(format!("{}/proxies/{encoded}", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_PROXY_GET_FAILED", "查询指定代理组状态失败", e))?;
        self.check_status(&resp)?;
        resp.json::<MihomoProxyItem>().await.map_err(|e| {
            AppError::with_detail("API_PARSE_FAILED", "解析代理组详情失败", e.to_string())
        })
    }

    /// Switches the active node of a Selector proxy group and verifies the change via API.
    pub async fn select_proxy(&self, group_name: &str, node_name: &str) -> AppResult<()> {
        let encoded = urlencoding::encode(group_name);
        let resp = self
            .http
            .put(format!("{}/proxies/{encoded}", self.base_http))
            .json(&serde_json::json!({ "name": node_name }))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_SELECT_FAILED", "切换代理节点请求失败", e))?;
        self.check_status(&resp)?;

        // Verify the selector group actually applied the new node
        let verified = self.get_single_proxy(group_name).await?;
        if verified.now.as_deref() != Some(node_name) {
            return Err(AppError::new(
                "API_SELECT_VERIFY_FAILED",
                format!(
                    "内核未确认切换到节点「{node_name}」（当前仍为 {:?}）",
                    verified.now
                ),
            ));
        }
        Ok(())
    }

    /// Performs a real live delay test via Mihomo `/proxies/{name}/delay`.
    /// Never fakes results or substitutes stale history values.
    pub async fn test_delay(
        &self,
        node_name: &str,
        test_url: Option<&str>,
        timeout_ms: u32,
    ) -> DelayTestResult {
        let encoded_name = urlencoding::encode(node_name);
        let target_url = test_url.unwrap_or(DEFAULT_DELAY_TEST_URL);
        let encoded_url = urlencoding::encode(target_url);
        let req_url = format!(
            "{}/proxies/{encoded_name}/delay?url={encoded_url}&timeout={timeout_ms}",
            self.base_http
        );

        let http_timeout = Duration::from_millis(timeout_ms as u64 + 1500);
        let resp = match self.http.get(&req_url).timeout(http_timeout).send().await {
            Ok(r) => r,
            Err(e) => {
                let status = if e.is_timeout() { "timeout" } else { "error" };
                return DelayTestResult {
                    node_name: node_name.to_string(),
                    status: status.to_string(),
                    delay_ms: None,
                    message: Some(if e.is_timeout() {
                        "测速请求超时".to_string()
                    } else {
                        "无法连接内核执行测速".to_string()
                    }),
                };
            }
        };

        let code = resp.status();
        if code.is_success() {
            match resp.json::<RawDelayResponse>().await {
                Ok(parsed) => DelayTestResult {
                    node_name: node_name.to_string(),
                    status: "ok".to_string(),
                    delay_ms: Some(parsed.delay),
                    message: None,
                },
                Err(_) => DelayTestResult {
                    node_name: node_name.to_string(),
                    status: "error".to_string(),
                    delay_ms: None,
                    message: Some("解析延迟响应失败".to_string()),
                },
            }
        } else {
            let body_text = resp.text().await.unwrap_or_default();
            let lower = body_text.to_ascii_lowercase();
            let is_timeout = code.as_u16() == 408
                || code.as_u16() == 504
                || lower.contains("timeout")
                || lower.contains("deadline exceeded");
            DelayTestResult {
                node_name: node_name.to_string(),
                status: if is_timeout { "timeout" } else { "error" }.to_string(),
                delay_ms: None,
                message: Some(if is_timeout {
                    "节点连接超时".to_string()
                } else {
                    format!("节点不可达 (HTTP {})", code.as_u16())
                }),
            }
        }
    }

    pub async fn get_connections(&self) -> AppResult<MihomoConnectionsEnvelope> {
        let resp = self
            .http
            .get(format!("{}/connections", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_CONNECTIONS_FAILED", "获取活跃连接列表失败", e))?;
        self.check_status(&resp)?;
        resp.json::<MihomoConnectionsEnvelope>().await.map_err(|e| {
            AppError::with_detail("API_PARSE_FAILED", "解析活跃连接列表失败", e.to_string())
        })
    }

    pub async fn close_connection(&self, conn_id: &str) -> AppResult<()> {
        let encoded = urlencoding::encode(conn_id);
        let resp = self
            .http
            .delete(format!("{}/connections/{encoded}", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_CLOSE_CONN_FAILED", "关闭指定连接失败", e))?;
        self.check_status(&resp)?;
        Ok(())
    }

    pub async fn close_all_connections(&self) -> AppResult<()> {
        let resp = self
            .http
            .delete(format!("{}/connections", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_CLOSE_ALL_FAILED", "关闭全部连接失败", e))?;
        self.check_status(&resp)?;
        Ok(())
    }

    pub async fn get_rules(&self) -> AppResult<MihomoRulesEnvelope> {
        let resp = self
            .http
            .get(format!("{}/rules", self.base_http))
            .send()
            .await
            .map_err(|e| self.map_api_err("API_RULES_FAILED", "获取内核规则列表失败", e))?;
        self.check_status(&resp)?;
        resp.json::<MihomoRulesEnvelope>().await.map_err(|e| {
            AppError::with_detail("API_PARSE_FAILED", "解析规则列表失败", e.to_string())
        })
    }

    /// Connects to Mihomo's WebSocket `/traffic` stream and invokes `on_tick` for each ~1Hz frame.
    /// Returns when the WebSocket disconnects or `cancel_rx` signals shutdown.
    pub async fn stream_traffic_once<F>(
        &self,
        mut cancel_rx: tokio::sync::watch::Receiver<bool>,
        mut on_tick: F,
    ) -> Result<(), String>
    where
        F: FnMut(MihomoTrafficTick),
    {
        let ws_url = format!("{}/traffic", self.base_ws);
        let mut req = ws_url
            .into_client_request()
            .map_err(|e| format!("Invalid WS request: {e}"))?;
        let auth = HeaderValue::from_str(&format!("Bearer {}", self.secret))
            .map_err(|_| "Invalid auth header".to_string())?;
        req.headers_mut().insert(AUTHORIZATION, auth);

        let (mut ws_stream, _) = tokio::time::timeout(
            Duration::from_secs(4),
            tokio_tungstenite::connect_async(req),
        )
        .await
        .map_err(|_| "WebSocket connect timed out".to_string())?
        .map_err(|e| format!("WebSocket connect error: {e}"))?;

        loop {
            tokio::select! {
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        let _ = ws_stream.close(None).await;
                        return Ok(());
                    }
                }
                maybe_msg = ws_stream.next() => {
                    match maybe_msg {
                        Some(Ok(Message::Text(text))) => {
                            if let Ok(tick) = serde_json::from_str::<MihomoTrafficTick>(&text) {
                                on_tick(tick);
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            return Err("WebSocket closed by core".to_string());
                        }
                        Some(Err(e)) => {
                            return Err(format!("WebSocket read error: {e}"));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn check_status(&self, resp: &reqwest::Response) -> AppResult<()> {
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        if status.as_u16() == 401 {
            return Err(AppError::new(
                "API_UNAUTHORIZED",
                "内核控制接口鉴权失败（API 密钥不匹配）",
            ));
        }
        Err(AppError::new(
            "API_HTTP_ERROR",
            format!("内核控制接口返回错误状态 (HTTP {})", status.as_u16()),
        ))
    }

    fn map_api_err(&self, code: &str, msg: &str, err: reqwest::Error) -> AppError {
        if err.is_timeout() {
            AppError::with_detail("API_TIMEOUT", "内核控制接口请求超时", err.to_string())
        } else {
            AppError::with_detail(code, msg, err.to_string())
        }
    }
}
