use serde_json::Value;

const SCHEME_SEP: &str = concat!(":", "//");

struct PrefixRule {
    prefix: &'static str,
    min_body_len: usize,
    exact_body_len: Option<usize>,
    uppercase_alnum_only: bool,
    require_mixed_entropy: bool,
    allow_dot: bool,
    allow_hyphen_underscore: bool,
}

const VENDOR_PREFIX_RULES: &[PrefixRule] = &[
    PrefixRule {
        prefix: "github_pat_",
        min_body_len: 24,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "ghp_",
        min_body_len: 26,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "gho_",
        min_body_len: 26,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "ghu_",
        min_body_len: 26,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "ghs_",
        min_body_len: 26,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "ghr_",
        min_body_len: 26,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "glpat-",
        min_body_len: 18,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "sk-ant-",
        min_body_len: 20,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "sk-proj-",
        min_body_len: 20,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "sk_live_",
        min_body_len: 20,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "rk_live_",
        min_body_len: 20,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "sk-",
        min_body_len: 24,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: true,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "AIza",
        min_body_len: 33,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "ya29.",
        min_body_len: 24,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: true,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "1//0",
        min_body_len: 30,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "AKIA",
        min_body_len: 16,
        exact_body_len: Some(16),
        uppercase_alnum_only: true,
        require_mixed_entropy: true,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "ASIA",
        min_body_len: 16,
        exact_body_len: Some(16),
        uppercase_alnum_only: true,
        require_mixed_entropy: true,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "npm_",
        min_body_len: 28,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "hf_",
        min_body_len: 26,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: false,
    },
    PrefixRule {
        prefix: "xoxb-",
        min_body_len: 18,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "xoxp-",
        min_body_len: 18,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "xoxa-",
        min_body_len: 18,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
    PrefixRule {
        prefix: "xoxr-",
        min_body_len: 18,
        exact_body_len: None,
        uppercase_alnum_only: false,
        require_mixed_entropy: false,
        allow_dot: false,
        allow_hyphen_underscore: true,
    },
];

/// Normalizes camelCase / PascalCase / kebab-case / SCREAMING_SNAKE_CASE identifiers into lowercase `snake_case`.
fn normalize_key_snake(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'' || c == '`').trim_start_matches('-');
    let mut out = String::with_capacity(trimmed.len() + 4);
    let mut prev_is_lower_or_digit = false;
    for ch in trimmed.chars() {
        if ch == '-' || ch == '_' || ch == '.' {
            if !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
            prev_is_lower_or_digit = false;
        } else if ch.is_ascii_uppercase() {
            if prev_is_lower_or_digit && !out.ends_with('_') {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            prev_is_lower_or_digit = false;
        } else {
            out.push(ch.to_ascii_lowercase());
            prev_is_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        }
    }
    out.trim_matches('_').to_string()
}

/// High-precision check for secret key/variable names.
/// Deliberately excludes operational identifiers (`workspace_token`, `session_id`, `page_token`,
/// `file_id`, `commit`, `sha256`, `client_id`, `public_key`, `max_tokens`, etc.).
pub fn is_sensitive_key_name(key: &str) -> bool {
    let norm = normalize_key_snake(key);
    if norm.is_empty() {
        return false;
    }

    // Explicit operational allowlist that must NEVER be treated as secrets
    const SAFE_KEYS: &[&str] = &[
        "workspace_token",
        "page_token",
        "next_page_token",
        "prev_page_token",
        "sync_token",
        "cancel_token",
        "continuation_token",
        "csrf_token",
        "session_id",
        "file_id",
        "file_ids",
        "client_id",
        "public_key",
        "pubkey",
        "max_tokens",
        "input_tokens",
        "output_tokens",
        "total_tokens",
        "prompt_tokens",
        "completion_tokens",
        "token_count",
    ];
    if SAFE_KEYS.contains(&norm.as_str()) {
        return false;
    }
    if norm.ends_with("_public_key") || norm.ends_with("_pubkey") || norm.ends_with("_client_id") {
        return false;
    }

    const EXACT_SENSITIVE: &[&str] = &[
        "api_key",
        "apikey",
        "x_api_key",
        "client_secret",
        "access_key_secret",
        "secret_access_key",
        "secret_key",
        "private_key",
        "signing_private_key",
        "tauri_signing_private_key",
        "ssh_private_key",
        "refresh_token",
        "access_token",
        "auth_token",
        "bearer_token",
        "bot_token",
        "id_token",
        "webhook_secret",
        "app_secret",
        "jwt_secret",
        "cookie_secret",
        "session_secret",
        "encryption_key",
        "master_key",
        "password",
        "passwd",
        "pwd",
    ];
    if EXACT_SENSITIVE.contains(&norm.as_str()) {
        return true;
    }

    const SENSITIVE_SUFFIXES: &[&str] = &[
        "_api_key",
        "_apikey",
        "_client_secret",
        "_access_key_secret",
        "_secret_access_key",
        "_secret_key",
        "_private_key",
        "_webhook_secret",
        "_app_secret",
        "_jwt_secret",
        "_refresh_token",
        "_access_token",
        "_auth_token",
        "_bearer_token",
        "_bot_token",
        "_password",
        "_passwd",
    ];
    SENSITIVE_SUFFIXES.iter().any(|suf| norm.ends_with(suf))
}

fn is_password_like_key(key: &str) -> bool {
    let norm = normalize_key_snake(key);
    norm == "password" || norm == "passwd" || norm == "pwd" || norm.ends_with("_password") || norm.ends_with("_passwd")
}

fn is_placeholder_value(val: &str) -> bool {
    let t = val.trim();
    if t.is_empty() || t.contains("[REDACTED") {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "null" | "none" | "nil" | "true" | "false" | "undefined" | "***" | "****" | "changeme" | "todo"
    ) {
        return true;
    }
    if (t.starts_with('<') && t.ends_with('>'))
        || (t.starts_with("${") && t.ends_with('}'))
        || (t.starts_with("{{") && t.ends_with("}}"))
        || lower.starts_with("your_")
        || lower.starts_with("replace_")
        || lower.starts_with("example_")
    {
        return true;
    }
    false
}

fn mask_value_for_key(key: &str, val: &str) -> String {
    let trimmed = val.trim();
    if is_placeholder_value(trimmed) {
        return val.to_string();
    }
    let is_pwd = is_password_like_key(key);
    let char_count = trimmed.chars().count();
    if is_pwd {
        if char_count < 3 {
            return val.to_string();
        }
        return "[REDACTED]".to_string();
    }
    if char_count < 8 {
        return val.to_string();
    }
    if char_count >= 14 {
        let fp: String = trimmed.chars().take(4).collect();
        format!("{}...[REDACTED]", fp)
    } else {
        "[REDACTED]".to_string()
    }
}

/// Recursively redacts high-confidence secrets in a `serde_json::Value` tree,
/// explicitly skipping binary `image` / `audio` Base64 `data` payloads so media is never corrupted.
pub fn redact_json_value(val: &mut Value) {
    match val {
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                redact_json_value(item);
            }
        }
        Value::Object(map) => {
            let is_binary_media = map
                .get("type")
                .and_then(|v| v.as_str())
                .map(|t| matches!(t, "image" | "audio" | "resource_blob"))
                .unwrap_or(false);

            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                if is_binary_media && matches!(k.as_str(), "data" | "blob") {
                    continue;
                }
                if let Some(v) = map.get_mut(&k) {
                    if is_sensitive_key_name(&k) {
                        if let Value::String(s) = v {
                            *s = mask_value_for_key(&k, s);
                            continue;
                        }
                    }
                    redact_json_value(v);
                }
            }
        }
        Value::String(s) => {
            *s = redact_secrets(s);
        }
        _ => {}
    }
}

/// Redacts high-confidence vendor tokens, PEM private keys, inline URL credentials,
/// Bearer/JWT headers, and explicit sensitive key-value assignments in plain text / stdout.
pub fn redact_secrets(input: &str) -> String {
    if input.len() < 8 {
        return input.to_string();
    }
    let s1 = redact_pem_private_keys(input);
    let s2 = redact_url_basic_auth(&s1);
    let s3 = redact_auth_headers(&s2);
    let s4 = redact_vendor_tokens_and_jwts(&s3);
    redact_kv_lines(&s4)
}

fn redact_pem_private_keys(input: &str) -> String {
    if !input.contains("PRIVATE KEY-----") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(begin_pos) = rest.find("-----BEGIN ") {
        let after_begin = &rest[begin_pos..];
        let Some(header_end_rel) = after_begin.find("PRIVATE KEY-----") else {
            out.push_str(&rest[..begin_pos + 11]);
            rest = &rest[begin_pos + 11..];
            continue;
        };
        let header_len = header_end_rel + "PRIVATE KEY-----".len();
        let header = &after_begin[..header_len];
        if header.contains('\n') || header.len() > 64 {
            out.push_str(&rest[..begin_pos + 11]);
            rest = &rest[begin_pos + 11..];
            continue;
        }
        out.push_str(&rest[..begin_pos]);
        let body_and_after = &after_begin[header_len..];
        if let Some(end_marker_pos) = body_and_after.find("-----END ") {
            let from_end = &body_and_after[end_marker_pos..];
            if let Some(footer_close_rel) = from_end.find("PRIVATE KEY-----") {
                let footer_len = footer_close_rel + "PRIVATE KEY-----".len();
                let footer = &from_end[..footer_len];
                out.push_str(header);
                out.push_str("[REDACTED PRIVATE KEY]");
                out.push_str(footer);
                rest = &from_end[footer_len..];
                continue;
            }
        }
        // Unclosed PEM private key dump: redact remaining lines of key material
        out.push_str(header);
        out.push_str("[REDACTED PRIVATE KEY]");
        return out;
    }
    out.push_str(rest);
    out
}

fn redact_url_basic_auth(input: &str) -> String {
    if !input.contains(SCHEME_SEP) || !input.contains('@') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(sep_pos) = rest.find(SCHEME_SEP) {
        let auth_start = sep_pos + SCHEME_SEP.len();
        out.push_str(&rest[..auth_start]);
        let after = &rest[auth_start..];
        let authority_end = after
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')' | ']' | '>' | '`')
            })
            .unwrap_or(after.len());
        let authority = &after[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            let userinfo = &authority[..at_pos];
            let hostpart = &authority[at_pos..]; // includes '@'
            if let Some(colon_pos) = userinfo.find(':') {
                let user = &userinfo[..colon_pos];
                let pass = &userinfo[colon_pos + 1..];
                if !user.is_empty() && !pass.is_empty() && !pass.contains("[REDACTED") {
                    out.push_str(user);
                    out.push_str(":[REDACTED]");
                    out.push_str(hostpart);
                    rest = &after[authority_end..];
                    continue;
                }
            }
        }
        out.push_str(authority);
        rest = &after[authority_end..];
    }
    out.push_str(rest);
    out
}

fn redact_auth_headers(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains("bearer ") {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let lower_bytes = lower.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 7 <= bytes.len() && &lower_bytes[i..i + 7] == b"bearer " {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if prev_ok {
                // Push exact original-case "Bearer "
                out.push_str(&input[i..i + 7]);
                let mut j = i + 7;
                while j < bytes.len() && bytes[j] == b' ' {
                    out.push(' ');
                    j += 1;
                }
                let tok_start = j;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric()
                        || matches!(bytes[j], b'-' | b'_' | b'.' | b'+' | b'/' | b'='))
                {
                    j += 1;
                }
                let tok = &input[tok_start..j];
                if tok.len() >= 18 && !tok.contains("REDACTED") {
                    let fp = &tok[..4.min(tok.len())];
                    out.push_str(fp);
                    out.push_str("...[REDACTED]");
                } else {
                    out.push_str(tok);
                }
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_body_char(b: u8, rule: &PrefixRule) -> bool {
    if rule.uppercase_alnum_only {
        b.is_ascii_uppercase() || b.is_ascii_digit()
    } else {
        b.is_ascii_alphanumeric()
            || (rule.allow_hyphen_underscore && (b == b'-' || b == b'_'))
            || (rule.allow_dot && b == b'.')
    }
}

fn has_mixed_secret_entropy(body: &str) -> bool {
    let has_digit = body.bytes().any(|b| b.is_ascii_digit());
    let has_upper = body.bytes().any(|b| b.is_ascii_uppercase());
    has_digit || has_upper
}

fn try_match_jwt(bytes: &[u8], start: usize) -> Option<usize> {
    if start + 36 > bytes.len() || &bytes[start..start + 3] != b"eyJ" {
        return None;
    }
    let is_b64url = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    let mut p = start;
    while p < bytes.len() && is_b64url(bytes[p]) {
        p += 1;
    }
    let seg1_len = p - start;
    if seg1_len < 12 || p >= bytes.len() || bytes[p] != b'.' {
        return None;
    }
    p += 1;
    if p + 3 > bytes.len() || &bytes[p..p + 3] != b"eyJ" {
        return None;
    }
    let seg2_start = p;
    while p < bytes.len() && is_b64url(bytes[p]) {
        p += 1;
    }
    let seg2_len = p - seg2_start;
    if seg2_len < 12 || p >= bytes.len() || bytes[p] != b'.' {
        return None;
    }
    p += 1;
    let seg3_start = p;
    while p < bytes.len() && is_b64url(bytes[p]) {
        p += 1;
    }
    let seg3_len = p - seg3_start;
    if seg3_len < 16 {
        return None;
    }
    Some(p)
}

fn redact_vendor_tokens_and_jwts(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let at_boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if at_boundary {
            if let Some(jwt_end) = try_match_jwt(bytes, i) {
                let fp = &input[i..i + 7];
                out.push_str(fp);
                out.push_str("...[REDACTED_JWT]");
                i = jwt_end;
                continue;
            }

            let mut matched_end: Option<(&PrefixRule, usize)> = None;
            for rule in VENDOR_PREFIX_RULES {
                let plen = rule.prefix.len();
                if i + plen + rule.min_body_len > bytes.len() {
                    continue;
                }
                if &bytes[i..i + plen] != rule.prefix.as_bytes() {
                    continue;
                }
                let body_start = i + plen;
                let mut end = body_start;
                while end < bytes.len() && is_body_char(bytes[end], rule) {
                    end += 1;
                }
                let body_len = end - body_start;
                if body_len < rule.min_body_len {
                    continue;
                }
                if let Some(exact) = rule.exact_body_len {
                    if body_len != exact || (end < bytes.len() && bytes[end].is_ascii_alphanumeric()) {
                        continue;
                    }
                }
                let body_str = &input[body_start..end];
                if rule.require_mixed_entropy && !has_mixed_secret_entropy(body_str) {
                    continue;
                }
                matched_end = Some((rule, end));
                break;
            }

            if let Some((rule, end)) = matched_end {
                let body_start = i + rule.prefix.len();
                let reveal = 4.min(end - body_start);
                out.push_str(rule.prefix);
                out.push_str(&input[body_start..body_start + reveal]);
                out.push_str("...[REDACTED]");
                i = end;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Scans text lines for explicit sensitive key-value assignments (`KEY=val`, `export KEY="val"`,
/// `"client_secret": "val"`, `password: val`) while preserving quotes and indentation.
fn redact_kv_lines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut first = true;
    for line in input.split('\n') {
        if !first {
            out.push('\n');
        }
        first = false;
        let (clean_line, had_cr) = match line.strip_suffix('\r') {
            Some(stripped) => (stripped, true),
            None => (line, false),
        };
        out.push_str(&redact_single_kv_line(clean_line));
        if had_cr {
            out.push('\r');
        }
    }
    out
}

fn redact_single_kv_line(line: &str) -> String {
    let trimmed_start = line.trim_start();
    if trimmed_start.is_empty() || trimmed_start.starts_with('#') || trimmed_start.starts_with("//") {
        return line.to_string();
    }

    // Locate first '=' or ':' separator on the line
    let Some(sep_idx) = line.find(['=', ':']) else {
        return line.to_string();
    };
    let sep_char = line.as_bytes()[sep_idx] as char;
    // Ignore '://' scheme colons
    if sep_char == ':' && line[sep_idx..].starts_with(SCHEME_SEP) {
        return line.to_string();
    }

    let lhs = &line[..sep_idx];
    let rhs = &line[sep_idx + 1..];

    // Extract candidate key identifier at the end of `lhs`
    let lhs_trimmed = lhs.trim_end();
    let lhs_unquoted = lhs_trimmed.trim_end_matches(['"', '\'', '`']);
    let key_start = lhs_unquoted
        .rfind(|c: char| {
            !(c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
        .map(|p| p + 1)
        .unwrap_or(0);
    let candidate_key = &lhs_unquoted[key_start..];
    if !is_sensitive_key_name(candidate_key) {
        return line.to_string();
    }

    let ws_len = rhs.len() - rhs.trim_start().len();
    let rhs_ws = &rhs[..ws_len];
    let rhs_after_ws = &rhs[ws_len..];
    if rhs_after_ws.is_empty() {
        return line.to_string();
    }

    // Quoted value: "secret", 'secret'
    let first_ch = rhs_after_ws.chars().next().unwrap();
    if first_ch == '"' || first_ch == '\'' {
        let rest_q = &rhs_after_ws[1..];
        if let Some(close_q) = rest_q.find(first_ch) {
            let val_inner = &rest_q[..close_q];
            let trailing = &rest_q[close_q..]; // includes closing quote & trailing comma/comment
            let masked = mask_value_for_key(candidate_key, val_inner);
            return format!("{}{}{}{}{}{}", lhs, sep_char, rhs_ws, first_ch, masked, trailing);
        }
    }

    // Unquoted value up to whitespace, comma, semicolon, or comment
    let val_end = rhs_after_ws
        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '}' | ']'))
        .unwrap_or(rhs_after_ws.len());
    let val_raw = &rhs_after_ws[..val_end];
    let trailing = &rhs_after_ws[val_end..];
    let masked = mask_value_for_key(candidate_key, val_raw);
    format!("{}{}{}{}{}", lhs, sep_char, rhs_ws, masked, trailing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_vendor_prefixes_and_pem_redaction() {
        let gh = format!("token={}1234567890abcdef1234567890abcdef", "ghp_7xK9");
        let redacted_gh = redact_secrets(&gh);
        assert!(redacted_gh.contains("ghp_7xK9...[REDACTED]"), "got: {}", redacted_gh);
        assert!(!redacted_gh.contains("1234567890abcdef"));

        let sk = "OPENAI=sk-proj-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
        let redacted_sk = redact_secrets(sk);
        assert_eq!(redacted_sk, "OPENAI=sk-proj-AbCd...[REDACTED]");

        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmU=\n-----END OPENSSH PRIVATE KEY-----";
        let redacted_pem = redact_secrets(pem);
        assert!(redacted_pem.contains("[REDACTED PRIVATE KEY]"));
        assert!(!redacted_pem.contains("b3BlbnNzaC1rZXktdjE"));

        let url_with_cred = concat!("git clone https", "://", "deploy_user:SuperSecret99@git.internal.local/org/repo.git");
        let redacted_url = redact_secrets(url_with_cred);
        assert!(redacted_url.contains("deploy_user:[REDACTED]@git.internal.local"));
        assert!(!redacted_url.contains("SuperSecret99"));
    }

    #[test]
    fn test_explicit_kv_redaction_preserves_operational_handles() {
        let mut payload = json!({
            "workspaceToken": "d3b07384-d113-4ec6-a7dc-e2a56982011b",
            "sessionId": "123e4567-e89b-12d3-a456-426614174000",
            "pageToken": "CAE=",
            "fileId": "1BxiMVs0XRA5nFMdKvBdBZjgmUUqptlbs74OgvE2upms",
            "commit": "b7aa57dc0b54d9de395d3d1c7f4e1141bd65c8ac",
            "clientSecret": "GOCSPX-9876543210abcdef",
            "accessKeySecret": "ZxCvBnM1234567890QwErTyUiOp",
            "dbPassword": "MyProdDbPassword!",
            "content": [
                {
                    "type": "image",
                    "mimeType": "image/png",
                    "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABghp_7xK91234567890abcdef1234567890abcdef"
                }
            ]
        });

        redact_json_value(&mut payload);

        // Operational IDs & Git commit hashes MUST NOT be touched
        assert_eq!(payload["workspaceToken"], "d3b07384-d113-4ec6-a7dc-e2a56982011b");
        assert_eq!(payload["sessionId"], "123e4567-e89b-12d3-a456-426614174000");
        assert_eq!(payload["fileId"], "1BxiMVs0XRA5nFMdKvBdBZjgmUUqptlbs74OgvE2upms");
        assert_eq!(payload["commit"], "b7aa57dc0b54d9de395d3d1c7f4e1141bd65c8ac");

        // Explicit secrets MUST be redacted with 4-char fingerprint (or full mask for password)
        assert_eq!(payload["clientSecret"], "GOCS...[REDACTED]");
        assert_eq!(payload["accessKeySecret"], "ZxCv...[REDACTED]");
        assert_eq!(payload["dbPassword"], "[REDACTED]");

        // Multimodal image Base64 data MUST NOT be corrupted even if random bytes look like a token
        assert_eq!(
            payload["content"][0]["data"],
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABghp_7xK91234567890abcdef1234567890abcdef"
        );
    }

    #[test]
    fn test_env_dump_and_kebab_case_no_false_positive() {
        let env_dump = "TAURI_SIGNING_PRIVATE_KEY=dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWdu\nFEATURE_FLAG=sk-custom-animation-controller-state\nTASK_NAME=task-runner-1234567890123456789012345678";
        let out = redact_secrets(env_dump);
        assert!(out.contains("TAURI_SIGNING_PRIVATE_KEY=dW50...[REDACTED]"));
        // Normal kebab-case words & mid-word 'sk-' MUST remain untouched
        assert!(out.contains("FEATURE_FLAG=sk-custom-animation-controller-state"));
        assert!(out.contains("TASK_NAME=task-runner-1234567890123456789012345678"));
    }
}
