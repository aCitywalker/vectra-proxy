use sha2::{Digest, Sha256};
use url::Url;

/// Masks userinfo, secret-looking URL path tokens (e.g. `/link/<token>`, `/newlook/<hex32>`),
/// and query parameters in a subscription URL so secrets never appear in UI or logs.
pub fn mask_url(raw: &str) -> String {
    let trimmed = raw.trim();
    match Url::parse(trimmed) {
        Ok(parsed) => {
            let scheme = parsed.scheme();
            let host = parsed.host_str().unwrap_or("");
            let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
            let auth = if !parsed.username().is_empty() || parsed.password().is_some() {
                "***@"
            } else {
                ""
            };
            let path = mask_secret_path_segments(parsed.path());
            let query = if parsed.query().is_some() { "?***" } else { "" };
            format!("{scheme}://{auth}{host}{port}{path}{query}")
        }
        Err(_) => {
            if trimmed.len() > 28 {
                format!("{}***", &trimmed[..20])
            } else {
                "***".to_string()
            }
        }
    }
}

fn mask_secret_path_segments(path: &str) -> String {
    if path.is_empty() || path == "/" {
        return path.to_string();
    }
    let raw_segments: Vec<&str> = path.split('/').collect();
    let mut masked_segments: Vec<String> = Vec::with_capacity(raw_segments.len());
    let mut prev_lower = String::new();

    for seg in raw_segments {
        if seg.is_empty() {
            masked_segments.push(String::new());
            continue;
        }
        if seg.contains("***") {
            masked_segments.push(seg.to_string());
            prev_lower = seg.to_ascii_lowercase();
            continue;
        }

        // Preserve short readable extensions (e.g. `.yaml`) while checking the stem
        let (stem, ext) = match seg.rfind('.') {
            Some(dot) if dot > 0 && seg.len() - dot <= 5 => (&seg[..dot], &seg[dot..]),
            _ => (seg, ""),
        };

        let should_mask = is_secret_like_segment(stem, &prev_lower, !ext.is_empty());
        if should_mask {
            let prefix: String = stem.chars().take(4).collect();
            masked_segments.push(format!("{prefix}***{ext}"));
        } else {
            masked_segments.push(seg.to_string());
        }
        prev_lower = seg.to_ascii_lowercase();
    }

    masked_segments.join("/")
}

fn is_secret_like_segment(stem: &str, prev_lower: &str, has_ext: bool) -> bool {
    let len = stem.len();
    if len < 8 {
        return false;
    }
    let has_digit = stem.bytes().any(|b| b.is_ascii_digit());
    let has_upper = stem.bytes().any(|b| b.is_ascii_uppercase());
    let has_lower = stem.bytes().any(|b| b.is_ascii_lowercase());
    let is_hex = stem.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    let is_token_chars = stem
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));

    if !is_token_chars {
        return false;
    }

    // Long hex/UUID/mixed random tokens anywhere in path (e.g. 32-char hex or UUID or 16+ char random token)
    if len >= 16 && (is_hex || (has_digit && (has_lower || has_upper)) || (has_upper && has_lower))
    {
        return true;
    }

    // Medium-length tokens immediately following common subscription path prefixes
    let after_sub_prefix = matches!(
        prev_lower,
        "link"
            | "sub"
            | "subscribe"
            | "s"
            | "newlook"
            | "token"
            | "get"
            | "clash"
            | "api"
            | "v1"
            | "v2"
    );
    if !has_ext
        && after_sub_prefix
        && len >= 8
        && ((has_digit && (has_lower || has_upper)) || (has_upper && has_lower) || is_hex)
    {
        return true;
    }

    false
}

/// Computes a deterministic SHA-256 fingerprint of a normalized URL for duplicate detection
/// without storing plaintext URLs in indexed database columns.
pub fn url_fingerprint(raw: &str) -> String {
    let normalized = raw.trim();
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Sanitizes arbitrary log lines or error details to remove URL credentials, query strings,
/// bearer tokens, and common secret key-value patterns.
pub fn redact_sensitive_text(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;

    // 1. Mask every http:// or https:// URL token in the text
    while let Some(pos) = find_http_scheme(rest) {
        output.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '>' | ','))
            .unwrap_or(after.len());
        let url_token = &after[..end];
        output.push_str(&mask_url(url_token));
        rest = &after[end..];
    }
    output.push_str(rest);

    // 2. Redact common secret key patterns (token=, password=, secret=, uuid=, Bearer )
    let sensitive_keys = [
        "token=",
        "password=",
        "passwd=",
        "secret=",
        "uuid=",
        "auth=",
        "api_key=",
        "apikey=",
        "password:",
        "secret:",
        "uuid:",
        "bearer ",
    ];

    let mut sanitized = output;
    for key in sensitive_keys {
        sanitized = redact_after_key(&sanitized, key);
    }
    sanitized
}

fn find_http_scheme(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let http = lower.find("http://");
    let https = lower.find("https://");
    match (http, https) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn redact_after_key(text: &str, key_lower: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let lower = text.to_ascii_lowercase();

    while let Some(rel) = lower[cursor..].find(key_lower) {
        let start = cursor + rel;
        let val_start = start + key_lower.len();
        result.push_str(&text[cursor..val_start]);

        // Skip optional leading space/quote right after colon
        let mut scan = val_start;
        let bytes = text.as_bytes();
        while scan < bytes.len() && bytes[scan] == b' ' {
            result.push(' ');
            scan += 1;
        }
        let val_end = text[scan..]
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '&' | ',' | ';' | '"' | '\'' | '}' | ')')
            })
            .map(|offset| scan + offset)
            .unwrap_or(text.len());

        if val_end > scan {
            result.push_str("***");
        }
        cursor = val_end;
    }

    result.push_str(&text[cursor..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_url_credentials_and_query_params() {
        let raw = "https://alice:topsecret@sub.example.com:8443/api/v1?token=xyz123&flag=1";
        let masked = mask_url(raw);
        assert_eq!(masked, "https://***@sub.example.com:8443/api/v1?***");
        assert!(!masked.contains("topsecret"));
        assert!(!masked.contains("xyz123"));
    }

    #[test]
    fn masks_path_based_subscription_tokens_idempotently() {
        let sdk = "https://sdk.1maxai.com/newlook/fc850252a80da2c7ced82967f8fe2f96";
        let masked_sdk = mask_url(sdk);
        assert_eq!(masked_sdk, "https://sdk.1maxai.com/newlook/fc85***");
        assert!(!masked_sdk.contains("a80da2c7ced82967"));
        // Idempotent when re-applied to an already-masked URL
        assert_eq!(mask_url(&masked_sdk), masked_sdk);

        let link = "https://example.one/link/Znwmpm8IwsLaUqga?clash=1";
        let masked_link = mask_url(link);
        assert_eq!(masked_link, "https://example.one/link/Znwm***?***");
        assert!(!masked_link.contains("IwsLaUqga"));
        assert_eq!(mask_url(&masked_link), masked_link);

        // Plain non-secret filenames remain readable
        assert_eq!(
            mask_url("https://sub.example.com/plain.yaml"),
            "https://sub.example.com/plain.yaml"
        );
    }

    #[test]
    fn redacts_urls_and_inline_secrets_from_log_text() {
        let line = "Failed fetching https://sub.host.net/sub?token=MY_SECRET_999 with Bearer abcdef12345 and password: mypassword";
        let clean = redact_sensitive_text(line);
        assert!(!clean.contains("MY_SECRET_999"));
        assert!(!clean.contains("abcdef12345"));
        assert!(!clean.contains("mypassword"));
        assert!(clean.contains("https://sub.host.net/sub?***"));
    }

    #[test]
    fn generates_consistent_url_fingerprints() {
        let a = url_fingerprint("https://example.com/sub?token=1");
        let b = url_fingerprint("  https://example.com/sub?token=1  ");
        let c = url_fingerprint("https://example.com/sub?token=2");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }
}
