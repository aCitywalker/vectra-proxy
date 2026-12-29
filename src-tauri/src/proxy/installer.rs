use crate::database::runtime_state_repo::{
    clear_core_fingerprint, load_core_fingerprint, save_core_fingerprint, CoreFingerprintCache,
};
use crate::database::{DataPaths, Database};
use crate::utils::error::{AppError, AppResult};
use reqwest::{Client, Proxy};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};
use uuid::Uuid;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Pinned official MetaCubeX/mihomo Windows x64 compatible stable release.
pub const RECOMMENDED_CORE_VERSION: &str = "v1.19.36";
pub const RECOMMENDED_ASSET_NAME: &str = "mihomo-windows-amd64-compatible-v1.19.36.zip";
pub const OFFICIAL_DOWNLOAD_URL: &str =
    "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.36/mihomo-windows-amd64-compatible-v1.19.36.zip";
pub const OFFICIAL_ZIP_SHA256: &str =
    "db4f54de11ebc2e8dcfeb1fe5bee722a4cdcafe66c5f79fc652a55ad98911609";
pub const OFFICIAL_EXE_SHA256: &str =
    "b52a72e207ada0074425e75e7bdf8c0cfdf30d5db507a6d9bc52acd7efa1a74b";
pub const OFFICIAL_SOURCE_URL: &str =
    "https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.36";

const MAX_CORE_DOWNLOAD_BYTES: usize = 80 * 1024 * 1024; // 80 MB guard

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInstallInfo {
    pub installed: bool,
    pub integrity_verified: bool,
    pub source: &'static str, // "bundled" | "user" | "missing"
    pub integrity_error: Option<String>,
    pub version: Option<String>,
    pub raw_version_output: Option<String>,
    pub exe_path: String,
    pub sha256: Option<String>,
    pub os: &'static str,
    pub arch: &'static str,
    pub arch_supported: bool,
    pub recommended_version: &'static str,
    pub official_asset_name: &'static str,
    pub official_source_url: &'static str,
    pub manual_install_hint: String,
}

pub fn is_supported_architecture() -> bool {
    cfg!(all(target_os = "windows", target_arch = "x86_64"))
}

fn read_file_stat(path: &Path) -> Option<(u64, i64)> {
    let meta = fs::metadata(path).ok()?;
    let size = meta.len();
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Some((size, modified_ms))
}

fn manual_hint() -> String {
    format!(
        "Vectra 安装包已默认内置经过校验的官方代理内核（{RECOMMENDED_CORE_VERSION}）。若内置内核文件意外缺失或损坏，请重新安装 Vectra，或点击「手动导入内核」导入官方 {RECOMMENDED_ASSET_NAME}。"
    )
}

/// Fast non-blocking startup check using the SQLite-persisted file fingerprint (size + mtime + SHA-256).
/// Returns in <1ms when the verified binary is unchanged; marks `integrity_verified = false`
/// whenever the file changed or has not yet been hashed so background/pre-connect verification runs.
/// NEVER makes any network/GitHub request.
pub fn inspect_installed_core_fast(db: &Database, paths: &DataPaths) -> (CoreInstallInfo, bool) {
    let (exe_path, source) = paths.resolve_core_exe_path();
    let exe_str = exe_path.to_string_lossy().to_string();
    let arch_supported = is_supported_architecture();

    if source == "missing" || !exe_path.exists() {
        return (
            CoreInstallInfo {
                installed: false,
                integrity_verified: false,
                source: "missing",
                integrity_error: Some(
                    "未找到代理内核文件（mihomo.exe 可能被误删），请重新安装 Vectra 或手动导入内核"
                        .to_string(),
                ),
                version: None,
                raw_version_output: None,
                exe_path: exe_str,
                sha256: None,
                os: std::env::consts::OS,
                arch: std::env::consts::ARCH,
                arch_supported,
                recommended_version: RECOMMENDED_CORE_VERSION,
                official_asset_name: RECOMMENDED_ASSET_NAME,
                official_source_url: OFFICIAL_SOURCE_URL,
                manual_install_hint: manual_hint(),
            },
            false,
        );
    }

    if let (Some((file_size, modified_ms)), Ok(Some(cache))) =
        (read_file_stat(&exe_path), load_core_fingerprint(db))
    {
        let bundled_hash_ok =
            source != "bundled" || cache.sha256.eq_ignore_ascii_case(OFFICIAL_EXE_SHA256);
        if cache.exe_path == exe_str
            && cache.file_size == file_size
            && cache.modified_ms == modified_ms
            && !cache.sha256.is_empty()
            && bundled_hash_ok
        {
            return (
                CoreInstallInfo {
                    installed: true,
                    integrity_verified: true,
                    source,
                    integrity_error: None,
                    version: Some(cache.version),
                    raw_version_output: Some(cache.raw_version_output),
                    exe_path: exe_str,
                    sha256: Some(cache.sha256),
                    os: std::env::consts::OS,
                    arch: std::env::consts::ARCH,
                    arch_supported,
                    recommended_version: RECOMMENDED_CORE_VERSION,
                    official_asset_name: RECOMMENDED_ASSET_NAME,
                    official_source_url: OFFICIAL_SOURCE_URL,
                    manual_install_hint: manual_hint(),
                },
                false,
            );
        }
    }

    // Binary exists but fingerprint is absent or file changed -> caller must trigger verification
    (
        CoreInstallInfo {
            installed: true,
            integrity_verified: false,
            source,
            integrity_error: None,
            version: None,
            raw_version_output: None,
            exe_path: exe_str,
            sha256: None,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            arch_supported,
            recommended_version: RECOMMENDED_CORE_VERSION,
            official_asset_name: RECOMMENDED_ASSET_NAME,
            official_source_url: OFFICIAL_SOURCE_URL,
            manual_install_hint: manual_hint(),
        },
        true,
    )
}

/// Performs full integrity verification (`mihomo -v` + SHA-256 hash) when cache is missing or
/// file stat changed, and persists the verified fingerprint into SQLite for fast subsequent boots.
/// For Vectra's bundled managed core (`source == "bundled"`), strictly verifies SHA-256 matches
/// the pinned `OFFICIAL_EXE_SHA256` so tampered or corrupted binaries are immediately rejected.
pub fn verify_and_cache_core(db: &Database, paths: &DataPaths) -> AppResult<CoreInstallInfo> {
    let (fast_info, needs_reverify) = inspect_installed_core_fast(db, paths);
    if !fast_info.installed {
        return Ok(fast_info);
    }
    if !needs_reverify && fast_info.integrity_verified {
        return Ok(fast_info);
    }

    let (exe_path, source) = paths.resolve_core_exe_path();
    let sha256 = compute_file_sha256(&exe_path)?;

    if source == "bundled" && !sha256.eq_ignore_ascii_case(OFFICIAL_EXE_SHA256) {
        let _ = clear_core_fingerprint(db);
        return Err(AppError::with_detail(
            "CORE_INTEGRITY_CORRUPTED",
            "内置代理内核文件完整性校验未通过（文件可能已损坏或被篡改），请重新安装 Vectra 修复",
            format!("expected={OFFICIAL_EXE_SHA256}, actual={sha256}"),
        ));
    }

    let raw_version = probe_core_version(&exe_path).map_err(|e| {
        let _ = clear_core_fingerprint(db);
        AppError::with_detail(
            "CORE_CORRUPTED",
            "代理内核文件已损坏或无法执行，请重新安装 Vectra 或手动导入有效内核",
            e.detail.unwrap_or(e.message),
        )
    })?;
    if !raw_version.to_ascii_lowercase().contains("mihomo") {
        let _ = clear_core_fingerprint(db);
        return Err(AppError::with_detail(
            "CORE_INVALID_BINARY",
            "代理内核文件校验失败：可执行文件签名与预期不符",
            raw_version,
        ));
    }
    let parsed_version = extract_version_token(&raw_version).ok_or_else(|| {
        let _ = clear_core_fingerprint(db);
        AppError::with_detail(
            "CORE_INVALID_BINARY",
            "代理内核文件校验失败：无法识别版本号",
            raw_version.clone(),
        )
    })?;
    let (file_size, modified_ms) = read_file_stat(&exe_path).unwrap_or((0, 0));
    let exe_str = exe_path.to_string_lossy().to_string();

    let cache = CoreFingerprintCache {
        exe_path: exe_str.clone(),
        file_size,
        modified_ms,
        sha256: sha256.clone(),
        version: parsed_version.clone(),
        raw_version_output: raw_version.clone(),
    };
    let _ = save_core_fingerprint(db, &cache);

    Ok(CoreInstallInfo {
        installed: true,
        integrity_verified: true,
        source,
        integrity_error: None,
        version: Some(parsed_version),
        raw_version_output: Some(raw_version),
        exe_path: exe_str,
        sha256: Some(sha256),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        arch_supported: is_supported_architecture(),
        recommended_version: RECOMMENDED_CORE_VERSION,
        official_asset_name: RECOMMENDED_ASSET_NAME,
        official_source_url: OFFICIAL_SOURCE_URL,
        manual_install_hint: manual_hint(),
    })
}

/// Downloads the official Mihomo Windows amd64 release (respecting active Windows system proxy),
/// verifies its official SHA-256 digest, installs it atomically, and caches its verified fingerprint.
pub async fn download_and_install_official(
    db: &Database,
    paths: &DataPaths,
) -> AppResult<CoreInstallInfo> {
    if !is_supported_architecture() {
        return Err(AppError::new(
            "CORE_UNSUPPORTED_ARCH",
            format!(
                "当前系统架构 ({}/{}) 暂不支持自动下载官方 Windows x64 内核",
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        ));
    }

    let mut builder = Client::builder()
        .use_rustls_tls()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .timeout(Duration::from_secs(180))
        .user_agent("Vectra/0.1");

    #[cfg(target_os = "windows")]
    if let Some(sys_proxy) = crate::platform::windows::sysproxy::active_windows_http_proxy_url() {
        if let Ok(p) = Proxy::all(&sys_proxy) {
            builder = builder.proxy(p);
        }
    }

    let client = builder.build().map_err(|e| {
        AppError::with_detail("HTTP_CLIENT_INIT_FAILED", "初始化内核下载客户端失败", e.to_string())
    })?;

    let mut resp = client
        .get(OFFICIAL_DOWNLOAD_URL)
        .send()
        .await
        .map_err(|e| {
            AppError::with_detail(
                "CORE_DOWNLOAD_FAILED",
                "下载官方代理内核失败，请检查网络连接或使用「手动导入内核」离线安装",
                e.to_string(),
            )
        })?;

    if !resp.status().is_success() {
        return Err(AppError::new(
            "CORE_DOWNLOAD_HTTP_ERROR",
            format!("下载官方代理内核失败，服务器返回 HTTP {}", resp.status().as_u16()),
        ));
    }

    let mut zip_bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        AppError::with_detail("CORE_DOWNLOAD_STREAM_FAILED", "内核下载中断，请重试或手动导入", e.to_string())
    })? {
        if zip_bytes.len() + chunk.len() > MAX_CORE_DOWNLOAD_BYTES {
            return Err(AppError::new(
                "CORE_DOWNLOAD_TOO_LARGE",
                "下载的内核压缩包超出大小限制，已中止安装",
            ));
        }
        zip_bytes.extend_from_slice(&chunk);
    }

    // Strict official SHA-256 integrity verification
    let actual_hash = compute_bytes_sha256(&zip_bytes);
    if !actual_hash.eq_ignore_ascii_case(OFFICIAL_ZIP_SHA256) {
        return Err(AppError::with_detail(
            "CORE_SHA256_MISMATCH",
            "下载的内核压缩包 SHA-256 完整性校验失败，已拒绝安装",
            format!("expected={OFFICIAL_ZIP_SHA256}, actual={actual_hash}"),
        ));
    }

    let tmp_zip = paths
        .core_dir
        .join(format!("download-{}.zip", Uuid::new_v4()));
    fs::write(&tmp_zip, &zip_bytes).map_err(|e| {
        AppError::with_detail("CORE_WRITE_FAILED", "保存内核临时安装包失败", e.to_string())
    })?;

    let install_result = install_from_local_file(db, paths, &tmp_zip);
    let _ = fs::remove_file(&tmp_zip);
    install_result
}

/// Offline / manual installation interface: accepts either `.zip` or `.exe`, validates `-v`
/// and computes SHA-256, then persists the verified fingerprint cache.
pub fn install_from_local_file(
    db: &Database,
    paths: &DataPaths,
    src_path: &Path,
) -> AppResult<CoreInstallInfo> {
    if !src_path.exists() || !src_path.is_file() {
        return Err(AppError::new("CORE_FILE_NOT_FOUND", "所选内核文件不存在"));
    }

    let ext = src_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let staging_exe = paths
        .core_dir
        .join(format!("mihomo-staging-{}.exe", Uuid::new_v4()));

    if ext == "zip" {
        extract_exe_from_zip(src_path, &staging_exe)?;
    } else if ext == "exe" {
        fs::copy(src_path, &staging_exe).map_err(|e| {
            AppError::with_detail("CORE_COPY_FAILED", "复制内核可执行文件失败", e.to_string())
        })?;
    } else {
        return Err(AppError::new(
            "CORE_UNSUPPORTED_FILE",
            "请选择官方发布的 .zip 压缩包或解压后的 .exe 内核文件",
        ));
    }

    let _version_out = match probe_core_version(&staging_exe) {
        Ok(out) if out.to_ascii_lowercase().contains("mihomo") => out,
        Ok(out) => {
            let _ = fs::remove_file(&staging_exe);
            return Err(AppError::with_detail(
                "CORE_INVALID_BINARY",
                "所选文件不是有效的 Mihomo 代理内核可执行文件",
                out,
            ));
        }
        Err(err) => {
            let _ = fs::remove_file(&staging_exe);
            return Err(err);
        }
    };

    // Write user-imported / manually repaired binary strictly into user data `core_dir`
    // (never modifies read-only application install directory).
    let dest_exe = paths.user_core_exe_path();
    if dest_exe.exists() {
        fs::remove_file(&dest_exe).map_err(|e| {
            let _ = fs::remove_file(&staging_exe);
            AppError::with_detail(
                "CORE_REPLACE_FAILED",
                "替换内核文件失败（请先断开代理并停止内核运行）",
                e.to_string(),
            )
        })?;
    }

    fs::rename(&staging_exe, &dest_exe).map_err(|e| {
        let _ = fs::remove_file(&staging_exe);
        AppError::with_detail("CORE_INSTALL_FAILED", "落位内核文件失败", e.to_string())
    })?;

    // Clear old cache and run fresh SHA-256 verification & cache write
    let _ = clear_core_fingerprint(db);
    verify_and_cache_core(db, paths)
}

fn extract_exe_from_zip(zip_path: &Path, dest_exe: &Path) -> AppResult<()> {
    let file = File::open(zip_path).map_err(|e| {
        AppError::with_detail("CORE_ZIP_OPEN_FAILED", "打开内核压缩包失败", e.to_string())
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        AppError::with_detail("CORE_ZIP_INVALID", "内核压缩包格式无效或已损坏", e.to_string())
    })?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| {
            AppError::with_detail("CORE_ZIP_READ_FAILED", "读取压缩包条目失败", e.to_string())
        })?;
        let name = entry.name().to_ascii_lowercase();
        if name.ends_with(".exe") {
            let mut out = File::create(dest_exe).map_err(|e| {
                AppError::with_detail("CORE_EXTRACT_FAILED", "创建解压目标文件失败", e.to_string())
            })?;
            std::io::copy(&mut entry, &mut out).map_err(|e| {
                AppError::with_detail("CORE_EXTRACT_FAILED", "解压内核文件失败", e.to_string())
            })?;
            return Ok(());
        }
    }

    Err(AppError::new(
        "CORE_ZIP_NO_EXE",
        "压缩包中未找到 .exe 内核可执行文件",
    ))
}

pub fn probe_core_version(exe_path: &Path) -> AppResult<String> {
    let mut cmd = Command::new(exe_path);
    cmd.arg("-v");
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().map_err(|e| {
        AppError::with_detail("CORE_VERSION_PROBE_FAILED", "无法执行代理内核获取版本信息", e.to_string())
    })?;

    if !output.status.success() {
        return Err(AppError::new(
            "CORE_VERSION_PROBE_FAILED",
            "代理内核执行 -v 返回异常退出码",
        ));
    }

    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(text)
}

fn extract_version_token(raw: &str) -> Option<String> {
    raw.split_whitespace()
        .find(|tok| tok.starts_with('v') && tok.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        .map(ToString::to_string)
}

pub fn compute_bytes_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn compute_file_sha256(path: &Path) -> AppResult<String> {
    let mut file = File::open(path).map_err(|e| {
        AppError::with_detail("HASH_READ_FAILED", "读取文件计算哈希失败", e.to_string())
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            AppError::with_detail("HASH_READ_FAILED", "计算文件哈希失败", e.to_string())
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
