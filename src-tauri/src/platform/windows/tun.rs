use crate::database::DataPaths;
use crate::platform::windows::sysproxy::active_windows_http_proxy_url;
use crate::proxy::installer::{compute_bytes_sha256, compute_file_sha256};
use crate::utils::error::{AppError, AppResult};
use reqwest::{Client, Proxy};
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::time::Duration;
use uuid::Uuid;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_BUFFER_OVERFLOW, HANDLE, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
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

const SW_SHOWNORMAL: i32 = 1;
const AF_UNSPEC: u32 = 0;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const NET_CLASS_CONNECTIONS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}";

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

#[derive(Debug, Clone)]
struct WindowsAdapterEntry {
    friendly_name: String,
    description: String,
    is_up: bool,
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
    if ret <= 32 {
        return Err(AppError::new(
            "UAC_ELEVATION_CANCELLED",
            "管理员提权请求被取消或未获系统授权，无法开启 TUN 模式",
        ));
    }
    Ok(())
}

/// Enumerates Windows network adapters directly via Win32 `GetAdaptersAddresses` (`iphlpapi.dll`).
/// Fast (<1ms), locale-independent, zero shell subprocesses, and accurately detects Layer-3
/// Wintun virtual adapters (which legacy `netsh interface show interface` omits).
fn list_windows_adapters() -> Vec<WindowsAdapterEntry> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 32 * 1024;
    let mut buf: Vec<u64> = vec![0u64; (buf_len as usize).div_ceil(8)];

    let mut ret = unsafe {
        GetAdaptersAddresses(
            AF_UNSPEC,
            flags,
            ptr::null(),
            buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
            &mut buf_len,
        )
    };

    if ret == ERROR_BUFFER_OVERFLOW {
        buf.resize((buf_len as usize).div_ceil(8), 0);
        ret = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC,
                flags,
                ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut buf_len,
            )
        };
    }

    if ret != NO_ERROR {
        return Vec::new();
    }

    let mut adapters = Vec::new();
    let mut curr = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !curr.is_null() {
        let entry = unsafe { &*curr };
        let friendly_name = wide_ptr_to_string(entry.FriendlyName);
        let description = wide_ptr_to_string(entry.Description);
        let is_up = entry.OperStatus == IfOperStatusUp;
        if !friendly_name.is_empty() {
            adapters.push(WindowsAdapterEntry {
                friendly_name,
                description,
                is_up,
            });
        }
        curr = entry.Next;
    }

    adapters
}

fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 1024 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        OsString::from_wide(slice).to_string_lossy().into_owned()
    }
}

/// Scans active Windows network adapters for known competing VPN/TUN interfaces
/// (excluding Vectra's own `Vectra` adapter).
pub fn detect_conflicting_vpn_adapters() -> Vec<String> {
    let conflict_keywords = [
        "wireguard",
        "openvpn",
        "wintun",
        "clash",
        "mihomo",
        "meta tunnel",
        "sing-tun",
        "singbox",
        "tailscale",
        "zerotier",
        "tap-windows",
        "utun",
        "v2ray",
    ];

    list_windows_adapters()
        .into_iter()
        .filter(|a| {
            if !a.is_up {
                return false;
            }
            if a.friendly_name.eq_ignore_ascii_case(VECTRA_TUN_DEVICE_NAME) {
                return false;
            }
            let name_lower = a.friendly_name.to_ascii_lowercase();
            let desc_lower = a.description.to_ascii_lowercase();
            conflict_keywords
                .iter()
                .any(|kw| name_lower.contains(kw) || desc_lower.contains(kw))
        })
        .map(|a| a.friendly_name)
        .collect()
}

/// Verifies that Windows actually created an active (`Up`) `Vectra` Wintun virtual adapter.
pub fn verify_vectra_tun_adapter_exists() -> bool {
    list_windows_adapters()
        .iter()
        .any(|a| a.is_up && a.friendly_name.eq_ignore_ascii_case(VECTRA_TUN_DEVICE_NAME))
}

/// Safely removes stale phantom `SWD\WINTUN\{...}` PnP device nodes that belong STRICTLY to
/// Vectra's own `Vectra` adapter when it is NOT actively up.
///
/// On Windows 10, Wintun 0.14.1 can leave a `CM_PROB_PHANTOM` devnode for a deterministic GUID
/// after teardown, causing the next `WintunCreateAdapter("Vectra")` call to fail with
/// `CM_PROB_FAILED_ADD`. Removing only Vectra's non-active phantom devnode via `pnputil` heals
/// repeated TUN enable/disable cycles cleanly without touching any other network or VPN adapter.
pub fn cleanup_stale_vectra_tun_phantom() -> usize {
    if !is_elevated_admin() || verify_vectra_tun_adapter_exists() {
        return 0;
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(class_key) = hklm.open_subkey(NET_CLASS_CONNECTIONS_KEY) else {
        return 0;
    };

    let mut targets = Vec::new();
    for sub_name in class_key.enum_keys().flatten() {
        let Ok(guid_key) = class_key.open_subkey(&sub_name) else {
            continue;
        };
        let Ok(conn_key) = guid_key.open_subkey("Connection") else {
            continue;
        };
        let name: String = conn_key.get_value("Name").unwrap_or_default();
        let pnp_id: String = conn_key.get_value("PnPInstanceId").unwrap_or_default();
        if name.eq_ignore_ascii_case(VECTRA_TUN_DEVICE_NAME)
            && pnp_id.to_ascii_uppercase().starts_with("SWD\\WINTUN\\")
        {
            targets.push(pnp_id);
        }
    }

    let mut removed = 0usize;
    for instance_id in targets {
        let ok = Command::new("pnputil.exe")
            .args(["/remove-device", &instance_id])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            removed += 1;
        }
    }
    removed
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
