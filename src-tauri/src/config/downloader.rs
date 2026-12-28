use crate::utils::error::{AppError, AppResult};
use crate::utils::redact::mask_url;
use reqwest::{Client, Proxy};
use std::time::Duration;
use url::Url;

pub const MAX_SUBSCRIPTION_BYTES: usize = 20 * 1024 * 1024; // 20 MB upper guard

#[derive(Debug, Clone)]
pub struct SubscriptionDownloader {
    connect_timeout: Duration,
    read_timeout: Duration,
    total_timeout: Duration,
}

impl Default for SubscriptionDownloader {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(20),
            total_timeout: Duration::from_secs(30),
        }
    }
}

impl SubscriptionDownloader {
    pub fn with_timeouts(
        connect_timeout: Duration,
        read_timeout: Duration,
        total_timeout: Duration,
    ) -> Self {
        Self {
            connect_timeout,
            read_timeout,
            total_timeout,
        }
    }

    pub fn validate_subscription_url(raw_url: &str) -> AppResult<Url> {
        let parsed = Url::parse(raw_url.trim()).map_err(|_| {
            AppError::new(
                "SUBSCRIPTION_URL_INVALID",
                "订阅地址格式无效，请输入完整的 http:// 或 https:// 链接",
            )
        })?;

        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(AppError::new(
                "SUBSCRIPTION_URL_SCHEME_INVALID",
                "仅支持 http:// 或 https:// 协议的订阅链接",
            ));
        }

        Ok(parsed)
    }

    /// Downloads subscription content with strict HTTPS certificate validation,
    /// bounded connect/read/total timeouts, and response size limit.
    /// Automatically respects active Windows system proxy for non-loopback targets.
    pub async fn fetch(&self, raw_url: &str) -> AppResult<String> {
        let parsed = Self::validate_subscription_url(raw_url)?;
        let masked = mask_url(raw_url);
        let is_loopback = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "::1"));

        let mut builder = Client::builder()
            .use_rustls_tls()
            .connect_timeout(self.connect_timeout)
            .read_timeout(self.read_timeout)
            .timeout(self.total_timeout)
            .user_agent("ClashMeta/1.19 Vectra/0.1");

        if is_loopback {
            builder = builder.no_proxy();
        } else {
            #[cfg(target_os = "windows")]
            if let Some(sys_proxy) = crate::platform::windows::sysproxy::active_windows_http_proxy_url()
            {
                if let Ok(p) = Proxy::all(&sys_proxy) {
                    builder = builder.proxy(p);
                }
            }
        }

        let client = builder.build().map_err(|e| {
            AppError::with_detail("HTTP_CLIENT_INIT_FAILED", "初始化订阅下载客户端失败", e.to_string())
        })?;

        let mut resp = client.get(parsed).send().await.map_err(|e| {
            if e.is_timeout() {
                AppError::with_detail(
                    "SUBSCRIPTION_TIMEOUT",
                    "下载订阅超时，请检查网络连接或稍后重试",
                    format!("Request timed out for {masked}"),
                )
            } else if e.is_connect() {
                AppError::with_detail(
                    "SUBSCRIPTION_CONNECT_FAILED",
                    "无法连接到订阅服务器（可能是网络中断或 TLS 证书验证失败）",
                    format!("Connection failed for {masked}: {e}"),
                )
            } else {
                AppError::with_detail(
                    "SUBSCRIPTION_DOWNLOAD_FAILED",
                    "下载订阅失败，请检查网络或订阅链接",
                    format!("Request failed for {masked}: {e}"),
                )
            }
        })?;

        let status = resp.status();
        if !status.is_success() {
            return Err(AppError::with_detail(
                "SUBSCRIPTION_HTTP_ERROR",
                format!("订阅服务器返回异常状态码 ({})", status.as_u16()),
                format!("HTTP {status} from {masked}"),
            ));
        }

        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| {
            if e.is_timeout() {
                AppError::with_detail(
                    "SUBSCRIPTION_TIMEOUT",
                    "读取订阅内容超时，原配置已保持不变",
                    format!("Read timed out for {masked}"),
                )
            } else {
                AppError::with_detail(
                    "SUBSCRIPTION_READ_FAILED",
                    "读取订阅响应流中断，原配置已保持不变",
                    format!("Stream read failed for {masked}: {e}"),
                )
            }
        })? {
            if buf.len() + chunk.len() > MAX_SUBSCRIPTION_BYTES {
                return Err(AppError::new(
                    "SUBSCRIPTION_TOO_LARGE",
                    "订阅文件体积超过 20 MB 安全上限，已拒绝保存",
                ));
            }
            buf.extend_from_slice(&chunk);
        }

        String::from_utf8(buf).map_err(|_| {
            AppError::new(
                "SUBSCRIPTION_NOT_UTF8",
                "订阅内容不是有效的 UTF-8 文本格式（请确认提供了 Clash YAML 订阅链接）",
            )
        })
    }
}
