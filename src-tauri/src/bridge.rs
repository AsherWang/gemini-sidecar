use crate::config::real_user_home;
use crate::models::BridgeTargetStatus;
use crate::SidecarHub;
use base64::Engine;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

const GSC_PS1_SCRIPT: &str = r#"param(
    [Parameter(Position = 0)]
    [string]$Action = "brief",

    [Parameter(Position = 1)]
    [string]$Server = "",

    [Parameter(Position = 2)]
    [string]$Tool = "",

    [Parameter(Position = 3)]
    [string]$ArgsJson = "{}",

    [int]$TimeoutSec = 90,
    [switch]$Raw
)

$ErrorActionPreference = "Stop"
[Console]::InputEncoding = [System.Text.Encoding]::UTF8
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

$sidecarDir = $PSScriptRoot
$reqDir = Join-Path $sidecarDir "requests"
$respDir = Join-Path $sidecarDir "responses"
$heartbeatPath = Join-Path $sidecarDir "heartbeat.json"

function Read-TextWithRetry([string]$Path, [int]$MaxAttempts = 12) {
    $delayMs = 12
    for ($i = 1; $i -le $MaxAttempts; $i++) {
        try {
            return [System.IO.File]::ReadAllText($Path, $utf8NoBom)
        } catch {
            if ($i -eq $MaxAttempts) { throw }
            Start-Sleep -Milliseconds $delayMs
            $delayMs = [Math]::Min($delayMs * 2, 200)
        }
    }
}

if (-not (Test-Path $heartbeatPath)) {
    throw "Gemini Sidecar is NOT running (heartbeat.json missing in $sidecarDir). Launch Gemini Sidecar on the host desktop first."
}
$hb = (Read-TextWithRetry $heartbeatPath) | ConvertFrom-Json
$nowMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$ageSec = [Math]::Round(($nowMs - [double]$hb.updatedAtMs) / 1000, 1)
if ($ageSec -gt 20) {
    throw "Gemini Sidecar heartbeat is stale (${ageSec}s old, PID $($hb.pid)). Please open or restart Gemini Sidecar."
}

$parsedArgs = @{}
if ($Action -eq "call" -and -not [string]::IsNullOrWhiteSpace($ArgsJson)) {
    $trimmed = $ArgsJson.Trim()
    if ($trimmed -eq "-") {
        $stdinText = [Console]::In.ReadToEnd().TrimStart([char]0xFEFF).Trim()
        if ($stdinText) { $parsedArgs = $stdinText | ConvertFrom-Json }
    } elseif ($trimmed.StartsWith("@")) {
        $argFile = $trimmed.Substring(1)
        if (-not (Test-Path $argFile)) { throw "Arguments file not found: $argFile" }
        $rawArgs = (Read-TextWithRetry (Resolve-Path $argFile).Path).TrimStart([char]0xFEFF)
        $parsedArgs = $rawArgs | ConvertFrom-Json
    } else {
        $parsedArgs = $trimmed | ConvertFrom-Json
    }
}

$reqId = "gsc_$([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())_$([guid]::NewGuid().ToString('N').Substring(0, 8))"
$payloadObj = [ordered]@{
    id           = $reqId
    action       = $Action
    server       = $Server
    tool         = $Tool
    arguments    = $parsedArgs
    timeoutMs    = ($TimeoutSec * 1000)
    raw          = [bool]$Raw
    workspaceDir = [string]$env:GEMINI_WORKSPACE_DIR
}

if (-not (Test-Path $reqDir))  { New-Item -ItemType Directory -Path $reqDir -Force | Out-Null }
if (-not (Test-Path $respDir)) { New-Item -ItemType Directory -Path $respDir -Force | Out-Null }

$tmpFile = Join-Path $reqDir "$reqId.tmp"
$reqFile = Join-Path $reqDir "$reqId.json"
$respFile = Join-Path $respDir "$reqId.json"

$jsonText = $payloadObj | ConvertTo-Json -Depth 25 -Compress
[System.IO.File]::WriteAllText($tmpFile, $jsonText, $utf8NoBom)
Move-Item -Path $tmpFile -Destination $reqFile -Force

$deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSec + 4)
while ([DateTime]::UtcNow -lt $deadline) {
    if (Test-Path $respFile) {
        $respText = Read-TextWithRetry $respFile
        Remove-Item -Path $respFile -Force -ErrorAction SilentlyContinue
        $respObj = $respText | ConvertFrom-Json
        if ($Raw) {
            Write-Output $respText
            if (-not $respObj.ok) {
                $global:LASTEXITCODE = 1
                exit 1
            }
            $global:LASTEXITCODE = 0
            exit 0
        }
        if (-not $respObj.ok) {
            $global:LASTEXITCODE = 1
            $errMsg = if ($null -ne $respObj.displayText -and -not [string]::IsNullOrWhiteSpace([string]$respObj.displayText)) {
                [string]$respObj.displayText
            } elseif ($null -ne $respObj.error) {
                "ERROR: $([string]$respObj.error)"
            } else {
                $respText
            }
            throw $errMsg
        }
        $global:LASTEXITCODE = 0
        if ($null -ne $respObj.displayText) {
            Write-Output ([string]$respObj.displayText)
        } else {
            Write-Output $respText
        }
        exit 0
    }
    Start-Sleep -Milliseconds 25
}

Remove-Item -Path $reqFile -Force -ErrorAction SilentlyContinue
throw "Timed out waiting for Gemini Sidecar response ($reqId) after $TimeoutSec seconds."
"#;

pub fn discover_sandbox_users() -> Vec<BridgeTargetStatus> {
    let users_root = real_user_home().join(".gemini").join("users");
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(&users_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let user_id = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("user")
                .to_string();
            let sidecar_dir = path.join("sidecar");
            let script_path = sidecar_dir.join("gsc.ps1");
            let requests_dir = sidecar_dir.join("requests");
            out.push(BridgeTargetStatus {
                user_id,
                sandbox_home: path.to_string_lossy().to_string(),
                script_path: script_path.to_string_lossy().to_string(),
                installed: script_path.is_file(),
                requests_dir: requests_dir.to_string_lossy().to_string(),
            });
        }
    }
    out.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    out
}

pub fn inject_bridges() -> Result<Vec<BridgeTargetStatus>, String> {
    let targets = discover_sandbox_users();
    for t in &targets {
        let sidecar_dir = PathBuf::from(&t.sandbox_home).join("sidecar");
        fs::create_dir_all(sidecar_dir.join("requests")).map_err(|e| e.to_string())?;
        fs::create_dir_all(sidecar_dir.join("responses")).map_err(|e| e.to_string())?;
        fs::create_dir_all(sidecar_dir.join("artifacts")).map_err(|e| e.to_string())?;
        fs::write(sidecar_dir.join("gsc.ps1"), GSC_PS1_SCRIPT.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    write_heartbeats();
    Ok(discover_sandbox_users())
}

pub fn write_heartbeats() {
    let now_ms = Utc::now().timestamp_millis();
    let payload = json!({
        "pid": std::process::id(),
        "version": env!("CARGO_PKG_VERSION"),
        "updatedAt": Utc::now().to_rfc3339(),
        "updatedAtMs": now_ms
    });
    let Ok(bytes) = serde_json::to_vec_pretty(&payload) else {
        return;
    };
    for t in discover_sandbox_users() {
        let sidecar_dir = PathBuf::from(&t.sandbox_home).join("sidecar");
        if !sidecar_dir.is_dir() {
            continue;
        }
        let hb_path = sidecar_dir.join("heartbeat.json");
        let tmp_path = sidecar_dir.join("heartbeat.tmp");
        if fs::write(&tmp_path, &bytes).is_ok() {
            let _ = fs::rename(&tmp_path, &hb_path);
        }
    }
}

pub fn start_ipc_background_loop(hub: Arc<SidecarHub>) {
    let in_flight: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));

    // Startup 7-day TTL cleanup for temporary artifacts (delayed 5s so cold launch stays instant)
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let _ = cleanup_expired_artifacts(7);
    });

    // Heartbeat & stale response janitor every 3s
    tokio::spawn(async move {
        let mut tick = 0u64;
        loop {
            write_heartbeats();
            tick += 1;
            if tick % 20 == 0 {
                cleanup_stale_responses();
            }
            if tick % 14_400 == 0 {
                let _ = cleanup_expired_artifacts(7);
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    });

    // High-frequency request scanner (80ms) with NTFS lock-safe backoff
    tokio::spawn(async move {
        loop {
            let targets = discover_sandbox_users();
            for t in targets {
                let req_dir = PathBuf::from(&t.requests_dir);
                let Ok(entries) = fs::read_dir(&req_dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if !fname.ends_with(".json") || fname.ends_with(".tmp") {
                        continue;
                    }
                    let key = path.to_string_lossy().to_string();
                    {
                        let mut guard = in_flight.lock().await;
                        if guard.contains(&key) {
                            continue;
                        }
                        guard.insert(key.clone());
                    }

                    let hub_c = Arc::clone(&hub);
                    let in_flight_c = Arc::clone(&in_flight);
                    let sandbox_home = PathBuf::from(&t.sandbox_home);
                    tokio::spawn(async move {
                        process_single_ipc_file(&hub_c, &sandbox_home, &path).await;
                        in_flight_c.lock().await.remove(&key);
                    });
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        }
    });
}

async fn read_and_remove_with_backoff(path: &Path) -> Option<String> {
    let mut delay_ms = 12u64;
    for attempt in 1..=12 {
        match fs::read_to_string(path) {
            Ok(raw) => {
                for _ in 0..5 {
                    if fs::remove_file(path).is_ok() || !path.exists() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                return Some(raw);
            }
            Err(_) if attempt < 12 => {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                delay_ms = (delay_ms * 2).min(180);
            }
            Err(_) => return None,
        }
    }
    None
}

async fn process_single_ipc_file(hub: &Arc<SidecarHub>, sandbox_home: &Path, req_path: &Path) {
    let Some(raw) = read_and_remove_with_backoff(req_path).await else {
        return;
    };
    let trimmed = raw.trim_start_matches('\u{feff}');
    let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
        return;
    };

    let req_id = req
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            req_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("req")
                .to_string()
        });

    let action = req
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("brief");
    let server = req.get("server").and_then(|v| v.as_str()).unwrap_or("");
    let tool = req.get("tool").and_then(|v| v.as_str()).unwrap_or("");
    let arguments = req
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let timeout_ms = req
        .get("timeoutMs")
        .and_then(|v| v.as_u64())
        .unwrap_or(90_000);
    let workspace_dir = req
        .get("workspaceDir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| sandbox_home.join("sidecar").join("artifacts"));

    let spill_dir = workspace_dir.join("sidecar-artifacts");
    let spill_threshold = hub.settings.lock().await.spill_threshold_chars;
    let started = std::time::Instant::now();

    let outcome: Result<(Value, String), String> = match action {
        "brief" => {
            let text = hub.build_brief_markdown().await;
            Ok((json!({ "brief": text }), text))
        }
        "status" => {
            let statuses = hub.all_server_statuses().await;
            let text = serde_json::to_string_pretty(&statuses).unwrap_or_default();
            Ok((json!({ "servers": statuses }), text))
        }
        "logs" => {
            let limit: usize = tool
                .parse::<usize>()
                .ok()
                .filter(|&n| n > 0)
                .unwrap_or(25)
                .min(200);
            let server_filter = server.trim();
            let filtered: Vec<_> = {
                let guard = hub.call_logs.lock().await;
                guard
                    .iter()
                    .filter(|entry| {
                        server_filter.is_empty()
                            || server_filter == "*"
                            || entry.server.eq_ignore_ascii_case(server_filter)
                    })
                    .take(limit)
                    .cloned()
                    .collect()
            };
            let text = serde_json::to_string_pretty(&filtered).unwrap_or_default();
            Ok((json!({ "logs": filtered }), text))
        }
        "tools" => match hub.get_server_tools(server).await {
            Ok(tools) => {
                let compact: Vec<Value> = tools
                    .iter()
                    .map(|t| json!({ "name": t.name, "description": t.description }))
                    .collect();
                let text = serde_json::to_string_pretty(&compact).unwrap_or_default();
                Ok((json!({ "server": server, "tools": compact }), text))
            }
            Err(e) => Err(e),
        },
        "schema" => match hub.get_tool_schema(server, tool).await {
            Ok(schema) => {
                let text = serde_json::to_string_pretty(&schema).unwrap_or_default();
                Ok((json!({ "server": server, "tool": schema }), text))
            }
            Err(e) => Err(e),
        },
        "restart" => match hub.restart_server(server).await {
            Ok(st) => {
                let msg = format!("Restarted '{}' ({} tools)", st.name, st.tool_count);
                Ok((json!({ "status": st }), msg))
            }
            Err(e) => Err(e),
        },
        "reload" => {
            hub.reload_from_disk().await;
            Ok((json!({ "reloaded": true }), "Reloaded Gemini Sidecar config".to_string()))
        }
        "call" => {
            match hub
                .invoke_tool("gemini-ipc", server, tool, arguments, timeout_ms, Some(&spill_dir), spill_threshold)
                .await
            {
                Ok((raw_val, display, _spilled)) => Ok((raw_val, display)),
                Err(e) => Err(e),
            }
        }
        other => Err(format!(
            "Unsupported action '{}'. Supported: brief, status, logs, tools, schema, call, restart, reload",
            other
        )),
    };

    let duration_ms = started.elapsed().as_millis() as u64;
    let resp_payload = match outcome {
        Ok((result_val, display_text)) => json!({
            "ok": true,
            "id": req_id,
            "durationMs": duration_ms,
            "displayText": display_text,
            "result": result_val
        }),
        Err(err_msg) => json!({
            "ok": false,
            "id": req_id,
            "durationMs": duration_ms,
            "displayText": format!("ERROR: {}", err_msg),
            "error": err_msg
        }),
    };

    let resp_dir = sandbox_home.join("sidecar").join("responses");
    let _ = fs::create_dir_all(&resp_dir);
    let tmp_resp = resp_dir.join(format!("{}.tmp", req_id));
    let final_resp = resp_dir.join(format!("{}.json", req_id));
    if let Ok(bytes) = serde_json::to_vec_pretty(&resp_payload) {
        if fs::write(&tmp_resp, &bytes).is_ok() {
            let _ = fs::rename(&tmp_resp, &final_resp);
        }
    }

    if matches!(action, "call" | "restart" | "reload" | "brief") {
        hub.emit_state_changed();
    }
}

/// Unwraps MCP `content[]` blocks (or raw JSON value), decoding `image` Base64 blocks to disk
/// and spilling text blocks larger than `spill_threshold_chars` into local artifact files.
pub fn unwrap_and_spill_response(
    raw: &Value,
    spill_dir: Option<&Path>,
    spill_threshold_chars: usize,
) -> (String, Vec<String>) {
    let mut parts: Vec<String> = Vec::new();
    let mut spilled_files: Vec<String> = Vec::new();
    let ts = Utc::now().timestamp_millis();

    if let Some(content_arr) = raw.get("content").and_then(|v| v.as_array()) {
        for (idx, item) in content_arr.iter().enumerate() {
            let block_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("text");
            if block_type == "image" {
                if let (Some(b64), Some(dir)) = (item.get("data").and_then(|v| v.as_str()), spill_dir)
                {
                    let mime = item
                        .get("mimeType")
                        .and_then(|v| v.as_str())
                        .unwrap_or("image/png");
                    let ext = match mime {
                        "image/jpeg" | "image/jpg" => "jpg",
                        "image/webp" => "webp",
                        "image/gif" => "gif",
                        _ => "png",
                    };
                    if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64.trim())
                    {
                        let _ = fs::create_dir_all(dir);
                        let file_path = dir.join(format!("mcp_img_{}_{}.{}", ts, idx, ext));
                        if fs::write(&file_path, &decoded).is_ok() {
                            let path_str = file_path.to_string_lossy().to_string();
                            spilled_files.push(path_str.clone());
                            parts.push(format!(
                                "[Saved MCP image ({}, {} bytes): {}]",
                                mime,
                                decoded.len(),
                                path_str
                            ));
                            continue;
                        }
                    }
                }
                parts.push("[MCP image block received]".to_string());
            } else if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                parts.push(spill_large_text(
                    text,
                    spill_dir,
                    spill_threshold_chars,
                    ts,
                    idx,
                    &mut spilled_files,
                ));
            } else {
                let s = serde_json::to_string_pretty(item).unwrap_or_default();
                parts.push(spill_large_text(
                    &s,
                    spill_dir,
                    spill_threshold_chars,
                    ts,
                    idx,
                    &mut spilled_files,
                ));
            }
        }
        return (parts.join("\n"), spilled_files);
    }

    let serialized = serde_json::to_string_pretty(raw).unwrap_or_default();
    let display = spill_large_text(
        &serialized,
        spill_dir,
        spill_threshold_chars,
        ts,
        0,
        &mut spilled_files,
    );
    (display, spilled_files)
}

fn spill_large_text(
    text: &str,
    spill_dir: Option<&Path>,
    threshold: usize,
    ts: i64,
    idx: usize,
    spilled_files: &mut Vec<String>,
) -> String {
    let char_count = text.chars().count();
    if char_count <= threshold.max(4096) {
        return text.to_string();
    }
    if let Some(dir) = spill_dir {
        let _ = fs::create_dir_all(dir);
        let file_path = dir.join(format!("mcp_output_{}_{}.txt", ts, idx));
        if fs::write(&file_path, text.as_bytes()).is_ok() {
            let path_str = file_path.to_string_lossy().to_string();
            spilled_files.push(path_str.clone());
            let head: String = text.chars().take(3500).collect();
            let tail: String = text
                .chars()
                .rev()
                .take(1500)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            return format!(
                "{}\n\n... [Spilled {} total chars to file: {}] ...\n\n{}",
                head, char_count, path_str, tail
            );
        }
    }
    text.to_string()
}

fn cleanup_stale_responses() {
    let cutoff = std::time::SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(300))
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    for t in discover_sandbox_users() {
        let resp_dir = PathBuf::from(&t.sandbox_home).join("sidecar").join("responses");
        let Ok(entries) = fs::read_dir(&resp_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if let Ok(mtime) = meta.modified() {
                    if mtime < cutoff {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }
}

pub fn cleanup_expired_artifacts_in_dirs(
    artifact_dirs: &[PathBuf],
    ttl: std::time::Duration,
) -> usize {
    let cutoff = std::time::SystemTime::now()
        .checked_sub(ttl)
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    let mut removed = 0usize;

    for dir in artifact_dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if let Ok(mtime) = meta.modified() {
                if mtime < cutoff && fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    removed
}

/// Purges temporary `playground-artifacts`, `sidecar-artifacts`, and orphaned `staging_*.zip`
/// files older than `ttl_days` across AppData and `~/.gemini` task workspaces.
pub fn cleanup_expired_artifacts(ttl_days: u64) -> usize {
    let ttl = std::time::Duration::from_secs(ttl_days.max(1) * 86_400);
    let app_dir = crate::config::app_data_dir();
    let mut dirs: Vec<PathBuf> = vec![app_dir.join("playground-artifacts")];

    for t in discover_sandbox_users() {
        let sidecar_art = PathBuf::from(&t.sandbox_home).join("sidecar").join("artifacts");
        dirs.push(sidecar_art.join("sidecar-artifacts"));
        dirs.push(sidecar_art);
    }

    let tasks_root = real_user_home().join(".gemini").join("tasks");
    if let Ok(user_entries) = fs::read_dir(&tasks_root) {
        for u in user_entries.flatten() {
            if !u.path().is_dir() {
                continue;
            }
            if let Ok(conv_entries) = fs::read_dir(u.path()) {
                for c in conv_entries.flatten() {
                    let art = c.path().join("sidecar-artifacts");
                    if art.is_dir() {
                        dirs.push(art);
                    }
                }
            }
        }
    }

    let mut removed = cleanup_expired_artifacts_in_dirs(&dirs, ttl);

    // Also purge any leftover staging_*.zip older than 24h in AppData
    let zip_cutoff = std::time::SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(86_400))
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    if let Ok(entries) = fs::read_dir(&app_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let s = fname.to_string_lossy();
            if s.starts_with("staging_") && s.ends_with(".zip") {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(mtime) = meta.modified() {
                        if mtime < zip_cutoff && fs::remove_file(entry.path()).is_ok() {
                            removed += 1;
                        }
                    }
                }
            }
        }
    }

    removed
}

/// Generates a one-time, zero-maintenance Skill bootstrap prompt that the user can paste into Gemini App.
/// Because the skill delegates discovery to `gsc.ps1 brief` and `gsc.ps1 schema`, adding or removing
/// MCP servers in Gemini Sidecar GUI never requires editing `SKILL.md` again.
pub fn generate_skill_bootstrap_prompt() -> String {
    r#"请帮我创建或更新一个名为 `gemini-sidecar` 的自定义技能（Skill），内容严格如下：

```markdown
---
name: gemini-sidecar
description: Invoke out-of-sandbox local MCP servers, language-agnostic Git (`core-git`), stateful DevServers & host builds (`core-devserver`), and proxy-aware downloads (`core-net`) on Windows via Gemini Sidecar (`$env:HOME\sidecar\gsc.ps1`) with `RequiresNetworkAccess: false` and zero approval popups.
---
# Gemini Sidecar (`gsc.ps1`)

Use Gemini Sidecar whenever calling local MCP tools, running host Git/Cargo/Node/pnpm builds, managing stateful dev servers, or downloading assets via the user's local proxy without triggering Windows sandbox popups.

## Core Rules
1. **Always keep `RequiresNetworkAccess: false`** on every `client:run_command` call invoking `gsc.ps1`.
2. **Two-Step Dynamic Discovery** (never hardcode server lists; query live active tools):
   - Run `& "$env:HOME\sidecar\gsc.ps1" brief` once per session to see all enabled Built-in & External MCP servers and tool names (<2 KB).
   - Inspect an unfamiliar tool's JSON schema on demand via `& "$env:HOME\sidecar\gsc.ps1" schema <server> <tool>`.
3. **Invoke Tools**:
   ```powershell
   [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
   $argsJson = @'
   { "projectDir": "D:/workspace/my-app", "action": "status" }
   '@
   & "$env:HOME\sidecar\gsc.ps1" call core-git git_sync $argsJson
   ```
   For large payloads, write JSON to `$env:GEMINI_WORKSPACE_DIR\args.json` and pass `"@$env:GEMINI_WORKSPACE_DIR\args.json"`.
4. **Multimodal & Large Outputs**: Images (`image/*`) and large text outputs (`>32 KB`) are automatically saved to `$env:GEMINI_WORKSPACE_DIR\sidecar-artifacts\` and their exact file paths are printed so you can inspect them directly.
5. **Cloud-to-Local Binary & Image Asset Transfer (`core-net / pull_drive_file`)**: When delivering Cloud-generated images (`image_gen`) or binary files (`.zip`, `.xlsx`, `.pptx`, `.pdf`) to local Windows folders, upload privately to Google Drive (`_gemini_staging` folder — NEVER open public sharing via `drive-share`!), then pull directly to local disk via `& "$env:HOME\sidecar\gsc.ps1" call core-net pull_drive_file '{"fileId":"<id>","destPath":"D:/...","extractZip":false,"deleteAfterPull":true}'` (or pass batch `"fileIds":["<id1>","<id2>"],"destDir":"D:/..."` for concurrent multi-file pulls; Sidecar probes Direct connection first with automatic proxy fallback and deletes temporary Drive files after verification).
6. **Windows Desktop Guardrails**: Never emit `<FollowUp>` or `<ElicitationsGroup>` UI tags when `client:*` tools are active; ask follow-ups in plain text. Avoid synthetic unvisited `://` URLs inside `client:*` arguments (use `proxyPort` numbers instead).
```"#.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cleanup_expired_artifacts_in_dirs() {
        let dir = std::env::temp_dir().join(format!("gsc_ttl_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let sample = dir.join("mcp_output_old.txt");
        fs::write(&sample, b"hello").unwrap();

        // With 7-day TTL, a brand-new file must NOT be deleted
        let kept = cleanup_expired_artifacts_in_dirs(
            std::slice::from_ref(&dir),
            std::time::Duration::from_secs(7 * 86_400),
        );
        assert_eq!(kept, 0);
        assert!(sample.exists());

        // With 0-sec TTL after brief sleep, the file must be purged
        std::thread::sleep(std::time::Duration::from_millis(20));
        let purged = cleanup_expired_artifacts_in_dirs(
            std::slice::from_ref(&dir),
            std::time::Duration::from_millis(1),
        );
        assert_eq!(purged, 1);
        assert!(!sample.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
