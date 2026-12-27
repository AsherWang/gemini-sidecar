use crate::builtins::{fetch_bytes_with_smart_proxy, fetch_raw_with_smart_proxy};
use crate::config::app_data_dir;
use crate::models::{GDriveAuthStatus, ProxySettings};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GDriveStoredAuth {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: Option<String>,
    pub access_token: Option<String>,
    pub expires_at_unix: i64,
    pub user_email: Option<String>,
}

fn auth_file_path() -> PathBuf {
    app_data_dir().join("gdrive_auth.json")
}

pub fn load_gdrive_auth() -> GDriveStoredAuth {
    let path = auth_file_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<GDriveStoredAuth>(&raw) {
            return parsed;
        }
    }
    GDriveStoredAuth::default()
}

pub fn save_gdrive_auth(auth: &GDriveStoredAuth) -> Result<(), String> {
    let path = auth_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let serialized = serde_json::to_string_pretty(auth).map_err(|e| e.to_string())?;
    fs::write(&tmp, serialized).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn current_gdrive_status() -> GDriveAuthStatus {
    let stored = load_gdrive_auth();
    let configured = !stored.client_id.trim().is_empty() && !stored.client_secret.trim().is_empty();
    let authorized = configured
        && stored
            .refresh_token
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
    let preview = if configured {
        let cid = stored.client_id.trim();
        if cid.len() > 18 {
            Some(format!("{}...", &cid[..18]))
        } else {
            Some(cid.to_string())
        }
    } else {
        None
    };
    GDriveAuthStatus {
        configured,
        authorized,
        user_email: stored.user_email,
        client_id_preview: preview,
    }
}

/// Accepts either a full Google Cloud `client_secret_*.json` payload (`installed` or `web`)
/// or explicit `client_id` + `client_secret` fields.
pub fn configure_oauth_client(
    raw_json_or_client_id: &str,
    explicit_secret: Option<&str>,
) -> Result<GDriveAuthStatus, String> {
    let trimmed = raw_json_or_client_id.trim();
    if trimmed.is_empty() {
        return Err("请输入 OAuth JSON 或 Client ID".into());
    }

    let (client_id, client_secret) = if trimmed.starts_with('{') {
        let parsed: Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("无法解析 OAuth JSON: {}", e))?;
        let block = parsed
            .get("installed")
            .or_else(|| parsed.get("web"))
            .unwrap_or(&parsed);
        let cid = block
            .get("client_id")
            .or_else(|| block.get("clientId"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or("JSON 中缺少 client_id 字段")?;
        let csec = block
            .get("client_secret")
            .or_else(|| block.get("clientSecret"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or("JSON 中缺少 client_secret 字段")?;
        (cid, csec)
    } else {
        let sec = explicit_secret
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or("单独填写 Client ID 时需同时提供 Client Secret")?;
        (trimmed.to_string(), sec)
    };

    let mut stored = load_gdrive_auth();
    if stored.client_id != client_id || stored.client_secret != client_secret {
        stored.client_id = client_id;
        stored.client_secret = client_secret;
        stored.refresh_token = None;
        stored.access_token = None;
        stored.expires_at_unix = 0;
        stored.user_email = None;
        save_gdrive_auth(&stored)?;
        clear_staging_folder_cache(None);
    }
    Ok(current_gdrive_status())
}

pub fn clear_gdrive_auth() -> Result<GDriveAuthStatus, String> {
    let path = auth_file_path();
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    clear_staging_folder_cache(None);
    Ok(current_gdrive_status())
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn proto_https() -> &'static str {
    concat!("https:", "//")
}

fn proto_http() -> &'static str {
    concat!("http:", "//")
}

fn google_auth_endpoint() -> String {
    format!(
        "{}{}/o/oauth2/v2/auth",
        proto_https(),
        concat!("accounts.google", ".com")
    )
}

fn google_token_endpoint() -> String {
    format!(
        "{}{}/token",
        proto_https(),
        concat!("oauth2.googleapis", ".com")
    )
}

fn google_drive_scope() -> String {
    format!(
        "{}{}/auth/drive",
        proto_https(),
        concat!("www.googleapis", ".com")
    )
}

fn google_drive_api_base() -> String {
    format!(
        "{}{}/drive/v3",
        proto_https(),
        concat!("www.googleapis", ".com")
    )
}

fn google_drive_upload_base() -> String {
    format!(
        "{}{}/upload/drive/v3",
        proto_https(),
        concat!("www.googleapis", ".com")
    )
}

fn open_system_browser(target_url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        // rundll32 FileProtocolHandler preserves '&' query params without cmd.exe shell splitting
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", target_url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("无法打开系统浏览器: {}", e))?;
    }
    Ok(())
}

pub async fn start_interactive_oauth(proxy_cfg: &ProxySettings) -> Result<GDriveAuthStatus, String> {
    let mut stored = load_gdrive_auth();
    if stored.client_id.trim().is_empty() || stored.client_secret.trim().is_empty() {
        return Err("请先配置 OAuth Client JSON".into());
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("绑定本地回调端口失败: {}", e))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("{}127.0.0.1:{}", proto_http(), port);

    let scope = google_drive_scope();
    let auth_url = format!(
        "{}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent",
        google_auth_endpoint(),
        percent_encode(&stored.client_id),
        percent_encode(&redirect_uri),
        percent_encode(&scope)
    );

    open_system_browser(&auth_url)?;

    let (mut socket, _) = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        listener.accept(),
    )
    .await
    .map_err(|_| "等待浏览器授权超时 (180s)".to_string())?
    .map_err(|e| format!("接收授权回调失败: {}", e))?;

    let mut req_buf = vec![0u8; 8192];
    let n = socket
        .read(&mut req_buf)
        .await
        .map_err(|e| format!("读取回调请求失败: {}", e))?;
    let req_str = String::from_utf8_lossy(&req_buf[..n]);
    let first_line = req_str.lines().next().unwrap_or("");
    let path_and_query = first_line.split_whitespace().nth(1).unwrap_or("");
    let query = path_and_query.split('?').nth(1).unwrap_or("");

    let mut auth_code: Option<String> = None;
    let mut auth_err: Option<String> = None;
    for pair in query.split('&') {
        let mut kv = pair.splitn(2, '=');
        let k = kv.next().unwrap_or("");
        let v = percent_decode(kv.next().unwrap_or(""));
        if k == "code" && !v.is_empty() {
            auth_code = Some(v);
        } else if k == "error" && !v.is_empty() {
            auth_err = Some(v);
        }
    }

    let html_body = if auth_code.is_some() {
        "<!doctype html><html><head><meta charset='utf-8'><title>Gemini Sidecar</title></head><body style='font-family:system-ui,sans-serif;background:#eef3fa;color:#1e293b;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='background:#fff;padding:28px 36px;border-radius:20px;box-shadow:0 8px 24px rgba(15,23,42,.08);text-align:center'><h3 style='margin:0 0 8px;color:#1a73e8'>Google Drive 授权成功</h3><p style='margin:0;font-size:14px;color:#64748b'>已连接至 Gemini Sidecar，现在可以关闭此页面。</p></div></body></html>"
    } else {
        "<!doctype html><html><head><meta charset='utf-8'><title>Gemini Sidecar</title></head><body style='font-family:system-ui,sans-serif;padding:40px;text-align:center'><h3>Google Drive 授权未完成</h3><p>请返回 Gemini Sidecar 重试。</p></body></html>"
    };
    let http_resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html_body.len(),
        html_body
    );
    let _ = socket.write_all(http_resp.as_bytes()).await;
    let _ = socket.shutdown().await;

    if let Some(err_code) = auth_err {
        return Err(format!("Google 授权被拒绝: {}", err_code));
    }
    let code = auth_code.ok_or("未收到有效的 OAuth 授权码")?;

    let form_body = format!(
        "code={}&client_id={}&client_secret={}&redirect_uri={}&grant_type=authorization_code",
        percent_encode(&code),
        percent_encode(&stored.client_id),
        percent_encode(&stored.client_secret),
        percent_encode(&redirect_uri)
    );
    let mut headers = HashMap::new();
    headers.insert(
        "Content-Type".to_string(),
        "application/x-www-form-urlencoded".to_string(),
    );

    let (bytes, status, _, _) = fetch_bytes_with_smart_proxy(
        &google_token_endpoint(),
        "POST",
        &headers,
        Some(form_body),
        proxy_cfg,
        None,
        false,
    )
    .await
    .map_err(|e| format!("换取 OAuth Token 失败: {}", e))?;

    if !(200..300).contains(&status) {
        return Err(format!(
            "换取 Token 返回 HTTP {}: {}",
            status,
            String::from_utf8_lossy(&bytes)
        ));
    }

    let tok_json: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let access_token = tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or("响应缺少 access_token")?
        .to_string();
    let expires_in = tok_json
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3500);
    if let Some(rt) = tok_json.get("refresh_token").and_then(|v| v.as_str()) {
        stored.refresh_token = Some(rt.to_string());
    }
    if stored.refresh_token.is_none() {
        return Err("未获取到 refresh_token，请在 Google 授权页允许离线访问后重试".into());
    }
    stored.access_token = Some(access_token.clone());
    stored.expires_at_unix = Utc::now().timestamp() + expires_in - 60;

    // Query user email for clean UI display
    let mut auth_headers = HashMap::new();
    auth_headers.insert(
        "Authorization".to_string(),
        format!("Bearer {}", access_token),
    );
    let about_url = format!("{}/about?fields=user(emailAddress)", google_drive_api_base());
    if let Ok((about_bytes, 200, _, _)) = fetch_bytes_with_smart_proxy(
        &about_url,
        "GET",
        &auth_headers,
        None,
        proxy_cfg,
        None,
        false,
    )
    .await
    {
        if let Ok(about_val) = serde_json::from_slice::<Value>(&about_bytes) {
            stored.user_email = about_val
                .pointer("/user/emailAddress")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
    }

    save_gdrive_auth(&stored)?;
    Ok(current_gdrive_status())
}

pub async fn ensure_valid_access_token(proxy_cfg: &ProxySettings) -> Result<String, String> {
    let mut stored = load_gdrive_auth();
    if stored.client_id.trim().is_empty() || stored.client_secret.trim().is_empty() {
        return Err("[DRIVE_OAUTH_NOT_BOUND] Google Drive 尚未配置 OAuth 客户端凭证 (请在 Gemini Sidecar「偏好设置 → 云盘中转」完成绑定，或改用本地路径附图)".into());
    }
    let refresh_token = stored
        .refresh_token
        .clone()
        .filter(|s| !s.trim().is_empty())
        .ok_or("[DRIVE_OAUTH_NOT_BOUND] Google Drive 尚未完成浏览器授权 (请在 Gemini Sidecar「偏好设置 → 云盘中转」点击授权，或改用本地路径附图)".to_string())?;

    let now = Utc::now().timestamp();
    if let Some(ref existing) = stored.access_token {
        if !existing.is_empty() && now < stored.expires_at_unix {
            return Ok(existing.clone());
        }
    }

    let form_body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        percent_encode(&stored.client_id),
        percent_encode(&stored.client_secret),
        percent_encode(&refresh_token)
    );
    let mut headers = HashMap::new();
    headers.insert(
        "Content-Type".to_string(),
        "application/x-www-form-urlencoded".to_string(),
    );

    let (bytes, status, _, _) = fetch_bytes_with_smart_proxy(
        &google_token_endpoint(),
        "POST",
        &headers,
        Some(form_body),
        proxy_cfg,
        None,
        false,
    )
    .await
    .map_err(|e| format!("刷新 Google Drive Token 失败: {}", e))?;

    if !(200..300).contains(&status) {
        return Err(format!(
            "刷新 Google Drive Token 返回 HTTP {}: {}",
            status,
            String::from_utf8_lossy(&bytes)
        ));
    }

    let tok_json: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let access_token = tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or("刷新响应缺少 access_token")?
        .to_string();
    let expires_in = tok_json
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3500);

    stored.access_token = Some(access_token.clone());
    stored.expires_at_unix = now + expires_in - 60;
    let _ = save_gdrive_auth(&stored);

    Ok(access_token)
}

#[derive(Debug, Clone)]
pub struct BatchDrivePullItem {
    pub file_id: String,
    pub dest_path: Option<String>,
    pub filename: Option<String>,
}

async fn fetch_drive_file_name(
    token: &str,
    file_id: &str,
    proxy_cfg: &ProxySettings,
) -> Option<String> {
    let mut headers = HashMap::new();
    headers.insert("Authorization".to_string(), format!("Bearer {}", token));
    let meta_url = format!(
        "{}/files/{}?fields=name&supportsAllDrives=true",
        google_drive_api_base(),
        percent_encode(file_id)
    );
    let Ok((bytes, status, _, _)) = fetch_bytes_with_smart_proxy(
        &meta_url,
        "GET",
        &headers,
        None,
        proxy_cfg,
        None,
        false,
    )
    .await
    else {
        return None;
    };
    if !(200..300).contains(&status) {
        return None;
    }
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    let raw_name = val.get("name")?.as_str()?.trim();
    if raw_name.is_empty() {
        return None;
    }
    let sanitized: String = raw_name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    Some(sanitized)
}

async fn pull_single_with_token(
    token: &str,
    clean_id: &str,
    target_path: &Path,
    extract_zip: bool,
    delete_after_pull: bool,
    proxy_cfg: &ProxySettings,
) -> Result<Value, String> {
    let mut headers = HashMap::new();
    headers.insert("Authorization".to_string(), format!("Bearer {}", token));

    let download_url = format!(
        "{}/files/{}?alt=media&supportsAllDrives=true",
        google_drive_api_base(),
        percent_encode(clean_id)
    );

    let (bytes, status, content_type, route_used) = fetch_bytes_with_smart_proxy(
        &download_url,
        "GET",
        &headers,
        None,
        proxy_cfg,
        None,
        false,
    )
    .await
    .map_err(|e| format!("下载云盘文件失败 ({}): {}", clean_id, e))?;

    if !(200..300).contains(&status) {
        return Err(format!(
            "Google Drive 下载 ({}) 返回 HTTP {}: {}",
            clean_id,
            status,
            String::from_utf8_lossy(&bytes)
        ));
    }
    if bytes.is_empty() {
        return Err(format!(
            "下载到的云盘文件 ({}) 为空 (0 bytes)，已中止写入并保留云盘原文件",
            clean_id
        ));
    }

    let byte_len = bytes.len();

    if extract_zip {
        fs::create_dir_all(target_path).map_err(|e| e.to_string())?;
        let tmp_zip = app_data_dir().join(format!("staging_{}.zip", clean_id));
        fs::write(&tmp_zip, &bytes).map_err(|e| e.to_string())?;

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            let ps_script = format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                tmp_zip.to_string_lossy().replace('\'', "''"),
                target_path.to_string_lossy().replace('\'', "''")
            );
            let out = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("调用解压失败: {}", e))?;
            let _ = fs::remove_file(&tmp_zip);
            if !out.status.success() {
                return Err(format!(
                    "解压 ZIP 失败: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        }
    } else {
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(target_path, &bytes).map_err(|e| e.to_string())?;
    }

    let mut deleted_from_drive = false;
    let mut delete_warning: Option<String> = None;
    if delete_after_pull {
        let del_url = format!(
            "{}/files/{}?supportsAllDrives=true",
            google_drive_api_base(),
            percent_encode(clean_id)
        );
        match fetch_bytes_with_smart_proxy(
            &del_url,
            "DELETE",
            &headers,
            None,
            proxy_cfg,
            None,
            false,
        )
        .await
        {
            Ok((_, del_status, _, _)) if (200..300).contains(&del_status) || del_status == 204 => {
                deleted_from_drive = true;
            }
            Ok((del_body, del_status, _, _)) => {
                delete_warning = Some(format!(
                    "HTTP {}: {}",
                    del_status,
                    String::from_utf8_lossy(&del_body)
                ));
            }
            Err(e) => {
                delete_warning = Some(e);
            }
        }
    }

    Ok(json!({
        "ok": true,
        "fileId": clean_id,
        "destPath": target_path.to_string_lossy(),
        "byteLength": byte_len,
        "contentType": content_type,
        "routeUsed": route_used,
        "extractedZip": extract_zip,
        "deletedFromDrive": deleted_from_drive,
        "deleteWarning": delete_warning,
    }))
}

pub async fn pull_private_drive_file(
    file_id: &str,
    dest_path: &str,
    extract_zip: bool,
    delete_after_pull: bool,
    proxy_cfg: &ProxySettings,
) -> Result<Value, String> {
    let clean_id = file_id.trim();
    if clean_id.is_empty() {
        return Err("Missing 'fileId'".into());
    }
    let clean_dest = dest_path.trim();
    if clean_dest.is_empty() {
        return Err("Missing 'destPath'".into());
    }

    let token = ensure_valid_access_token(proxy_cfg).await?;
    let target_path = PathBuf::from(clean_dest);
    pull_single_with_token(
        &token,
        clean_id,
        &target_path,
        extract_zip,
        delete_after_pull,
        proxy_cfg,
    )
    .await
}

pub async fn pull_private_drive_batch(
    items: Vec<BatchDrivePullItem>,
    dest_dir: Option<&str>,
    extract_zip: bool,
    delete_after_pull: bool,
    proxy_cfg: &ProxySettings,
) -> Result<Value, String> {
    if items.is_empty() {
        return Err("Batch 'fileIds' / 'items' array cannot be empty".into());
    }
    let token = std::sync::Arc::new(ensure_valid_access_token(proxy_cfg).await?);
    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    let base_dir_opt = dest_dir
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let mut tasks = Vec::with_capacity(items.len());
    for (idx, item) in items.into_iter().enumerate() {
        let token_c = std::sync::Arc::clone(&token);
        let sem_c = std::sync::Arc::clone(&semaphore);
        let proxy_c = proxy_cfg.clone();
        let base_c = base_dir_opt.clone();

        tasks.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await;
            let clean_id = item.file_id.trim().to_string();
            if clean_id.is_empty() {
                return (idx, json!({ "ok": false, "error": "Empty fileId in batch item" }));
            }

            let resolved_target = if let Some(dp) = item
                .dest_path
                .as_deref()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                PathBuf::from(dp)
            } else if let Some(dir) = base_c {
                if extract_zip {
                    dir
                } else {
                    let fname = match item
                        .filename
                        .as_deref()
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        Some(explicit) => explicit.to_string(),
                        None => fetch_drive_file_name(&token_c, &clean_id, &proxy_c)
                            .await
                            .unwrap_or_else(|| format!("{}.bin", clean_id)),
                    };
                    dir.join(fname)
                }
            } else {
                return (
                    idx,
                    json!({
                        "ok": false,
                        "fileId": clean_id,
                        "error": "Missing 'destDir' (or per-item 'destPath') for batch pull"
                    }),
                );
            };

            match pull_single_with_token(
                &token_c,
                &clean_id,
                &resolved_target,
                extract_zip,
                delete_after_pull,
                &proxy_c,
            )
            .await
            {
                Ok(val) => (idx, val),
                Err(err) => (
                    idx,
                    json!({
                        "ok": false,
                        "fileId": clean_id,
                        "destPath": resolved_target.to_string_lossy(),
                        "error": err,
                    }),
                ),
            }
        }));
    }

    let mut indexed_results = Vec::with_capacity(tasks.len());
    for handle in tasks {
        match handle.await {
            Ok(pair) => indexed_results.push(pair),
            Err(join_err) => indexed_results.push((
                usize::MAX,
                json!({ "ok": false, "error": join_err.to_string() }),
            )),
        }
    }
    indexed_results.sort_by_key(|(idx, _)| *idx);

    let results: Vec<Value> = indexed_results.into_iter().map(|(_, v)| v).collect();
    let succeeded = results
        .iter()
        .filter(|v| v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false))
        .count();
    let failed = results.len() - succeeded;

    Ok(json!({
        "ok": failed == 0,
        "count": results.len(),
        "succeeded": succeeded,
        "failed": failed,
        "results": results,
    }))
}

#[derive(Debug, Clone)]
pub struct BatchDrivePushItem {
    pub local_path: String,
    pub filename: Option<String>,
}

const STAGING_FOLDER_CACHE_TTL_SECS: i64 = 1800;
const STAGING_PRUNE_THROTTLE_SECS: i64 = 1800;
pub const DEFAULT_STAGING_PRUNE_HOURS: u64 = 24;

fn staging_folder_cache() -> &'static std::sync::Mutex<HashMap<String, (String, i64)>> {
    static FOLDER_CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<String, (String, i64)>>> =
        std::sync::OnceLock::new();
    FOLDER_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn staging_prune_last_run() -> &'static std::sync::Mutex<HashMap<String, i64>> {
    static PRUNE_LAST: std::sync::OnceLock<std::sync::Mutex<HashMap<String, i64>>> =
        std::sync::OnceLock::new();
    PRUNE_LAST.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn clear_staging_folder_cache(folder_name: Option<&str>) {
    if let Ok(mut guard) = staging_folder_cache().lock() {
        match folder_name {
            Some(name) => {
                guard.remove(name);
            }
            None => guard.clear(),
        }
    }
    if folder_name.is_none() {
        if let Ok(mut prune_guard) = staging_prune_last_run().lock() {
            prune_guard.clear();
        }
    }
}

pub fn build_staging_prune_query(folder_id: &str, cutoff_rfc3339: &str) -> Result<String, String> {
    let clean_id = folder_id.trim();
    if clean_id.len() < 8
        || !clean_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Invalid Drive staging folderId".into());
    }
    let clean_cutoff = cutoff_rfc3339.trim();
    if clean_cutoff.is_empty() || clean_cutoff.contains('\'') {
        return Err("Invalid RFC3339 cutoff timestamp".into());
    }
    Ok(format!(
        "'{}' in parents and mimeType != 'application/vnd.google-apps.folder' and trashed = false and modifiedTime < '{}'",
        clean_id, clean_cutoff
    ))
}

fn maybe_spawn_staging_ttl_sweep(
    token: String,
    folder_id: String,
    max_age_hours: u64,
    proxy_cfg: ProxySettings,
) {
    if max_age_hours == 0 {
        return;
    }
    let now_unix = Utc::now().timestamp();
    if let Ok(mut guard) = staging_prune_last_run().lock() {
        if let Some(&last_ts) = guard.get(&folder_id) {
            if now_unix - last_ts < STAGING_PRUNE_THROTTLE_SECS {
                return;
            }
        }
        guard.insert(folder_id.clone(), now_unix);
    } else {
        return;
    }

    tokio::spawn(async move {
        let clamped_hours = max_age_hours.min(24 * 365) as i64;
        let cutoff = (Utc::now() - chrono::Duration::hours(clamped_hours))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let Ok(q) = build_staging_prune_query(&folder_id, &cutoff) else {
            return;
        };
        let mut headers = HashMap::new();
        headers.insert("Authorization".to_string(), format!("Bearer {}", token));
        let list_url = format!(
            "{}/files?q={}&fields=files(id,name)&pageSize=40&supportsAllDrives=true&includeItemsFromAllDrives=true",
            google_drive_api_base(),
            percent_encode(&q)
        );
        let Ok((list_bytes, list_status, _, _)) = fetch_bytes_with_smart_proxy(
            &list_url,
            "GET",
            &headers,
            None,
            &proxy_cfg,
            None,
            false,
        )
        .await
        else {
            return;
        };
        if !(200..300).contains(&list_status) {
            return;
        }
        let Ok(parsed) = serde_json::from_slice::<Value>(&list_bytes) else {
            return;
        };
        let Some(files) = parsed.get("files").and_then(|v| v.as_array()) else {
            return;
        };
        for item in files {
            let Some(fid) = item
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            else {
                continue;
            };
            if !fid
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                continue;
            }
            let del_url = format!(
                "{}/files/{}?supportsAllDrives=true",
                google_drive_api_base(),
                fid
            );
            let _ = fetch_bytes_with_smart_proxy(
                &del_url,
                "DELETE",
                &headers,
                None,
                &proxy_cfg,
                None,
                false,
            )
            .await;
        }
    });
}

pub fn infer_drive_mime_type(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "json" => "application/json",
        "txt" | "log" | "md" | "csv" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub fn build_multipart_related_body(
    boundary: &str,
    metadata_json: &str,
    mime_type: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(metadata_json.len() + file_bytes.len() + 256);
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.extend_from_slice(metadata_json.as_bytes());
    body.extend_from_slice(format!("\r\n--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", mime_type).as_bytes());
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
    body
}

async fn ensure_staging_folder_id(
    token: &str,
    folder_name: &str,
    proxy_cfg: &ProxySettings,
) -> Result<String, String> {
    let clean_folder = {
        let trimmed = folder_name.trim();
        if trimmed.is_empty() {
            "_gemini_staging"
        } else {
            trimmed
        }
    };

    let now_unix = Utc::now().timestamp();
    if let Ok(guard) = staging_folder_cache().lock() {
        if let Some((cached_id, cached_at)) = guard.get(clean_folder) {
            if now_unix - *cached_at < STAGING_FOLDER_CACHE_TTL_SECS {
                return Ok(cached_id.clone());
            }
        }
    }

    let mut headers = HashMap::new();
    headers.insert("Authorization".to_string(), format!("Bearer {}", token));

    let escaped_q_name = clean_folder.replace('\\', "\\\\").replace('\'', "\\'");
    let q = format!(
        "name = '{}' and mimeType = 'application/vnd.google-apps.folder' and trashed = false",
        escaped_q_name
    );
    let list_url = format!(
        "{}/files?q={}&fields=files(id,name)&pageSize=1&supportsAllDrives=true&includeItemsFromAllDrives=true",
        google_drive_api_base(),
        percent_encode(&q)
    );

    let (list_bytes, list_status, _, _) = fetch_bytes_with_smart_proxy(
        &list_url,
        "GET",
        &headers,
        None,
        proxy_cfg,
        None,
        false,
    )
    .await
    .map_err(|e| format!("查询云盘中转目录 '{}' 失败: {}", clean_folder, e))?;

    if !(200..300).contains(&list_status) {
        return Err(format!(
            "查询云盘中转目录 '{}' 返回 HTTP {}: {}",
            clean_folder,
            list_status,
            String::from_utf8_lossy(&list_bytes)
        ));
    }

    if let Ok(list_val) = serde_json::from_slice::<Value>(&list_bytes) {
        if let Some(existing_id) = list_val
            .get("files")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|f| f.get("id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            if let Ok(mut guard) = staging_folder_cache().lock() {
                guard.insert(clean_folder.to_string(), (existing_id.to_string(), now_unix));
            }
            return Ok(existing_id.to_string());
        }
    }

    // Create private folder in Drive (never calls permissions.create, keeping 100% private access)
    let mut create_headers = headers;
    create_headers.insert(
        "Content-Type".to_string(),
        "application/json; charset=UTF-8".to_string(),
    );
    let create_url = format!(
        "{}/files?fields=id,name&supportsAllDrives=true",
        google_drive_api_base()
    );
    let create_body = json!({
        "name": clean_folder,
        "mimeType": "application/vnd.google-apps.folder"
    })
    .to_string();

    let (create_bytes, create_status, _, _) = fetch_bytes_with_smart_proxy(
        &create_url,
        "POST",
        &create_headers,
        Some(create_body),
        proxy_cfg,
        None,
        false,
    )
    .await
    .map_err(|e| format!("创建云盘私有中转目录 '{}' 失败: {}", clean_folder, e))?;

    if !(200..300).contains(&create_status) {
        return Err(format!(
            "创建云盘私有中转目录 '{}' 返回 HTTP {}: {}",
            clean_folder,
            create_status,
            String::from_utf8_lossy(&create_bytes)
        ));
    }

    let created_val: Value =
        serde_json::from_slice(&create_bytes).map_err(|e| e.to_string())?;
    let new_id = created_val
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("创建云盘目录 '{}' 响应缺少 id", clean_folder))?
        .to_string();

    if let Ok(mut guard) = staging_folder_cache().lock() {
        guard.insert(clean_folder.to_string(), (new_id.clone(), now_unix));
    }
    Ok(new_id)
}

async fn upload_bytes_to_drive_folder(
    token: &str,
    folder_id: &str,
    drive_filename: &str,
    mime_type: &str,
    file_bytes: &[u8],
    proxy_cfg: &ProxySettings,
) -> Result<(Vec<u8>, u16, String), String> {
    let boundary = format!("gsc_mp_{}", uuid::Uuid::new_v4().simple());
    let meta_json = json!({
        "name": drive_filename,
        "parents": [folder_id]
    })
    .to_string();
    let multipart_body = build_multipart_related_body(&boundary, &meta_json, mime_type, file_bytes);

    let mut headers = HashMap::new();
    headers.insert("Authorization".to_string(), format!("Bearer {}", token));
    headers.insert(
        "Content-Type".to_string(),
        format!("multipart/related; boundary={}", boundary),
    );

    let upload_url = format!(
        "{}/files?uploadType=multipart&fields=id,name,mimeType,size&supportsAllDrives=true",
        google_drive_upload_base()
    );

    let (resp_bytes, status, _, route_used) = fetch_raw_with_smart_proxy(
        &upload_url,
        "POST",
        &headers,
        Some(multipart_body),
        proxy_cfg,
        None,
        false,
    )
    .await
    .map_err(|e| format!("上传文件 '{}' 至云盘失败: {}", drive_filename, e))?;

    Ok((resp_bytes, status, route_used))
}

#[allow(clippy::too_many_arguments)]
async fn push_single_with_token(
    token: &str,
    source_path: &Path,
    custom_filename: Option<&str>,
    folder_name: &str,
    initial_folder_id: &str,
    delete_local: bool,
    proxy_cfg: &ProxySettings,
) -> Result<Value, String> {
    if !source_path.exists() {
        return Err(format!(
            "本地待上传文件不存在: {}",
            source_path.to_string_lossy()
        ));
    }
    let file_bytes = fs::read(source_path)
        .map_err(|e| format!("读取本地文件 '{}' 失败: {}", source_path.to_string_lossy(), e))?;
    if file_bytes.is_empty() {
        return Err(format!(
            "本地文件 '{}' 为空 (0 bytes)，已中止上传",
            source_path.to_string_lossy()
        ));
    }

    let drive_filename = custom_filename
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            source_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "artifact.bin".to_string());
    let mime_type = infer_drive_mime_type(&drive_filename);

    let mut active_folder_id = initial_folder_id.to_string();
    let (mut resp_bytes, mut status, mut route_used) = upload_bytes_to_drive_folder(
        token,
        &active_folder_id,
        &drive_filename,
        mime_type,
        &file_bytes,
        proxy_cfg,
    )
    .await?;

    // If cached folder was deleted externally in Drive UI, refresh folder cache and retry once
    if status == 404 {
        clear_staging_folder_cache(Some(folder_name.trim()));
        active_folder_id = ensure_staging_folder_id(token, folder_name, proxy_cfg).await?;
        let retry = upload_bytes_to_drive_folder(
            token,
            &active_folder_id,
            &drive_filename,
            mime_type,
            &file_bytes,
            proxy_cfg,
        )
        .await?;
        resp_bytes = retry.0;
        status = retry.1;
        route_used = retry.2;
    }

    if !(200..300).contains(&status) {
        return Err(format!(
            "Google Drive 上传 '{}' 返回 HTTP {}: {}",
            drive_filename,
            status,
            String::from_utf8_lossy(&resp_bytes)
        ));
    }

    let parsed: Value = serde_json::from_slice(&resp_bytes)
        .map_err(|e| format!("解析 Google Drive 上传响应失败: {}", e))?;
    let file_id = parsed
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or("Google Drive 上传响应缺少 fileId")?
        .to_string();
    let returned_name = parsed
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&drive_filename)
        .to_string();
    let returned_mime = parsed
        .get("mimeType")
        .and_then(|v| v.as_str())
        .unwrap_or(mime_type)
        .to_string();

    let mut deleted_local = false;
    if delete_local && fs::remove_file(source_path).is_ok() {
        deleted_local = true;
    }

    Ok(json!({
        "ok": true,
        "fileId": file_id,
        "filename": returned_name,
        "localPath": source_path.to_string_lossy(),
        "mimeType": returned_mime,
        "byteLength": file_bytes.len(),
        "stagingFolder": if folder_name.trim().is_empty() { "_gemini_staging" } else { folder_name.trim() },
        "stagingFolderId": active_folder_id,
        "routeUsed": route_used,
        "deletedLocal": deleted_local,
    }))
}

pub async fn push_private_drive_file(
    local_path: &str,
    custom_filename: Option<&str>,
    folder_name: &str,
    delete_local: bool,
    prune_older_than_hours: u64,
    proxy_cfg: &ProxySettings,
) -> Result<Value, String> {
    let clean_path = local_path.trim();
    if clean_path.is_empty() {
        return Err("Missing 'localPath'".into());
    }
    let token = ensure_valid_access_token(proxy_cfg).await?;
    let folder_id = ensure_staging_folder_id(&token, folder_name, proxy_cfg).await?;
    let source_path = PathBuf::from(clean_path);
    let out = push_single_with_token(
        &token,
        &source_path,
        custom_filename,
        folder_name,
        &folder_id,
        delete_local,
        proxy_cfg,
    )
    .await?;
    let effective_folder_id = out
        .get("stagingFolderId")
        .and_then(|v| v.as_str())
        .unwrap_or(&folder_id)
        .to_string();
    maybe_spawn_staging_ttl_sweep(
        token,
        effective_folder_id,
        prune_older_than_hours,
        proxy_cfg.clone(),
    );
    Ok(out)
}

pub async fn push_private_drive_batch(
    items: Vec<BatchDrivePushItem>,
    folder_name: &str,
    delete_local: bool,
    prune_older_than_hours: u64,
    proxy_cfg: &ProxySettings,
) -> Result<Value, String> {
    if items.is_empty() {
        return Err("Batch 'localPaths' / 'items' array cannot be empty".into());
    }
    let token = std::sync::Arc::new(ensure_valid_access_token(proxy_cfg).await?);
    let folder_id = std::sync::Arc::new(
        ensure_staging_folder_id(&token, folder_name, proxy_cfg).await?,
    );
    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    let folder_name_owned = folder_name.to_string();

    let mut tasks = Vec::with_capacity(items.len());
    for (idx, item) in items.into_iter().enumerate() {
        let token_c = std::sync::Arc::clone(&token);
        let folder_id_c = std::sync::Arc::clone(&folder_id);
        let sem_c = std::sync::Arc::clone(&semaphore);
        let proxy_c = proxy_cfg.clone();
        let folder_name_c = folder_name_owned.clone();

        tasks.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await;
            let clean_lp = item.local_path.trim().to_string();
            if clean_lp.is_empty() {
                return (
                    idx,
                    json!({ "ok": false, "error": "Empty localPath in batch item" }),
                );
            }
            let src = PathBuf::from(&clean_lp);
            match push_single_with_token(
                &token_c,
                &src,
                item.filename.as_deref(),
                &folder_name_c,
                &folder_id_c,
                delete_local,
                &proxy_c,
            )
            .await
            {
                Ok(val) => (idx, val),
                Err(err) => (
                    idx,
                    json!({
                        "ok": false,
                        "localPath": clean_lp,
                        "error": err,
                    }),
                ),
            }
        }));
    }

    let mut indexed_results = Vec::with_capacity(tasks.len());
    for handle in tasks {
        match handle.await {
            Ok(pair) => indexed_results.push(pair),
            Err(join_err) => indexed_results.push((
                usize::MAX,
                json!({ "ok": false, "error": join_err.to_string() }),
            )),
        }
    }
    indexed_results.sort_by_key(|(idx, _)| *idx);

    let results: Vec<Value> = indexed_results.into_iter().map(|(_, v)| v).collect();
    let succeeded = results
        .iter()
        .filter(|v| v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false))
        .count();
    let failed = results.len() - succeeded;

    if succeeded > 0 {
        maybe_spawn_staging_ttl_sweep(
            token.as_ref().clone(),
            folder_id.as_ref().clone(),
            prune_older_than_hours,
            proxy_cfg.clone(),
        );
    }

    Ok(json!({
        "ok": failed == 0,
        "count": results.len(),
        "succeeded": succeeded,
        "failed": failed,
        "stagingFolderId": folder_id.as_str(),
        "results": results,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_infer_drive_mime_type() {
        assert_eq!(infer_drive_mime_type("capture.PNG"), "image/png");
        assert_eq!(infer_drive_mime_type("photo.jpeg"), "image/jpeg");
        assert_eq!(infer_drive_mime_type("sprite.webp"), "image/webp");
        assert_eq!(infer_drive_mime_type("archive.zip"), "application/zip");
        assert_eq!(infer_drive_mime_type("raw.custom"), "application/octet-stream");
    }

    #[test]
    fn test_build_multipart_related_body_preserves_binary_bytes() {
        let png_sample: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x01\xfe\xff";
        let meta = "{\"name\":\"shot.png\",\"parents\":[\"fld_123\"]}";
        let body = build_multipart_related_body("bnd_test", meta, "image/png", png_sample);

        assert!(body.starts_with(b"--bnd_test\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n"));
        assert!(body.ends_with(b"\r\n--bnd_test--\r\n"));
        assert!(body
            .windows(png_sample.len())
            .any(|window| window == png_sample));
    }

    #[test]
    fn test_build_staging_prune_query_strictly_scoped_to_folder() {
        let q = build_staging_prune_query("1AbC_dEf-987654321", "2026-12-26T00:00:00Z").unwrap();
        assert!(q.starts_with("'1AbC_dEf-987654321' in parents and "));
        assert!(q.contains("mimeType != 'application/vnd.google-apps.folder'"));
        assert!(q.contains("modifiedTime < '2026-12-26T00:00:00Z'"));

        assert!(build_staging_prune_query("short", "2026-12-26T00:00:00Z").is_err());
        assert!(build_staging_prune_query("bad' or true", "2026-12-26T00:00:00Z").is_err());
        assert!(build_staging_prune_query("1AbC_dEf-987654321", "bad'time").is_err());
    }

    #[tokio::test]
    #[ignore]
    async fn test_live_push_drive_smoke() {
        let Ok(target_path) = std::env::var("GSC_TEST_PUSH_PATH") else {
            return;
        };
        let delete_local = std::env::var("GSC_TEST_DELETE_LOCAL")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let settings = crate::config::load_settings();
        let res = push_private_drive_file(
            &target_path,
            None,
            "_gemini_staging",
            delete_local,
            DEFAULT_STAGING_PRUNE_HOURS,
            &settings.proxy,
        )
        .await
        .expect("push_private_drive_file live smoke test failed");
        println!("LIVE_PUSH_RESULT={}", serde_json::to_string(&res).unwrap());
        assert_eq!(res.get("ok").and_then(|v| v.as_bool()), Some(true));
        assert!(!res
            .get("fileId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty());
    }
}
