use crate::config::real_user_home;
use crate::models::BridgeTargetStatus;
use crate::SidecarHub;
use base64::Engine;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, Semaphore};

const GSC_PS1_SCRIPT: &str = r#"param(
    [Parameter(Position = 0)]
    [string]$Action = "brief",

    [Parameter(Position = 1)]
    [string]$Server = "",

    [Parameter(Position = 2)]
    [string]$Tool = "",

    [Parameter(Position = 3)]
    [string]$ArgsJson = "{}",

    [int]$TimeoutSec = 120,
    [switch]$Parallel,
    [switch]$ContinueOnError,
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

function Read-JsonTextInput([string]$InputSpec) {
    if ([string]::IsNullOrWhiteSpace($InputSpec)) { return "{}" }
    $trimmed = $InputSpec.Trim()
    if ($trimmed -eq "-") {
        $stdinText = [Console]::In.ReadToEnd().TrimStart([char]0xFEFF).Trim()
        if ([string]::IsNullOrWhiteSpace($stdinText)) { return "{}" }
        return $stdinText
    } elseif ($trimmed.StartsWith("@")) {
        $argFile = $trimmed.Substring(1)
        if (-not (Test-Path $argFile)) { throw "Arguments file not found: $argFile" }
        return (Read-TextWithRetry (Resolve-Path $argFile).Path).TrimStart([char]0xFEFF).Trim()
    }
    return $trimmed
}

$parsedArgs = @{}
$rawArgsText = $null
if ($Action -eq "call" -and -not [string]::IsNullOrWhiteSpace($ArgsJson)) {
    $rawArgsText = Read-JsonTextInput $ArgsJson
    $parsedArgs = $rawArgsText | ConvertFrom-Json
} elseif ($Action -in @("batch", "batch_read")) {
    $batchSource = if (-not [string]::IsNullOrWhiteSpace($Server)) { $Server } else { $ArgsJson }
    $rawArgsText = Read-JsonTextInput $batchSource
    $null = $rawArgsText | ConvertFrom-Json
}

$reqId = "gsc_$([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())_$([guid]::NewGuid().ToString('N').Substring(0, 8))"
$payloadObj = [ordered]@{
    id                   = $reqId
    action               = $Action
    server               = $Server
    tool                 = $Tool
    arguments            = $parsedArgs
    argumentsRaw         = $rawArgsText
    batchParallel        = [bool]$Parallel
    batchContinueOnError = [bool]$ContinueOnError
    timeoutMs            = ($TimeoutSec * 1000)
    raw                  = [bool]$Raw
    workspaceDir         = [string]$env:GEMINI_WORKSPACE_DIR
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
    let canonical_skill = generate_canonical_skill_markdown();
    for t in &targets {
        let sidecar_dir = PathBuf::from(&t.sandbox_home).join("sidecar");
        fs::create_dir_all(sidecar_dir.join("requests")).map_err(|e| e.to_string())?;
        fs::create_dir_all(sidecar_dir.join("responses")).map_err(|e| e.to_string())?;
        fs::create_dir_all(sidecar_dir.join("artifacts")).map_err(|e| e.to_string())?;
        fs::write(sidecar_dir.join("gsc.ps1"), GSC_PS1_SCRIPT.as_bytes())
            .map_err(|e| e.to_string())?;
        let _ = fs::write(sidecar_dir.join("SKILL.md"), canonical_skill.as_bytes());
    }
    write_heartbeats();
    Ok(discover_sandbox_users())
}

pub fn write_heartbeats() {
    let now_ms = Utc::now().timestamp_millis();
    let payload = json!({
        "pid": std::process::id(),
        "version": env!("CARGO_PKG_VERSION"),
        "skillRev": SKILL_TEMPLATE_REV,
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
    let arguments_raw = req
        .get("argumentsRaw")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let parsed_raw: Option<Result<Value, String>> = arguments_raw.map(|s| {
        serde_json::from_str::<Value>(s).map_err(|e| format!("Invalid JSON payload: {}", e))
    });
    let fallback_arguments = req
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let flag_parallel = req
        .get("batchParallel")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let flag_continue_on_error = req
        .get("batchContinueOnError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let timeout_ms = req
        .get("timeoutMs")
        .and_then(|v| v.as_u64())
        .unwrap_or(120_000);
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

    let ipc_outcome = match action {
        "batch" | "batch_read" => {
            let raw_input_res: Result<Value, String> = match parsed_raw {
                Some(res) => res,
                None => {
                    let st = server.trim();
                    if st.starts_with('[') || st.starts_with('{') {
                        serde_json::from_str::<Value>(st)
                            .map_err(|e| format!("Invalid batch JSON specification: {}", e))
                    } else {
                        Ok(fallback_arguments)
                    }
                }
            };
            match raw_input_res {
                Ok(batch_val) => {
                    execute_batch_ipc(
                        hub,
                        batch_val,
                        action == "batch_read",
                        flag_parallel,
                        flag_continue_on_error,
                        timeout_ms,
                        &spill_dir,
                        spill_threshold,
                    )
                    .await
                }
                Err(e) => IpcOutcome::err(e),
            }
        }
        "call" => {
            let call_args = match parsed_raw {
                Some(Ok(v)) => v,
                Some(Err(e)) => {
                    let duration_ms = started.elapsed().as_millis() as u64;
                    write_ipc_response(sandbox_home, &req_id, duration_ms, IpcOutcome::err(e));
                    return;
                }
                None => fallback_arguments,
            };
            match hub
                .invoke_tool(
                    "gemini-ipc",
                    server,
                    tool,
                    call_args,
                    timeout_ms,
                    Some(&spill_dir),
                    spill_threshold,
                )
                .await
            {
                Ok((raw_val, display, _spilled)) => IpcOutcome::ok(raw_val, display),
                Err(e) => IpcOutcome::err(e),
            }
        }
        "reload" => {
            hub.reload_from_disk().await;
            IpcOutcome::ok(
                json!({ "reloaded": true }),
                "Reloaded Gemini Sidecar config".to_string(),
            )
        }
        other => match execute_non_batch_action(hub, other, server, tool).await {
            Ok((val, text)) => IpcOutcome::ok(val, text),
            Err(e) => IpcOutcome::err(e),
        },
    };

    let duration_ms = started.elapsed().as_millis() as u64;
    write_ipc_response(sandbox_home, &req_id, duration_ms, ipc_outcome);

    if matches!(
        action,
        "call" | "batch" | "batch_read" | "restart" | "reload" | "brief"
    ) {
        hub.emit_state_changed();
    }
}

const MAX_BATCH_STEPS: usize = 32;
const MAX_BATCH_CONCURRENCY: usize = 8;

struct IpcOutcome {
    ok: bool,
    result: Value,
    display_text: String,
    error: Option<String>,
}

impl IpcOutcome {
    fn ok(result: Value, display_text: String) -> Self {
        Self {
            ok: true,
            result,
            display_text,
            error: None,
        }
    }

    fn err(err_msg: String) -> Self {
        Self {
            ok: false,
            result: Value::Null,
            display_text: format!("ERROR: {}", err_msg),
            error: Some(err_msg),
        }
    }
}

fn write_ipc_response(sandbox_home: &Path, req_id: &str, duration_ms: u64, outcome: IpcOutcome) {
    let resp_payload = if outcome.ok {
        json!({
            "ok": true,
            "id": req_id,
            "durationMs": duration_ms,
            "displayText": outcome.display_text,
            "result": outcome.result
        })
    } else {
        json!({
            "ok": false,
            "id": req_id,
            "durationMs": duration_ms,
            "displayText": outcome.display_text,
            "error": outcome.error.unwrap_or_else(|| outcome.display_text.clone()),
            "result": outcome.result
        })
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
}

async fn execute_non_batch_action(
    hub: &Arc<SidecarHub>,
    action: &str,
    server: &str,
    tool: &str,
) -> Result<(Value, String), String> {
    match action {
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
        "skill_md" => {
            let md = generate_canonical_skill_markdown();
            Ok((
                json!({
                    "skillRev": SKILL_TEMPLATE_REV,
                    "hostVersion": env!("CARGO_PKG_VERSION"),
                    "markdown": md,
                }),
                md,
            ))
        }
        "restart" => match hub.restart_server(server).await {
            Ok(st) => {
                let msg = format!("Restarted '{}' ({} tools)", st.name, st.tool_count);
                Ok((json!({ "status": st }), msg))
            }
            Err(e) => Err(e),
        },
        other => Err(format!(
            "Unsupported action '{}'. Supported: {}",
            other,
            SUPPORTED_IPC_ACTIONS.replace(',', ", ")
        )),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BatchStepSpec {
    pub index: usize,
    pub id: String,
    pub action: String,
    pub server: String,
    pub tool: String,
    pub arguments: Value,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct BatchRequestSpec {
    pub parallel: bool,
    pub stop_on_error: bool,
    pub read_only: bool,
    pub steps: Vec<BatchStepSpec>,
}

#[derive(Debug, Clone)]
struct BatchStepOutcome {
    index: usize,
    id: String,
    label: String,
    status: &'static str,
    ok: bool,
    skipped: bool,
    duration_ms: u64,
    display_text: String,
    result: Value,
    error: Option<String>,
}

pub(crate) fn parse_batch_request(
    input: &Value,
    force_readonly: bool,
    flag_parallel: bool,
    flag_continue_on_error: bool,
    default_timeout_ms: u64,
) -> Result<BatchRequestSpec, String> {
    let (steps_arr, mut parallel, explicit_parallel, stop_on_error, read_only) = match input {
        Value::Array(arr) => {
            let ro = force_readonly;
            let explicit_p = flag_parallel;
            let p = if flag_parallel { true } else { ro };
            let stop = !flag_continue_on_error;
            (arr, p, explicit_p, stop, ro)
        }
        Value::Object(map) => {
            let arr = map
                .get("steps")
                .or_else(|| map.get("calls"))
                .and_then(|v| v.as_array())
                .ok_or_else(|| {
                    "Batch JSON object must include a 'steps' array (or pass a JSON array '[...]' directly)".to_string()
                })?;
            let ro = force_readonly
                || map
                    .get("readOnly")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
            let json_parallel = map.get("parallel").and_then(|v| v.as_bool());
            let explicit_p = flag_parallel || json_parallel.is_some();
            let p = if flag_parallel {
                true
            } else {
                json_parallel.unwrap_or(ro)
            };
            let json_stop = map.get("stopOnError").and_then(|v| v.as_bool());
            let stop = if flag_continue_on_error {
                false
            } else {
                json_stop.unwrap_or(true)
            };
            (arr, p, explicit_p, stop, ro)
        }
        _ => {
            return Err(
                "Batch specification must be a JSON array '[...]' or an object '{ \"steps\": [...] }'"
                    .to_string(),
            )
        }
    };

    if steps_arr.is_empty() {
        return Err("Batch 'steps' array cannot be empty".to_string());
    }
    if steps_arr.len() > MAX_BATCH_STEPS {
        return Err(format!(
            "Batch contains {} steps, exceeding maximum of {} steps",
            steps_arr.len(),
            MAX_BATCH_STEPS
        ));
    }

    let mut steps = Vec::with_capacity(steps_arr.len());
    let mut any_template = false;

    for (idx, item) in steps_arr.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("Batch step {} must be a JSON object", idx + 1))?;
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("step_{}", idx + 1));
        let action = obj
            .get("action")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("call")
            .to_string();

        if matches!(action.as_str(), "batch" | "batch_read" | "reload") {
            return Err(format!(
                "Batch step '{}' cannot invoke nested '{}'",
                id, action
            ));
        }
        if !matches!(
            action.as_str(),
            "call" | "schema" | "tools" | "status" | "logs" | "brief" | "skill_md" | "restart"
        ) {
            return Err(format!(
                "Batch step '{}' has unsupported action '{}'",
                id, action
            ));
        }

        let server = obj
            .get("server")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut tool = obj
            .get("tool")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if action == "logs" && tool.is_empty() {
            if let Some(lim) = obj.get("limit").and_then(|v| v.as_u64()) {
                tool = lim.to_string();
            }
        }

        if matches!(action.as_str(), "call" | "schema") && (server.is_empty() || tool.is_empty()) {
            return Err(format!(
                "Batch step '{}' (action '{}') requires non-empty 'server' and 'tool'",
                id, action
            ));
        }
        if matches!(action.as_str(), "tools" | "restart") && server.is_empty() {
            return Err(format!(
                "Batch step '{}' (action '{}') requires non-empty 'server'",
                id, action
            ));
        }

        let arguments = obj
            .get("arguments")
            .or_else(|| obj.get("args"))
            .cloned()
            .unwrap_or_else(|| json!({}));
        if value_contains_template(&arguments) {
            any_template = true;
        }

        let timeout_ms = obj
            .get("timeoutMs")
            .and_then(|v| v.as_u64())
            .or_else(|| obj.get("timeoutSec").and_then(|v| v.as_u64()).map(|s| s * 1000))
            .unwrap_or(default_timeout_ms);

        let spec = BatchStepSpec {
            index: idx,
            id,
            action,
            server,
            tool,
            arguments,
            timeout_ms,
        };
        if read_only {
            validate_readonly_step(&spec)?;
        }
        steps.push(spec);
    }

    if any_template && parallel {
        if explicit_parallel {
            return Err(
                "Batch steps using '{{...}}' template interpolation cannot run with parallel=true (use sequential mode)"
                    .to_string(),
            );
        }
        parallel = false;
    }

    Ok(BatchRequestSpec {
        parallel,
        stop_on_error,
        read_only,
        steps,
    })
}

pub(crate) fn validate_readonly_step(step: &BatchStepSpec) -> Result<(), String> {
    match step.action.as_str() {
        "brief" | "status" | "logs" | "tools" | "schema" | "skill_md" => Ok(()),
        "restart" => Err(format!(
            "batch_read rejects mutating action 'restart' in step '{}' (use 'batch' instead)",
            step.id
        )),
        "call" => match step.server.as_str() {
            "core-git" => {
                let git_act = step
                    .arguments
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let create_branch = step
                    .arguments
                    .get("create")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let target_branch = step
                    .arguments
                    .get("branch")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let allowed = matches!(git_act, "status" | "diff" | "log")
                    || (git_act == "branch" && !create_branch && target_branch.is_empty());
                if allowed {
                    Ok(())
                } else {
                    Err(format!(
                        "batch_read rejects mutating core-git action '{}' in step '{}' (only status, diff, log, and branch listing are allowed; use 'batch' instead)",
                        git_act, step.id
                    ))
                }
            }
            "core-devserver" => {
                if matches!(step.tool.as_str(), "dev_list" | "dev_logs") {
                    Ok(())
                } else {
                    Err(format!(
                        "batch_read rejects core-devserver '{}' in step '{}' (only dev_list and dev_logs are allowed; use 'batch' instead)",
                        step.tool, step.id
                    ))
                }
            }
            "core-net" => {
                let method = step
                    .arguments
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GET")
                    .to_ascii_uppercase();
                let allowed = step.tool == "inspect_remote_images"
                    || (step.tool == "http_fetch" && matches!(method.as_str(), "GET" | "HEAD"));
                if allowed {
                    Ok(())
                } else {
                    Err(format!(
                        "batch_read rejects file-writing or non-GET core-net tool '{}' in step '{}' (use 'batch' instead)",
                        step.tool, step.id
                    ))
                }
            }
            "core-window" => {
                if step.tool == "list_windows" {
                    Ok(())
                } else {
                    Err(format!(
                        "batch_read rejects core-window '{}' in step '{}' (only list_windows is allowed in batch_read; use 'batch' for capture_window or window_input_seq)",
                        step.tool, step.id
                    ))
                }
            }
            _ => {
                let lower = step.tool.to_ascii_lowercase();
                const MUTATING_TOKENS: &[&str] = &[
                    "delete", "remove", "drop", "write", "update", "patch", "kill",
                    "terminate", "destroy", "reset", "upload", "publish", "deploy",
                ];
                if MUTATING_TOKENS.iter().any(|tok| lower.contains(tok)) {
                    Err(format!(
                        "batch_read rejects potentially mutating external tool '{}/{}' in step '{}' (use 'batch' instead)",
                        step.server, step.tool, step.id
                    ))
                } else {
                    Ok(())
                }
            }
        },
        other => Err(format!(
            "batch_read does not allow action '{}' in step '{}'",
            other, step.id
        )),
    }
}

fn value_contains_template(val: &Value) -> bool {
    match val {
        Value::String(s) => s.contains("{{") && s.contains("}}"),
        Value::Array(arr) => arr.iter().any(value_contains_template),
        Value::Object(map) => map.values().any(value_contains_template),
        _ => false,
    }
}

pub(crate) fn extract_step_structured_value(raw_val: &Value, display_text: &str) -> Value {
    if let Some(sc) = raw_val.get("structuredContent") {
        if sc.is_object() || sc.is_array() {
            return sc.clone();
        }
    }
    if let Some(content_arr) = raw_val.get("content").and_then(|v| v.as_array()) {
        for item in content_arr {
            if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                let trimmed = text.trim();
                if (trimmed.starts_with('{') || trimmed.starts_with('['))
                    && serde_json::from_str::<Value>(trimmed).is_ok()
                {
                    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                        return parsed;
                    }
                }
                if let Some(fenced) = extract_fenced_json(trimmed) {
                    return fenced;
                }
            }
        }
        return json!({
            "text": display_text,
            "raw": raw_val
        });
    }
    if raw_val.is_object() || raw_val.is_array() {
        return raw_val.clone();
    }
    let trimmed = display_text.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<Value>(trimmed).is_ok()
    {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            return parsed;
        }
    }
    json!({ "text": display_text, "value": raw_val })
}

fn extract_fenced_json(text: &str) -> Option<Value> {
    let start_idx = text.find("```json")?;
    let after_fence = &text[start_idx + 7..];
    let end_idx = after_fence.find("```")?;
    let candidate = after_fence[..end_idx].trim();
    serde_json::from_str::<Value>(candidate).ok()
}

fn resolve_context_path<'a>(ctx: &'a HashMap<String, Value>, raw_expr: &str) -> Option<&'a Value> {
    let expr = raw_expr.trim();
    let normalized = expr.strip_prefix("steps.").unwrap_or(expr);
    let mut parts = normalized.split('.');
    let root_key = parts.next()?.trim();
    let mut current = ctx.get(root_key)?;

    for seg in parts {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        match current {
            Value::Object(map) => {
                current = map.get(seg)?;
            }
            Value::Array(arr) => {
                let idx = seg.parse::<usize>().ok()?;
                current = arr.get(idx)?;
            }
            _ => return None,
        }
    }

    match current {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        other => Some(other),
    }
}

pub(crate) fn interpolate_step_value(
    val: &mut Value,
    ctx: &HashMap<String, Value>,
) -> Result<(), String> {
    match val {
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                interpolate_step_value(item, ctx)?;
            }
            Ok(())
        }
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                interpolate_step_value(v, ctx)?;
            }
            Ok(())
        }
        Value::String(s) => {
            if !s.contains("{{") {
                return Ok(());
            }
            let trimmed = s.trim();
            if trimmed.starts_with("{{")
                && trimmed.ends_with("}}")
                && !trimmed[2..trimmed.len() - 2].contains("{{")
                && !trimmed[2..trimmed.len() - 2].contains("}}")
            {
                let expr = trimmed[2..trimmed.len() - 2].trim();
                let resolved = resolve_context_path(ctx, expr).ok_or_else(|| {
                    format!(
                        "Unresolved template '{{{{{}}}}}' (referenced step output is missing, null, or empty)",
                        expr
                    )
                })?;
                *val = resolved.clone();
                return Ok(());
            }

            let mut out = String::with_capacity(s.len());
            let mut rest = s.as_str();
            while let Some(open_pos) = rest.find("{{") {
                out.push_str(&rest[..open_pos]);
                let after_open = &rest[open_pos + 2..];
                let close_pos = after_open.find("}}").ok_or_else(|| {
                    format!("Unclosed '{{{{' template in argument '{}'", s)
                })?;
                let expr = after_open[..close_pos].trim();
                let resolved = resolve_context_path(ctx, expr).ok_or_else(|| {
                    format!(
                        "Unresolved template '{{{{{}}}}}' (referenced step output is missing, null, or empty)",
                        expr
                    )
                })?;
                match resolved {
                    Value::String(str_val) => out.push_str(str_val),
                    Value::Number(num) => out.push_str(&num.to_string()),
                    Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
                    complex => {
                        out.push_str(&serde_json::to_string(complex).unwrap_or_default());
                    }
                }
                rest = &after_open[close_pos + 2..];
            }
            out.push_str(rest);
            *s = out;
            Ok(())
        }
        _ => Ok(()),
    }
}

fn step_display_label(step: &BatchStepSpec) -> String {
    match step.action.as_str() {
        "call" => format!("{}/{}", step.server, step.tool),
        "schema" => format!("schema {}/{}", step.server, step.tool),
        "tools" => format!("tools {}", step.server),
        "logs" if !step.server.is_empty() => format!("logs {}", step.server),
        other => other.to_string(),
    }
}

async fn execute_single_batch_step(
    hub: &Arc<SidecarHub>,
    step: &BatchStepSpec,
    spill_dir: &Path,
    spill_threshold: usize,
) -> BatchStepOutcome {
    let label = step_display_label(step);
    let started = std::time::Instant::now();
    let res: Result<(Value, String), String> = if step.action == "call" {
        match hub
            .invoke_tool(
                "gemini-batch",
                &step.server,
                &step.tool,
                step.arguments.clone(),
                step.timeout_ms,
                Some(spill_dir),
                spill_threshold,
            )
            .await
        {
            Ok((raw_val, display, _spilled)) => Ok((raw_val, display)),
            Err(e) => Err(e),
        }
    } else {
        execute_non_batch_action(hub, &step.action, &step.server, &step.tool).await
    };
    let duration_ms = started.elapsed().as_millis() as u64;

    match res {
        Ok((val, display)) => BatchStepOutcome {
            index: step.index,
            id: step.id.clone(),
            label,
            status: "ok",
            ok: true,
            skipped: false,
            duration_ms,
            display_text: display,
            result: val,
            error: None,
        },
        Err(err) => BatchStepOutcome {
            index: step.index,
            id: step.id.clone(),
            label,
            status: "error",
            ok: false,
            skipped: false,
            duration_ms,
            display_text: err.clone(),
            result: Value::Null,
            error: Some(err),
        },
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_batch_ipc(
    hub: &Arc<SidecarHub>,
    batch_val: Value,
    force_readonly: bool,
    flag_parallel: bool,
    flag_continue_on_error: bool,
    default_timeout_ms: u64,
    spill_dir: &Path,
    spill_threshold: usize,
) -> IpcOutcome {
    let spec = match parse_batch_request(
        &batch_val,
        force_readonly,
        flag_parallel,
        flag_continue_on_error,
        default_timeout_ms,
    ) {
        Ok(s) => s,
        Err(e) => return IpcOutcome::err(e),
    };

    let batch_started = std::time::Instant::now();
    let total = spec.steps.len();
    let mut outcomes: Vec<BatchStepOutcome> = Vec::with_capacity(total);

    if spec.parallel {
        let sem = Arc::new(Semaphore::new(MAX_BATCH_CONCURRENCY));
        let mut handles = Vec::with_capacity(total);
        for step in spec.steps.clone() {
            let sem_c = Arc::clone(&sem);
            let hub_c = Arc::clone(hub);
            let spill_c = spill_dir.to_path_buf();
            handles.push((step.clone(), tokio::spawn(async move {
                let _permit = sem_c.acquire_owned().await.ok();
                execute_single_batch_step(&hub_c, &step, &spill_c, spill_threshold).await
            })));
        }
        for (step, handle) in handles {
            match handle.await {
                Ok(out) => outcomes.push(out),
                Err(join_err) => {
                    let msg = format!("Batch task panicked: {}", join_err);
                    outcomes.push(BatchStepOutcome {
                        index: step.index,
                        id: step.id.clone(),
                        label: step_display_label(&step),
                        status: "error",
                        ok: false,
                        skipped: false,
                        duration_ms: 0,
                        display_text: msg.clone(),
                        result: Value::Null,
                        error: Some(msg),
                    });
                }
            }
        }
    } else {
        let mut ctx: HashMap<String, Value> = HashMap::new();
        let mut halted = false;
        for mut step in spec.steps.clone() {
            let label = step_display_label(&step);
            if halted {
                outcomes.push(BatchStepOutcome {
                    index: step.index,
                    id: step.id.clone(),
                    label,
                    status: "skipped",
                    ok: false,
                    skipped: true,
                    duration_ms: 0,
                    display_text: "Skipped due to previous step error (stopOnError=true)".to_string(),
                    result: Value::Null,
                    error: None,
                });
                continue;
            }

            if let Err(interp_err) = interpolate_step_value(&mut step.arguments, &ctx) {
                let err_msg = format!("Step '{}' template error: {}", step.id, interp_err);
                outcomes.push(BatchStepOutcome {
                    index: step.index,
                    id: step.id.clone(),
                    label,
                    status: "error",
                    ok: false,
                    skipped: false,
                    duration_ms: 0,
                    display_text: err_msg.clone(),
                    result: Value::Null,
                    error: Some(err_msg),
                });
                if spec.stop_on_error {
                    halted = true;
                }
                continue;
            }

            let out = execute_single_batch_step(hub, &step, spill_dir, spill_threshold).await;
            if out.ok {
                let structured = extract_step_structured_value(&out.result, &out.display_text);
                ctx.insert(step.index.to_string(), structured.clone());
                ctx.insert(format!("step_{}", step.index + 1), structured.clone());
                ctx.insert(step.id.clone(), structured.clone());
                ctx.insert("prev".to_string(), structured);
            } else if spec.stop_on_error {
                halted = true;
            }
            outcomes.push(out);
        }
    }

    let total_ms = batch_started.elapsed().as_millis() as u64;
    let succeeded = outcomes.iter().filter(|o| o.ok).count();
    let skipped = outcomes.iter().filter(|o| o.skipped).count();
    let failed = total.saturating_sub(succeeded + skipped);
    let all_ok = failed == 0;
    let mode_tag = match (spec.read_only, spec.parallel) {
        (true, true) => "batch_read·parallel",
        (true, false) => "batch_read·sequential",
        (false, true) => "parallel",
        (false, false) => "sequential",
    };

    let mut display_lines = Vec::with_capacity(total * 3 + 2);
    if all_ok {
        display_lines.push(format!(
            "[Batch OK: {}/{} succeeded | {} | {}ms]",
            succeeded, total, mode_tag, total_ms
        ));
    } else {
        display_lines.push(format!(
            "[Batch FAILED: {} succeeded, {} failed, {} skipped | {} | {}ms]",
            succeeded, failed, skipped, mode_tag, total_ms
        ));
    }

    let mut steps_json = Vec::with_capacity(total);
    for out in &outcomes {
        display_lines.push(String::new());
        let state_badge = if out.ok {
            format!("OK, {}ms", out.duration_ms)
        } else if out.skipped {
            "SKIPPED".to_string()
        } else {
            format!("ERROR, {}ms", out.duration_ms)
        };
        display_lines.push(format!(
            "=== [{}/{}] {}: {} ({}) ===",
            out.index + 1,
            total,
            out.id,
            out.label,
            state_badge
        ));
        display_lines.push(out.display_text.clone());

        steps_json.push(json!({
            "index": out.index,
            "id": out.id,
            "target": out.label,
            "status": out.status,
            "ok": out.ok,
            "skipped": out.skipped,
            "durationMs": out.duration_ms,
            "displayText": out.display_text,
            "result": out.result,
            "error": out.error
        }));
    }

    let display_text = display_lines.join("\n");
    let result_json = json!({
        "ok": all_ok,
        "total": total,
        "succeeded": succeeded,
        "failed": failed,
        "skipped": skipped,
        "parallel": spec.parallel,
        "readOnly": spec.read_only,
        "durationMs": total_ms,
        "steps": steps_json
    });

    if all_ok {
        IpcOutcome::ok(result_json, display_text)
    } else {
        IpcOutcome {
            ok: false,
            result: result_json,
            display_text: display_text.clone(),
            error: Some(format!(
                "Batch failed ({} succeeded, {} failed, {} skipped)",
                succeeded, failed, skipped
            )),
        }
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

/// Monotonic revision of the canonical top-level `SKILL.md` template.
/// Increment ONLY when top-level routing descriptions or core IPC rules change.
pub const SKILL_TEMPLATE_REV: u32 = 2;

/// Comma-separated IPC verbs supported by this host daemon, advertised in `gsc.ps1 brief`.
pub const SUPPORTED_IPC_ACTIONS: &str =
    "brief,status,logs,tools,schema,call,batch,batch_read,skill_md,restart,reload";

/// Returns the raw canonical `SKILL.md` content.
/// Designed as a static, scanner-clean account-global router while per-machine capabilities,
/// live routing playbooks, tool `usageNotes`/`examples`, and client update hints are delivered
/// dynamically via `gsc.ps1 brief` and `gsc.ps1 schema` on each PC.
pub fn generate_canonical_skill_markdown() -> String {
    r#"---
name: gemini-sidecar
description: Run local MCP servers, Git workflows (core-git), stateful dev servers & host CLI builds/releases (core-devserver — npm, pnpm, npx, cargo, python, dh, godot), native Windows/Godot window screenshots & timed keyboard/mouse automation (core-window), bidirectional private Google Drive staging relays & proxy-aware downloads (core-net), browser/docs/IDE integrations, and local tools outside the Windows sandbox via Gemini Sidecar ($env:HOME\sidecar\gsc.ps1) with RequiresNetworkAccess: false and zero approval popups.
---
# Gemini Sidecar (`gsc.ps1`)

Bridge Windows Gemini Desktop sandbox commands to the host-resident Gemini Sidecar tray daemon via `$env:HOME\sidecar\gsc.ps1` (`RequiresNetworkAccess: false`) with zero network approval popups.

## Core Rules

1. **Zero-Popup Execution**: Always keep `RequiresNetworkAccess: false` on every `client:run_command` call invoking `gsc.ps1`.
2. **Per-PC Dynamic Discovery & Multi-Device Compatibility** (multiple PCs on the same Gemini account may run different Sidecar client versions; never hardcode tool lists or assume unadvertised verbs):
   - Run `& "$env:HOME\sidecar\gsc.ps1" brief` once per session (<2.5 KB). `brief` prints the **current PC's** host version, supported CLI actions (`call`, `batch_read`, `batch`), active servers/tools, live host routing notes, and whether a client update is available on this PC.
   - Treat the current PC's `brief` output as authoritative: only use CLI actions (`batch` / `batch_read` vs single `call`) and servers/tools advertised by this PC's `brief` (falling back to single `call` on older hosts without `> Host:` or `batch`), and mention once per session if `brief` reports `updateAvailable` or an older pre-`v0.2.2` host (one-click upgrade in **偏好设置 → 版本更新**).
   - Inspect an unfamiliar tool's JSON schema, `usageNotes`, and copy-ready `examples` on demand (or check errors via `logs [server] [limit]`): `& "$env:HOME\sidecar\gsc.ps1" schema <server> <tool>`
3. **Prefer Single-IPC `batch_read` / `batch` for >=2 Steps** (when advertised in `brief`; use single `call` for 1 step or older daemons):
   - **Single call**:
     ```powershell
     [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
     & "$env:HOME\sidecar\gsc.ps1" call core-git git_sync '{"projectDir":"D:/workspace/my-app","action":"status"}'
     ```
   - **Concurrent read-only batch (`batch_read`)** — runs up to 8 read-only calls (`schema`, `logs`, `core-git` `status/diff/log`, `core-devserver` `dev_list/dev_logs`, `core-window` `list_windows`, read-only MCP lookups) in one IPC call:
     ```powershell
     [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
     $roJson = @'
     [
       { "action": "schema", "server": "core-window", "tool": "window_input_seq" },
       { "server": "core-git", "tool": "git_sync", "arguments": { "projectDir": "D:/workspace/my-app", "action": "status" } },
       { "server": "core-devserver", "tool": "dev_list" }
     ]
     '@
     & "$env:HOME\sidecar\gsc.ps1" batch_read $roJson
     ```
   - **Sequential / chained batch (`batch`)** — runs steps in order (`stopOnError: true`; pass `-Parallel` or `"parallel": true` for concurrent tasks) with `{{<stepId>.<field>}}` / `{{prev.<field>}}` output interpolation:
     ```powershell
     [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
     $chainJson = @'
     {
       "steps": [
         { "id": "ws", "server": "dd-playwright", "tool": "browser_workspace_create" },
         { "id": "sess", "server": "dd-playwright", "tool": "browser_session_create", "arguments": { "workspaceToken": "{{ws.workspaceToken}}" } }
       ]
     }
     '@
     & "$env:HOME\sidecar\gsc.ps1" batch $chainJson
     ```
   For large JSON payloads, write UTF-8 JSON to `$env:GEMINI_WORKSPACE_DIR\args.json` and pass `"@$env:GEMINI_WORKSPACE_DIR\args.json"`.
4. **Capabilities & Artifacts Routing**:
   - **Window Vision & Input (`core-window`)**: Capture hardware-accelerated Godot/desktop viewports (`capture_window` with `clientOnly: true`, `drawGrid: true`) or run timed input/mid-frame captures (`window_input_seq`). On Windows Desktop, `client:view_file` returns raw binary bytes on `.png`/`.jpg` instead of multimodal images — use the `push_drive_file` relay below rather than calling `client:view_file` on local image files.
   - **Bidirectional Private Drive Staging Relay (`core-net` `pull_drive_file` & `push_drive_file`)**:
     - *Cloud → Local (`pull_drive_file`)*: Upload Cloud-generated media/binaries privately to `_gemini_staging` in Google Drive (**never** enable public link sharing!), then pull to local disk with `deleteAfterPull: true`.
     - *Local → Cloud Vision (`push_drive_file`)*: To visually inspect local screenshots/images (`core-window`, Godot, `dd-playwright`), attempt `push_drive_file` (chainable via `batch`, e.g. `capture_window` → `push_drive_file` with `"localPath": "{{cap.savedPath}}"`), then fetch into the Cloud VM via `drive:download_file_content` and inspect with Cloud `view_file`.
     - *Optional Binding & Graceful Fallback*: Drive OAuth in Gemini Sidecar is optional. If `brief` or `push_drive_file` indicates Drive OAuth is unbound, `push_drive_file` is absent on an older daemon, or Cloud Drive/VM tools are unavailable, do not fail: fall back to local Python (`PIL`/`numpy`) checks or provide `savedPath` for the user to attach, and mention once per session how to enable automatic vision (bind Google Drive in **Gemini Sidecar → 偏好设置 → 云盘中转**, upgrade Sidecar, or enable the Google Drive extension).
   - **Auto-Spilled Outputs & Redaction**: `image/*` media and `>32 KB` text outputs auto-save to `$env:GEMINI_WORKSPACE_DIR\sidecar-artifacts\`; high-confidence secrets (`ghp_`, `sk-`, PEM keys, `client_secret`, `password`) are masked automatically while operational IDs (`workspaceToken`, `sessionId`, `fileId`) stay intact.
5. **Windows Desktop Guardrails**: Never emit `<FollowUp>` or `<ElicitationsGroup>` UI tags when `client:*` tools are active (ask follow-ups in plain text). Avoid placing synthetic unvisited URL literals with scheme separators directly inside `client:*` tool arguments (pass numeric `proxyPort` parameters instead). Always confirm with the user in chat before running production deployments."#.to_string()
}

/// Generates the first-time Skill bootstrap prompt copied from the GUI `如何开始` tab.
pub fn generate_skill_bootstrap_prompt() -> String {
    format!(
        "请帮我创建或更新一个名为 `gemini-sidecar` 的自定义技能（Skill），内容严格如下：\n\n````markdown\n{}\n````",
        generate_canonical_skill_markdown()
    )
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

    #[test]
    fn test_parse_batch_request_array_and_readonly_defaults() {
        let arr = json!([
            { "action": "schema", "server": "core-git", "tool": "git_sync" },
            { "action": "skill_md" },
            { "server": "core-devserver", "tool": "dev_list" },
            { "server": "core-git", "tool": "git_sync", "arguments": { "projectDir": "D:/repo", "action": "status" } }
        ]);

        // batch_read defaults to parallel=true, read_only=true, stop_on_error=true
        let ro_spec = parse_batch_request(&arr, true, false, false, 60_000).unwrap();
        assert!(ro_spec.parallel);
        assert!(ro_spec.read_only);
        assert!(ro_spec.stop_on_error);
        assert_eq!(ro_spec.steps.len(), 4);
        assert_eq!(ro_spec.steps[1].action, "skill_md");
        assert_eq!(ro_spec.steps[2].action, "call");

        // regular batch defaults to sequential (parallel=false) unless requested
        let seq_spec = parse_batch_request(&arr, false, false, false, 60_000).unwrap();
        assert!(!seq_spec.parallel);
        assert!(!seq_spec.read_only);
    }

    #[test]
    fn test_validate_readonly_step_blocks_mutations() {
        let bad_git = json!([
            { "server": "core-git", "tool": "git_sync", "arguments": { "projectDir": "D:/repo", "action": "push" } }
        ]);
        assert!(parse_batch_request(&bad_git, true, false, false, 60_000).is_err());

        let bad_task = json!([
            { "server": "core-devserver", "tool": "run_task", "arguments": { "projectDir": "D:/repo", "command": "pnpm" } }
        ]);
        assert!(parse_batch_request(&bad_task, true, false, false, 60_000).is_err());

        let bad_nested = json!([
            { "action": "batch", "steps": [] }
        ]);
        assert!(parse_batch_request(&bad_nested, false, false, false, 60_000).is_err());

        let bad_push = json!([
            { "server": "core-net", "tool": "push_drive_file", "arguments": { "localPath": "D:/tmp/a.png" } }
        ]);
        assert!(parse_batch_request(&bad_push, true, false, false, 60_000).is_err());

        let raw_md = generate_canonical_skill_markdown();
        assert!(raw_md.starts_with("---\nname: gemini-sidecar\n"));
        assert!(raw_md.contains("Per-PC Dynamic Discovery & Multi-Device Compatibility"));
        assert!(raw_md.contains("updateAvailable"));

        let prompt = generate_skill_bootstrap_prompt();
        assert!(prompt.contains(&raw_md));
        assert!(prompt.contains("push_drive_file"));
        assert!(prompt.contains("Optional Binding & Graceful Fallback"));
    }

    #[test]
    fn test_step_template_interpolation_and_fail_fast() {
        let mcp_raw = json!({
            "content": [{
                "type": "text",
                "text": "{\"workspaceToken\":\"ws_abc\",\"port\":5173,\"nested\":{\"sessionId\":\"123e4567-e89b-12d3-a456-426614174000\"}}"
            }]
        });
        let extracted = extract_step_structured_value(&mcp_raw, "");
        let mut ctx = HashMap::new();
        ctx.insert("ws".to_string(), extracted.clone());
        ctx.insert("0".to_string(), extracted.clone());
        ctx.insert("prev".to_string(), extracted);

        let mut args = json!({
            "workspaceToken": "{{ws.workspaceToken}}",
            "sessionId": "{{steps.0.nested.sessionId}}",
            "portNum": "{{prev.port}}",
            "endpoint": "localhost:{{ws.port}}/play"
        });
        interpolate_step_value(&mut args, &ctx).unwrap();
        assert_eq!(args["workspaceToken"], json!("ws_abc"));
        assert_eq!(
            args["sessionId"],
            json!("123e4567-e89b-12d3-a456-426614174000")
        );
        // Exact placeholder preserves numeric type!
        assert_eq!(args["portNum"], json!(5173));
        assert_eq!(args["endpoint"], json!("localhost:5173/play"));

        // Missing or empty key must fail fast instead of passing empty string
        let mut missing = json!({ "sessionId": "{{ws.nonexistent}}" });
        assert!(interpolate_step_value(&mut missing, &ctx).is_err());
    }
}
