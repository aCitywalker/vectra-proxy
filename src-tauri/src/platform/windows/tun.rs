use crate::database::DataPaths;
use crate::platform::windows::sysproxy::active_windows_http_proxy_url;
use crate::proxy::installer::{compute_bytes_sha256, compute_file_sha256};
use crate::utils::error::{AppError, AppResult};
use reqwest::{Client, Proxy};
use serde::Serialize;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::time::Duration;
use uuid::Uuid;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SW_SHOWNORMAL: i32 = 1;

/// Official WireGuard Wintun 0.14.1 signed Windows driver DLL.
pub const WINTUN_VERSION: &str = "0.14.1";
pub const WINTUN_DOWNLOAD_URL: &str = "https://www.wintun.net/builds/wintun-0.14.1.zip";
pub const WINTUN_ZIP_SHA256: &str =
    "07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51";
pub const VECTRA_TUN_DEVICE_NAME: &str = "Vectra";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunEnvironmentInfo {
    pub is_admin: bool,
    pub wintun_installed: bool,
    pub wintun_path: String,
    pub wintun_sha256: Option<String>,
    pub wintun_version: &'static str,
    pub device_name: &'static str,
    pub adapter_active: bool,
    pub conflicting_adapters: Vec<String>,
}

pub fn wintun_core_path(paths: &DataPaths) -> PathBuf {
    paths.core_dir.join("wintun.dll")
}

pub fn wintun_runtime_path(paths: &DataPaths) -> PathBuf {
    paths.runtime_dir.join("wintun.dll")
}

/// Checks whether the current Vectra process holds elevated Windows Administrator privileges.
pub fn is_elevated_admin() -> bool {
    let mut token: HANDLE = ptr::null_mut();
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if opened == 0 || token.is_null() {
        return false;
    }

    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut returned_len = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned_len,
        )
    };
    unsafe { CloseHandle(token) };
    ok != 0 && elevation.TokenIsElevated != 0
}

/// Requests UAC elevation by launching a fresh elevated instance of Vectra via `ShellExecuteW("runas")`.
pub fn relaunch_as_admin() -> AppResult<()> {
    let exe = std::env::current_exe().map_err(|e| {
        AppError::with_detail("RELAUNCH_EXE_PATH_FAILED", "无法获取当前程序路径", e.to_string())
    })?;
    let verb = to_wide("runas");
    let file = to_wide(exe.as_os_str());
    let params = to_wide("--elevated");

    let ret = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns > 32 on success
    if ret <= 32 {
        return Err(AppError::new(
            "UAC_ELEVATION_CANCELLED",
            "管理员提权请求被取消或未获系统授权，无法开启 TUN 模式",
        ));
    }
    Ok(())
}

/// Scans active Windows network interfaces for known competing VPN/TUN adapters
/// (excluding Vectra's own `Vectra` adapter).
pub fn detect_conflicting_vpn_adapters() -> Vec<String> {
    let names = list_connected_interface_names();
    let conflict_keywords = [
        "wireguard",
        "openvpn",
        "wintun",
        "clash",
        "mihomo",
        "meta",
        "sing-tun",
        "singbox",
        "tailscale",
        "zerotier",
        "tap-windows",
        "utun",
        "v2ray",
    ];

    names
        .into_iter()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            if lower == VECTRA_TUN_DEVICE_NAME.to_ascii_lowercase() {
                return false;
            }
            conflict_keywords.iter().any(|kw| lower.contains(kw))
        })
        .collect()
}

/// Verifies that Windows actually has an active/connected `Vectra` TUN interface.
pub fn verify_vectra_tun_adapter_exists() -> bool {
    list_connected_interface_names()
        .iter()
        .any(|name| name.eq_ignore_ascii_case(VECTRA_TUN_DEVICE_NAME))
}

fn list_connected_interface_names() -> Vec<String> {
    let mut cmd = Command::new("netsh");
    cmd.args(["interface", "show", "interface"])
        .creation_flags(CREATE_NO_WINDOW);

    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    // Parse lines from `netsh interface show interface` (works across Chinese & English Windows locales)
    let text = String::from_utf8_lossy(&output.stdout);
    let mut result = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.starts_with("Admin")
            || trimmed.starts_with("管理状态")
        {
            continue;
        }
        // Only treat connected/active interfaces as active adapters
        let is_connected = trimmed.contains("Connected") || trimmed.contains("已连接");
        if !is_connected {
            continue;
        }
        // Columns are separated by 2+ spaces: AdminState  State  Type  InterfaceName
        let cols: Vec<&str> = split_by_multi_space(trimmed);
        if cols.len() >= 4 {
            result.push(cols[3..].join(" "));
        }
    }
    result
}

fn split_by_multi_space(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        while i < bytes.len() {
            if bytes[i] == b' ' && i + 1 < bytes.len() && bytes[i + 1] == b' ' {
                break;
            }
            i += 1;
        }
        parts.push(line[start..i].trim());
    }
    parts
}

pub fn inspect_tun_environment(paths: &DataPaths) -> TunEnvironmentInfo {
    let dll = wintun_core_path(paths);
    let installed = dll.exists() && dll.is_file();
    let sha = if installed {
        compute_file_sha256(&dll).ok()
    } else {
        None
    };

    TunEnvironmentInfo {
        is_admin: is_elevated_admin(),
        wintun_installed: installed,
        wintun_path: dll.to_string_lossy().to_string(),
        wintun_sha256: sha,
        wintun_version: WINTUN_VERSION,
        device_name: VECTRA_TUN_DEVICE_NAME,
        adapter_active: verify_vectra_tun_adapter_exists(),
        conflicting_adapters: detect_conflicting_vpn_adapters(),
    }
}

/// Ensures verified `wintun.dll` is present in `runtime_dir` so Mihomo loads it cleanly.
pub fn stage_wintun_for_runtime(paths: &DataPaths) -> AppResult<()> {
    let src = wintun_core_path(paths);
    if !src.exists() {
        return Err(AppError::new(
            "WINTUN_NOT_INSTALLED",
            "尚未安装 Wintun 驱动库 (wintun.dll)，请先在「设置 → 网络设置」中下载或导入 Wintun",
        ));
    }
    let dst = wintun_runtime_path(paths);
    fs::copy(&src, &dst).map_err(|e| {
        AppError::with_detail("WINTUN_STAGE_FAILED", "准备运行时 wintun.dll 失败", e.to_string())
    })?;
    Ok(())
}

/// Downloads official WireGuard `wintun-0.14.1.zip`, validates its exact SHA-256 checksum,
/// and extracts `wintun/bin/amd64/wintun.dll` into Vectra's `core/` directory.
pub async fn download_and_install_wintun(paths: &DataPaths) -> AppResult<TunEnvironmentInfo> {
    let mut builder = Client::builder()
        .use_rustls_tls()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .user_agent("Vectra/0.1");

    if let Some(sys_proxy) = active_windows_http_proxy_url() {
        if let Ok(p) = Proxy::all(&sys_proxy) {
            builder = builder.proxy(p);
        }
    }

    let client = builder.build().map_err(|e| {
        AppError::with_detail("HTTP_CLIENT_INIT_FAILED", "初始化 Wintun 下载客户端失败", e.to_string())
    })?;

    let resp = client.get(WINTUN_DOWNLOAD_URL).send().await.map_err(|e| {
        AppError::with_detail(
            "WINTUN_DOWNLOAD_FAILED",
            "下载官方 Wintun 驱动失败，请检查网络连接",
            e.to_string(),
        )
    })?;

    if !resp.status().is_success() {
        return Err(AppError::new(
            "WINTUN_DOWNLOAD_HTTP_ERROR",
            format!("下载 Wintun 返回 HTTP {}", resp.status().as_u16()),
        ));
    }

    let bytes = resp.bytes().await.map_err(|e| {
        AppError::with_detail("WINTUN_READ_FAILED", "读取 Wintun 安装包失败", e.to_string())
    })?;

    let actual_sha = compute_bytes_sha256(&bytes);
    if !actual_sha.eq_ignore_ascii_case(WINTUN_ZIP_SHA256) {
        return Err(AppError::with_detail(
            "WINTUN_SHA256_MISMATCH",
            "Wintun 官方压缩包 SHA-256 校验未通过，已中止安装",
            format!("expected={WINTUN_ZIP_SHA256}, actual={actual_sha}"),
        ));
    }

    let tmp_zip = paths.core_dir.join(format!("wintun-{}.zip", Uuid::new_v4()));
    fs::write(&tmp_zip, &bytes).map_err(|e| {
        AppError::with_detail("WINTUN_WRITE_FAILED", "保存 Wintun 临时文件失败", e.to_string())
    })?;

    let res = extract_wintun_amd64(&tmp_zip, &wintun_core_path(paths));
    let _ = fs::remove_file(&tmp_zip);
    res?;

    Ok(inspect_tun_environment(paths))
}

fn extract_wintun_amd64(zip_path: &Path, dest_dll: &Path) -> AppResult<()> {
    let file = File::open(zip_path).map_err(|e| {
        AppError::with_detail("WINTUN_ZIP_OPEN_FAILED", "打开 Wintun 压缩包失败", e.to_string())
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        AppError::with_detail("WINTUN_ZIP_INVALID", "Wintun 压缩包损坏", e.to_string())
    })?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| {
            AppError::with_detail("WINTUN_ZIP_READ_FAILED", "读取 Wintun 压缩包失败", e.to_string())
        })?;
        let lower = entry.name().to_ascii_lowercase();
        if lower.ends_with("bin/amd64/wintun.dll") {
            let mut out = File::create(dest_dll).map_err(|e| {
                AppError::with_detail("WINTUN_EXTRACT_FAILED", "写入 wintun.dll 失败", e.to_string())
            })?;
            std::io::copy(&mut entry, &mut out).map_err(|e| {
                AppError::with_detail("WINTUN_EXTRACT_FAILED", "解压 wintun.dll 失败", e.to_string())
            })?;
            return Ok(());
        }
    }

    Err(AppError::new(
        "WINTUN_AMD64_NOT_FOUND",
        "压缩包中未找到 amd64/wintun.dll",
    ))
}

fn to_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}
