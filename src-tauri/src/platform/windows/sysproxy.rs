use crate::database::runtime_state_repo::SystemProxySnapshot;
use crate::utils::error::{AppError, AppResult};
use std::ptr;
use windows_sys::Win32::Networking::WinInet::{
    InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

pub const DEFAULT_INTERNET_SETTINGS_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

pub const DEFAULT_PROXY_OVERRIDE: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;*.local;<local>";

/// Low-level Windows HKCU Internet Settings proxy reader/writer with WinINet refresh broadcast.
/// Parameterized by `subkey` so automated tests run safely on an isolated registry key while
/// production code operates on `DEFAULT_INTERNET_SETTINGS_SUBKEY`.
#[derive(Debug, Clone)]
pub struct WindowsRegistryProxy {
    subkey: String,
    broadcast_wininet: bool,
}

impl Default for WindowsRegistryProxy {
    fn default() -> Self {
        Self {
            subkey: DEFAULT_INTERNET_SETTINGS_SUBKEY.to_string(),
            broadcast_wininet: true,
        }
    }
}

impl WindowsRegistryProxy {
    pub fn with_test_subkey(subkey: impl Into<String>) -> Self {
        Self {
            subkey: subkey.into(),
            broadcast_wininet: false,
        }
    }

    pub fn read_snapshot(&self) -> AppResult<SystemProxySnapshot> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = match hkcu.open_subkey_with_flags(&self.subkey, KEY_READ) {
            Ok(k) => k,
            Err(_) => {
                return Ok(SystemProxySnapshot {
                    proxy_enable: false,
                    proxy_server: None,
                    proxy_override: None,
                    auto_config_url: None,
                });
            }
        };

        let proxy_enable: u32 = key.get_value("ProxyEnable").unwrap_or(0);
        let proxy_server = read_opt_string(&key, "ProxyServer");
        let proxy_override = read_opt_string(&key, "ProxyOverride");
        let auto_config_url = read_opt_string(&key, "AutoConfigURL");

        Ok(SystemProxySnapshot {
            proxy_enable: proxy_enable != 0,
            proxy_server,
            proxy_override,
            auto_config_url,
        })
    }

    /// Writes a full `SystemProxySnapshot` cleanly (removing values that were originally absent)
    /// and notifies WinINet so browsers/apps pick up the change immediately.
    pub fn write_snapshot(&self, snap: &SystemProxySnapshot) -> AppResult<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu.create_subkey_with_flags(&self.subkey, KEY_WRITE).map_err(|e| {
            AppError::with_detail(
                "SYSPROXY_REG_OPEN_FAILED",
                "无法写入 Windows 系统代理注册表项",
                e.to_string(),
            )
        })?;

        let enable_val: u32 = if snap.proxy_enable { 1 } else { 0 };
        key.set_value("ProxyEnable", &enable_val).map_err(|e| {
            AppError::with_detail("SYSPROXY_REG_WRITE_FAILED", "设置 ProxyEnable 失败", e.to_string())
        })?;

        write_or_delete_string(&key, "ProxyServer", snap.proxy_server.as_deref())?;
        write_or_delete_string(&key, "ProxyOverride", snap.proxy_override.as_deref())?;
        write_or_delete_string(&key, "AutoConfigURL", snap.auto_config_url.as_deref())?;

        if self.broadcast_wininet {
            refresh_wininet_settings();
        }
        Ok(())
    }

    /// Applies Vectra's local loopback HTTP/SOCKS proxy while preserving any existing `AutoConfigURL`?
    /// Note: When enabling explicit HTTP proxy on Windows, we keep `AutoConfigURL` untouched if absent
    /// (and always preserve its original value in the backup snapshot for exact restoration!).
    pub fn apply_vectra_proxy(&self, server_addr: &str) -> AppResult<()> {
        let existing = self.read_snapshot()?;
        let next = SystemProxySnapshot {
            proxy_enable: true,
            proxy_server: Some(server_addr.to_string()),
            proxy_override: Some(DEFAULT_PROXY_OVERRIDE.to_string()),
            auto_config_url: existing.auto_config_url,
        };
        self.write_snapshot(&next)
    }
}

/// Returns the currently active Windows system HTTP proxy URL (e.g., `http://127.0.0.1:7890`)
/// so `reqwest` downloads (official Mihomo / Wintun / overseas subscriptions) seamlessly
/// respect Windows Internet Settings when environment variables are not set.
pub fn active_windows_http_proxy_url() -> Option<String> {
    let snap = WindowsRegistryProxy::default().read_snapshot().ok()?;
    if !snap.proxy_enable {
        return None;
    }
    let raw = snap.proxy_server?.trim().to_string();
    if raw.is_empty() {
        return None;
    }

    // Handle both simple "127.0.0.1:7890" and per-protocol "http=127.0.0.1:7890;https=127.0.0.1:7890"
    let chosen = if raw.contains('=') {
        raw.split(';')
            .find_map(|part| {
                let (k, v) = part.split_once('=')?;
                if k.eq_ignore_ascii_case("https") || k.eq_ignore_ascii_case("http") {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            })?
    } else {
        raw
    };

    if chosen.starts_with("http://") || chosen.starts_with("https://") || chosen.starts_with("socks")
    {
        Some(chosen)
    } else {
        Some(format!("http://{chosen}"))
    }
}

pub fn refresh_wininet_settings() {
    unsafe {
        InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, ptr::null_mut(), 0);
        InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_REFRESH, ptr::null_mut(), 0);
    }
}

fn read_opt_string(key: &RegKey, name: &str) -> Option<String> {
    match key.get_value::<String, _>(name) {
        Ok(val) if !val.is_empty() => Some(val),
        _ => None,
    }
}

fn write_or_delete_string(key: &RegKey, name: &str, value: Option<&str>) -> AppResult<()> {
    match value {
        Some(v) => key.set_value(name, &v).map_err(|e| {
            AppError::with_detail(
                "SYSPROXY_REG_WRITE_FAILED",
                format!("写入注册表项 {name} 失败"),
                e.to_string(),
            )
        }),
        None => {
            // Delete key if it exists; ignore NotFound
            let _ = key.delete_value(name);
            Ok(())
        }
    }
}
