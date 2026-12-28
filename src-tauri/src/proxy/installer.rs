use crate::database::DataPaths;
use crate::utils::error::{AppError, AppResult};
use reqwest::Client;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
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
pub const OFFICIAL_SOURCE_URL: &str =
    "https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.36";

const MAX_CORE_DOWNLOAD_BYTES: usize = 80 * 1024 * 1024; // 80 MB guard

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInstallInfo {
    pub installed: bool,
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

pub fn inspect_installed_core(paths: &DataPaths) -> CoreInstallInfo {
    let exe_path = paths.core_exe_path();
    let arch_supported = is_supported_architecture();
    let manual_install_hint = format!(
        "如当前网络无法自动下载，请从官方发布页 ({OFFICIAL_SOURCE_URL}) 下载 {RECOMMENDED_ASSET_NAME}，然后在设置页点击「手动导入内核」选择该 .zip 或解压后的 .exe 文件。"
    );

    if !exe_path.exists() {
        return CoreInstallInfo {
            installed: false,
            version: None,
            raw_version_output: None,
            exe_path: exe_path.to_string_lossy().to_string(),
            sha256: None,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            arch_supported,
            recommended_version: RECOMMENDED_CORE_VERSION,
            official_asset_name: RECOMMENDED_ASSET_NAME,
            official_source_url: OFFICIAL_SOURCE_URL,
            manual_install_hint,
        };
    }

    let raw_version_output = probe_core_version(&exe_path).ok();
    let parsed_version = raw_version_output
        .as_deref()
        .and_then(extract_version_token);
    let sha256 = compute_file_sha256(&exe_path).ok();

    CoreInstallInfo {
        installed: parsed_version.is_some(),
        version: parsed_version,
        raw_version_output,
        exe_path: exe_path.to_string_lossy().to_string(),
        sha256,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        arch_supported,
        recommended_version: RECOMMENDED_CORE_VERSION,
        official_asset_name: RECOMMENDED_ASSET_NAME,
        official_source_url: OFFICIAL_SOURCE_URL,
        manual_install_hint,
    }
}

/// Downloads the official Mihomo Windows amd64 release, verifies its official SHA-256 digest,
/// extracts it atomically into Vectra's `core/` directory, and validates `mihomo -v`.
pub async fn download_and_install_official(paths: &DataPaths) -> AppResult<CoreInstallInfo> {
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

    let client = Client::builder()
        .use_rustls_tls()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .timeout(Duration::from_secs(180))
        .user_agent("Vectra/0.1")
        .build()
        .map_err(|e| {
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

    let install_result = install_from_local_file(paths, &tmp_zip);
    let _ = fs::remove_file(&tmp_zip);
    install_result
}

/// Offline / manual installation interface: accepts either an official `.zip` archive
/// or an extracted `.exe` binary, verifies it is a valid Mihomo core via `-v`, and installs
/// it into Vectra's private `core/` directory without touching user configs.
pub fn install_from_local_file(paths: &DataPaths, src_path: &Path) -> AppResult<CoreInstallInfo> {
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

    // Validate binary actually executes `-v` and identifies as Mihomo
    let version_out = match probe_core_version(&staging_exe) {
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

    let dest_exe = paths.core_exe_path();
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

    let mut info = inspect_installed_core(paths);
    if info.raw_version_output.is_none() {
        info.raw_version_output = Some(version_out);
    }
    Ok(info)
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
