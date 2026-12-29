use crate::config::manager::ActiveRuntimeInputs;
use crate::utils::error::{AppError, AppResult};
use crate::utils::redact::redact_sensitive_text;
use serde_yaml_ng::{Mapping, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct BuiltRuntimeConfig {
    pub runtime_yaml_path: PathBuf,
    pub controller_addr: String,
    pub mixed_port: u16,
    pub conflict_notices: Vec<String>,
}

/// Synthesizes an isolated runtime YAML for Mihomo from `ActiveRuntimeInputs` without EVER
/// modifying the user's original subscription YAML file in `profiles/`.
///
/// Uses structured `serde_yaml_ng::Value` manipulation (never brittle string replacement)
/// to preserve user rules, proxy-groups, proxies, DNS, rule-providers, proxy-providers,
/// sniffer, hosts, and any other valid user fields.
pub struct RuntimeConfigBuilder;

impl RuntimeConfigBuilder {
    pub fn build(
        inputs: &ActiveRuntimeInputs,
        controller_port: u16,
        api_secret: &str,
        enable_tun: bool,
    ) -> AppResult<BuiltRuntimeConfig> {
        let raw_content = fs::read_to_string(&inputs.raw_yaml_path).map_err(|e| {
            AppError::with_detail(
                "RUNTIME_RAW_YAML_READ_FAILED",
                "无法读取当前激活订阅的原始 YAML 配置文件",
                e.to_string(),
            )
        })?;

        let mut doc: Value = serde_yaml_ng::from_str(&raw_content).map_err(|e| {
            AppError::with_detail(
                "RUNTIME_RAW_YAML_INVALID",
                "原始订阅 YAML 格式无效，无法生成运行配置",
                e.to_string(),
            )
        })?;

        let root = doc.as_mapping_mut().ok_or_else(|| {
            AppError::new(
                "RUNTIME_YAML_ROOT_INVALID",
                "原始订阅根节点不是合法的 YAML 对象",
            )
        })?;

        let mut notices = Vec::new();

        // Check & record non-silent overrides for user-defined fields that must yield to Vectra runtime controls
        let controller_addr = format!("127.0.0.1:{controller_port}");
        if let Some(prev_ctrl) = root.get(Value::String("external-controller".into())) {
            notices.push(format!(
                "已将运行配置的 external-controller 从原值 ({}) 接管为受控本机回环地址 {}",
                format_yaml_scalar(prev_ctrl),
                controller_addr
            ));
        }

        // Handle port fields carefully to avoid double-binding the same port
        let mixed_port = inputs.settings.mixed_port;
        if let Some(prev_mixed) = root.get(Value::String("mixed-port".into())) {
            if prev_mixed.as_u64() != Some(mixed_port as u64) {
                notices.push(format!(
                    "已使用 Vectra 混合端口 {} 覆盖原配置中的 mixed-port ({})",
                    mixed_port,
                    format_yaml_scalar(prev_mixed)
                ));
            }
        }
        // Remove standalone `port` / `socks-port` if they collide with `mixed-port` or user didn't request separate ports
        for legacy_key in ["port", "socks-port"] {
            if let Some(prev) = root.remove(Value::String(legacy_key.into())) {
                notices.push(format!(
                    "为避免端口冲突，运行配置统一使用 mixed-port={}（原 {}={} 已在运行副本中移除，原始订阅未改动）",
                    mixed_port,
                    legacy_key,
                    format_yaml_scalar(&prev)
                ));
            }
        }

        // Remove external-ui / external-controller-tls if present to keep loopback API minimal & safe
        if root
            .remove(Value::String("external-controller-tls".into()))
            .is_some()
        {
            notices.push("运行副本已忽略 external-controller-tls，统一使用受控本机 API".to_string());
        }

        // Inject Vectra controlled runtime fields (preserving all proxies, proxy-groups, rules, dns, providers, etc.)
        set_key(root, "mixed-port", Value::Number(mixed_port.into()));
        set_key(root, "allow-lan", Value::Bool(false));
        set_key(root, "bind-address", Value::String("127.0.0.1".into()));
        set_key(root, "mode", Value::String(inputs.settings.proxy_mode.clone()));
        set_key(root, "log-level", Value::String(inputs.settings.log_level.clone()));
        set_key(
            root,
            "external-controller",
            Value::String(controller_addr.clone()),
        );
        set_key(root, "secret", Value::String(api_secret.to_string()));

        // Handle TUN & DNS configuration cleanly based on verified `enable_tun` flag
        if enable_tun {
            // Ensure DNS is enabled (required for Mihomo TUN fake-ip hijacking) without discarding user DNS servers
            let dns_entry = root
                .entry(Value::String("dns".into()))
                .or_insert_with(|| Value::Mapping(Mapping::new()));
            if let Some(dns_map) = dns_entry.as_mapping_mut() {
                set_key(dns_map, "enable", Value::Bool(true));
                if !dns_map.contains_key(Value::String("enhanced-mode".into())) {
                    set_key(dns_map, "enhanced-mode", Value::String("fake-ip".into()));
                }
                if !dns_map.contains_key(Value::String("fake-ip-range".into())) {
                    set_key(dns_map, "fake-ip-range", Value::String("198.18.0.1/16".into()));
                }
                if !dns_map.contains_key(Value::String("nameserver".into())) {
                    set_key(
                        dns_map,
                        "nameserver",
                        Value::Sequence(vec![
                            Value::String("223.5.5.5".into()),
                            Value::String("119.29.29.29".into()),
                        ]),
                    );
                }
            }

            let mut tun_map = Mapping::new();
            set_key(&mut tun_map, "enable", Value::Bool(true));
            set_key(&mut tun_map, "device", Value::String("Vectra".into()));
            // Use Windows native `system` stack instead of `mixed`/`gvisor` to avoid Go 1.26
            // gVisor `runtime_unsafe` / `sleep_unsafe` panics (exit code 2) under Windows TUN load.
            set_key(&mut tun_map, "stack", Value::String("system".into()));
            set_key(&mut tun_map, "auto-route", Value::Bool(true));
            set_key(&mut tun_map, "auto-detect-interface", Value::Bool(true));
            set_key(
                &mut tun_map,
                "dns-hijack",
                Value::Sequence(vec![
                    Value::String("any:53".into()),
                    Value::String("tcp://any:53".into()),
                ]),
            );
            set_key(root, "tun", Value::Mapping(tun_map));
        } else if let Some(tun_val) = root.get_mut(Value::String("tun".into())) {
            if let Some(tun_map) = tun_val.as_mapping_mut() {
                if tun_map
                    .get(Value::String("enable".into()))
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    notices.push("TUN 模式未开启，运行副本已将 tun.enable 设为 false".to_string());
                }
                set_key(tun_map, "enable", Value::Bool(false));
            }
        }

        // Ensure runtime_yaml_path is strictly separated from raw_yaml_path
        if inputs.runtime_yaml_path == inputs.raw_yaml_path {
            return Err(AppError::new(
                "RUNTIME_PATH_CONFLICT",
                "安全保护拦截：运行配置路径不得与原始订阅路径相同",
            ));
        }

        let serialized = serde_yaml_ng::to_string(&doc).map_err(|e| {
            AppError::with_detail("RUNTIME_YAML_SERIALIZE_FAILED", "序列化运行配置失败", e.to_string())
        })?;

        write_runtime_atomically(&inputs.runtime_yaml_path, serialized.as_bytes())?;

        Ok(BuiltRuntimeConfig {
            runtime_yaml_path: inputs.runtime_yaml_path.clone(),
            controller_addr,
            mixed_port,
            conflict_notices: notices,
        })
    }

    /// Synthesizes an isolated, short-lived probe YAML for standalone node delay testing
    /// WITHOUT modifying the user's original profile YAML, WITHOUT binding the user's formal
    /// `mixed_port`, WITHOUT enabling TUN, and WITHOUT touching Windows system proxy.
    pub fn build_probe(
        raw_yaml_path: &Path,
        probe_yaml_path: &Path,
        probe_mixed_port: u16,
        probe_controller_port: u16,
        api_secret: &str,
    ) -> AppResult<BuiltRuntimeConfig> {
        if raw_yaml_path == probe_yaml_path {
            return Err(AppError::new(
                "PROBE_PATH_CONFLICT",
                "安全保护拦截：测速配置路径不得与原始订阅路径相同",
            ));
        }

        let raw_content = fs::read_to_string(raw_yaml_path).map_err(|e| {
            AppError::with_detail(
                "PROBE_RAW_YAML_READ_FAILED",
                "无法读取订阅原始 YAML 配置文件",
                e.to_string(),
            )
        })?;

        let mut doc: Value = serde_yaml_ng::from_str(&raw_content).map_err(|e| {
            AppError::with_detail(
                "PROBE_RAW_YAML_INVALID",
                "订阅 YAML 格式无效，无法执行自动测速",
                e.to_string(),
            )
        })?;

        let root = doc.as_mapping_mut().ok_or_else(|| {
            AppError::new(
                "PROBE_YAML_ROOT_INVALID",
                "订阅根节点不是合法的 YAML 对象",
            )
        })?;

        for key in ["port", "socks-port", "redir-port", "tproxy-port", "external-controller-tls"] {
            root.remove(Value::String(key.into()));
        }

        let controller_addr = format!("127.0.0.1:{probe_controller_port}");
        set_key(root, "mixed-port", Value::Number(probe_mixed_port.into()));
        set_key(root, "allow-lan", Value::Bool(false));
        set_key(root, "bind-address", Value::String("127.0.0.1".into()));
        set_key(root, "mode", Value::String("rule".into()));
        set_key(root, "log-level", Value::String("warning".into()));
        set_key(
            root,
            "external-controller",
            Value::String(controller_addr.clone()),
        );
        set_key(root, "secret", Value::String(api_secret.to_string()));

        if let Some(tun_val) = root.get_mut(Value::String("tun".into())) {
            if let Some(tun_map) = tun_val.as_mapping_mut() {
                set_key(tun_map, "enable", Value::Bool(false));
            }
        }

        let serialized = serde_yaml_ng::to_string(&doc).map_err(|e| {
            AppError::with_detail("PROBE_YAML_SERIALIZE_FAILED", "生成测速运行配置失败", e.to_string())
        })?;

        write_runtime_atomically(probe_yaml_path, serialized.as_bytes())?;

        Ok(BuiltRuntimeConfig {
            runtime_yaml_path: probe_yaml_path.to_path_buf(),
            controller_addr,
            mixed_port: probe_mixed_port,
            conflict_notices: Vec::new(),
        })
    }

    /// Runs Mihomo's official pre-flight configuration check (`mihomo -t -d <dir> -f <file>`).
    pub fn validate_with_mihomo(
        core_exe: &Path,
        runtime_dir: &Path,
        runtime_yaml: &Path,
    ) -> AppResult<String> {
        if !core_exe.exists() {
            return Err(AppError::new(
                "CORE_NOT_INSTALLED",
                "尚未安装 Mihomo 代理内核，请先在设置页安装内核",
            ));
        }

        let mut cmd = Command::new(core_exe);
        cmd.arg("-t")
            .arg("-d")
            .arg(runtime_dir)
            .arg("-f")
            .arg(runtime_yaml);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let output = cmd.output().map_err(|e| {
            AppError::with_detail("CORE_CHECK_EXEC_FAILED", "执行内核配置预检失败", e.to_string())
        })?;

        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let redacted = redact_sensitive_text(combined.trim());

        if !output.status.success() {
            return Err(AppError::with_detail(
                "CORE_CONFIG_PREFLIGHT_FAILED",
                "代理内核配置预检未通过，已阻止启动（原始订阅未改动）",
                redacted,
            ));
        }

        Ok(redacted)
    }
}

fn set_key(map: &mut Mapping, key: &str, value: Value) {
    map.insert(Value::String(key.to_string()), value);
}

fn format_yaml_scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => "<complex>".to_string(),
    }
}

fn write_runtime_atomically(dest: &Path, data: &[u8]) -> AppResult<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            AppError::with_detail("RUNTIME_DIR_FAILED", "创建运行配置目录失败", e.to_string())
        })?;
    }
    let tmp = dest.with_file_name(format!("runtime-{}.yaml.tmp", Uuid::new_v4()));
    fs::write(&tmp, data).map_err(|e| {
        AppError::with_detail("RUNTIME_WRITE_FAILED", "写入临时运行配置失败", e.to_string())
    })?;
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AppError::with_detail("RUNTIME_RENAME_FAILED", "更新运行配置文件失败", e.to_string())
    })
}
