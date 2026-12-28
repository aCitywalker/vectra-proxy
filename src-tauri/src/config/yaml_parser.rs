use crate::database::models::{ParsedProxyGroup, ParsedProxyNode};
use crate::utils::error::{AppError, AppResult};
use serde_yaml_ng::Value;

#[derive(Debug, Clone)]
pub struct ParsedClashConfig {
    pub nodes: Vec<ParsedProxyNode>,
    pub groups: Vec<ParsedProxyGroup>,
    pub provider_count: usize,
}

/// Validates and extracts structural metadata from a Clash YAML subscription/config.
/// Rejects empty bodies, HTML error pages, syntax errors, and configs containing neither
/// valid proxy nodes nor proxy-providers.
pub fn parse_and_validate_clash_yaml(raw: &str) -> AppResult<ParsedClashConfig> {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(AppError::new(
            "CONFIG_EMPTY",
            "配置文件内容为空，未包含任何代理节点",
        ));
    }

    // Quickly detect common HTML error/challenge pages returned by broken subscription endpoints
    let head_lower = trimmed
        .chars()
        .take(128)
        .collect::<String>()
        .to_ascii_lowercase();
    if head_lower.starts_with("<!doctype html")
        || head_lower.starts_with("<html")
        || head_lower.starts_with("<?xml")
    {
        return Err(AppError::new(
            "CONFIG_NOT_YAML",
            "订阅返回的是网页内容而非有效的 Clash YAML 配置，请检查订阅链接是否有效",
        ));
    }

    let doc: Value = serde_yaml_ng::from_str(trimmed).map_err(|e| {
        AppError::with_detail(
            "CONFIG_YAML_SYNTAX_ERROR",
            "YAML 配置格式无效，无法解析",
            e.to_string(),
        )
    })?;

    let root = doc.as_mapping().ok_or_else(|| {
        AppError::new(
            "CONFIG_INVALID_ROOT",
            "配置根节点必须是 Clash YAML 键值对象，请确认文件格式正确",
        )
    })?;

    // Parse `proxies`
    let mut nodes = Vec::new();
    if let Some(proxies_val) = root.get(Value::String("proxies".to_string())) {
        if !proxies_val.is_null() {
            let seq = proxies_val.as_sequence().ok_or_else(|| {
                AppError::new("CONFIG_INVALID_PROXIES", "`proxies` 字段格式无效，应为节点列表")
            })?;

            for (idx, item) in seq.iter().enumerate() {
                let map = item.as_mapping().ok_or_else(|| {
                    AppError::new(
                        "CONFIG_INVALID_PROXY_ITEM",
                        format!("第 {} 个代理节点结构无效", idx + 1),
                    )
                })?;

                let name = map
                    .get(Value::String("name".to_string()))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        AppError::new(
                            "CONFIG_MISSING_NODE_NAME",
                            format!("第 {} 个代理节点缺少名称 (name)", idx + 1),
                        )
                    })?;

                let protocol = map
                    .get(Value::String("type".to_string()))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        AppError::new(
                            "CONFIG_MISSING_NODE_TYPE",
                            format!("节点「{name}」缺少协议类型 (type)"),
                        )
                    })?;

                nodes.push(ParsedProxyNode {
                    name: name.to_string(),
                    protocol: protocol.to_string(),
                });
            }
        }
    }

    // Count `proxy-providers` (valid Clash configs may define external proxy providers)
    let provider_count = root
        .get(Value::String("proxy-providers".to_string()))
        .and_then(Value::as_mapping)
        .map(|m| m.len())
        .unwrap_or(0);

    if nodes.is_empty() && provider_count == 0 {
        return Err(AppError::new(
            "CONFIG_NO_PROXIES",
            "配置中未发现任何可用代理节点（proxies 为空且无 proxy-providers）",
        ));
    }

    // Parse `proxy-groups` (optional)
    let mut groups = Vec::new();
    if let Some(groups_val) = root.get(Value::String("proxy-groups".to_string())) {
        if let Some(seq) = groups_val.as_sequence() {
            for item in seq {
                if let Some(map) = item.as_mapping() {
                    let name = map
                        .get(Value::String("name".to_string()))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    let group_type = map
                        .get(Value::String("type".to_string()))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("select");
                    if name.is_empty() {
                        continue;
                    }
                    let proxies = map
                        .get(Value::String("proxies".to_string()))
                        .and_then(Value::as_sequence)
                        .map(|list| {
                            list.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.to_string())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();

                    groups.push(ParsedProxyGroup {
                        name: name.to_string(),
                        group_type: group_type.to_string(),
                        proxies,
                    });
                }
            }
        }
    }

    Ok(ParsedClashConfig {
        nodes,
        groups,
        provider_count,
    })
}
