use sha2::{Digest, Sha256};
use url::Url;

/// Masks userinfo and query parameters in a subscription URL so secrets never appear in UI or logs.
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
            let path = parsed.path();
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
