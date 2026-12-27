use crate::config::{build_effective_path, real_user_home};
use crate::models::{
    DevServerInfo, McpToolSchema, ProxySettings, SidecarSettings, ToolchainPaths,
};
use crate::win_job::{kill_process_tree, WinJobObject};
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub struct ManagedDevServer {
    pub id: String,
    pub project_dir: String,
    pub command_label: String,
    pub pid: Option<u32>,
    pub started_at: String,
    pub detected_url: Arc<Mutex<Option<String>>>,
    pub logs: Arc<Mutex<VecDeque<String>>>,
    pub error_count: Arc<Mutex<usize>>,
    pub child: Arc<Mutex<Option<Child>>>,
    pub job: Option<WinJobObject>,
}

#[derive(Default)]
pub struct DevServerManager {
    pub entries: Mutex<HashMap<String, Arc<ManagedDevServer>>>,
}

impl DevServerManager {
    pub async fn list(&self) -> Vec<DevServerInfo> {
        let map = self.entries.lock().await;
        let mut out = Vec::new();
        for entry in map.values() {
            let mut running = false;
            if let Some(child) = entry.child.lock().await.as_mut() {
                running = matches!(child.try_wait(), Ok(None));
            }
            let logs_guard = entry.logs.lock().await;
            let recent_logs: Vec<String> = logs_guard
                .iter()
                .rev()
                .take(80)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let detected_url = entry.detected_url.lock().await.clone();
            let error_count = *entry.error_count.lock().await;
            out.push(DevServerInfo {
                id: entry.id.clone(),
                project_dir: entry.project_dir.clone(),
                command_label: entry.command_label.clone(),
                pid: if running { entry.pid } else { None },
                running,
                detected_url,
                started_at: entry.started_at.clone(),
                error_count,
                recent_logs,
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub async fn start(
        &self,
        project_dir: &str,
        script_or_cmd: &str,
        custom_id: Option<&str>,
        settings: &SidecarSettings,
        discovered: &ToolchainPaths,
    ) -> Result<DevServerInfo, String> {
        let dir_path = PathBuf::from(project_dir);
        if !dir_path.is_dir() {
            return Err(format!("Project directory does not exist: {}", project_dir));
        }

        let folder_name = dir_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("app");
        let id = custom_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}:{}", folder_name, script_or_cmd.trim()));

        // Reuse if already alive
        {
            let map = self.entries.lock().await;
            if let Some(existing) = map.get(&id) {
                let alive = existing
                    .child
                    .lock()
                    .await
                    .as_mut()
                    .map(|c| matches!(c.try_wait(), Ok(None)))
                    .unwrap_or(false);
                if alive {
                    drop(map);
                    return self
                        .list()
                        .await
                        .into_iter()
                        .find(|x| x.id == id)
                        .ok_or_else(|| "Failed to retrieve running dev server".to_string());
                }
            }
        }
        let _ = self.stop(&id).await;

        cleanup_sandbox_powershell_cache_dir(&dir_path);
        let effective_path = build_effective_path(&settings.toolchains, discovered);
        let (program, args, label) = resolve_dev_command(&dir_path, script_or_cmd);

        let mut cmd = build_windows_aware_command(&program, &args, &effective_path);
        cmd.current_dir(&dir_path)
            .env("PATH", &effective_path)
            .env("USERPROFILE", real_user_home())
            .env("HOME", real_user_home())
            .env("FORCE_COLOR", "0")
            .env("PYTHONIOENCODING", "utf-8")
            .env("npm_config_yes", "true")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn '{}': {}", label, e))?;
        let pid = child.id();

        let job = WinJobObject::new();
        if let (Some(j), Some(p)) = (&job, pid) {
            j.assign_pid(p);
        }

        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(1000)));
        let detected_url = Arc::new(Mutex::new(None::<String>));
        let error_count = Arc::new(Mutex::new(0usize));

        if let Some(stdout) = child.stdout.take() {
            let logs_c = Arc::clone(&logs);
            let url_c = Arc::clone(&detected_url);
            let err_c = Arc::clone(&error_count);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let clean = strip_ansi(&line);
                    if let Some(u) = extract_local_url(&clean) {
                        let mut guard = url_c.lock().await;
                        if guard.is_none() {
                            *guard = Some(u);
                        }
                    }
                    if is_error_line(&clean) {
                        *err_c.lock().await += 1;
                    }
                    push_ring_log(&logs_c, format!("[OUT] {}", clean)).await;
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let logs_c = Arc::clone(&logs);
            let url_c = Arc::clone(&detected_url);
            let err_c = Arc::clone(&error_count);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let clean = strip_ansi(&line);
                    if let Some(u) = extract_local_url(&clean) {
                        let mut guard = url_c.lock().await;
                        if guard.is_none() {
                            *guard = Some(u);
                        }
                    }
                    if is_error_line(&clean) {
                        *err_c.lock().await += 1;
                    }
                    push_ring_log(&logs_c, format!("[ERR] {}", clean)).await;
                }
            });
        }

        let managed = Arc::new(ManagedDevServer {
            id: id.clone(),
            project_dir: dir_path.to_string_lossy().to_string(),
            command_label: label,
            pid,
            started_at: Utc::now().to_rfc3339(),
            detected_url: Arc::clone(&detected_url),
            logs: Arc::clone(&logs),
            error_count: Arc::clone(&error_count),
            child: Arc::new(Mutex::new(Some(child))),
            job,
        });

        self.entries.lock().await.insert(id.clone(), managed);

        // Wait up to 1.6s to catch immediate startup URL or fast crash
        for _ in 0..16 {
            if detected_url.lock().await.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }

        self.list()
            .await
            .into_iter()
            .find(|x| x.id == id)
            .ok_or_else(|| "Dev server vanished after spawn".to_string())
    }

    pub async fn logs(&self, id: &str, limit: usize, only_errors: bool) -> Result<Vec<String>, String> {
        let map = self.entries.lock().await;
        let entry = map
            .get(id)
            .ok_or_else(|| format!("Unknown dev server '{}'", id))?;
        let guard = entry.logs.lock().await;
        let filtered: Vec<String> = guard
            .iter()
            .filter(|line| !only_errors || line.starts_with("[ERR]") || is_error_line(line))
            .rev()
            .take(limit.clamp(1, 500))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        Ok(filtered)
    }

    pub async fn stop(&self, id: &str) -> Result<bool, String> {
        let removed = self.entries.lock().await.remove(id);
        let Some(entry) = removed else {
            return Ok(false);
        };
        if let Some(pid) = entry.pid {
            kill_process_tree(pid);
        }
        if let Some(mut child) = entry.child.lock().await.take() {
            let _ = child.kill().await;
        }
        // Dropping `entry` drops `WinJobObject`, terminating any surviving grandchildren in kernel
        drop(entry);
        Ok(true)
    }

    pub async fn shutdown_all(&self) {
        let keys: Vec<String> = self.entries.lock().await.keys().cloned().collect();
        for k in keys {
            let _ = self.stop(&k).await;
        }
    }
}

async fn push_ring_log(buf: &Arc<Mutex<VecDeque<String>>>, line: String) {
    let mut guard = buf.lock().await;
    if guard.len() >= 1000 {
        guard.pop_front();
    }
    guard.push_back(line);
}

fn resolve_dev_command(dir: &Path, script_or_cmd: &str) -> (String, Vec<String>, String) {
    let trimmed = script_or_cmd.trim();
    if trimmed.contains(' ') {
        let parts: Vec<String> = trimmed.split_whitespace().map(|s| s.to_string()).collect();
        let prog = parts[0].clone();
        let rest = parts[1..].to_vec();
        return (prog, rest, trimmed.to_string());
    }
    let pm = if dir.join("pnpm-lock.yaml").exists() {
        "pnpm"
    } else if dir.join("yarn.lock").exists() {
        "yarn"
    } else if dir.join("bun.lockb").exists() || dir.join("bun.lock").exists() {
        "bun"
    } else {
        "npm"
    };
    let args = vec!["run".to_string(), trimmed.to_string()];
    let label = format!("{} run {}", pm, trimmed);
    (pm.to_string(), args, label)
}

/// Resolves an executable against `effective_path` using Windows `PATHEXT` precedence
/// (`.exe`, `.cmd`, `.bat`, `.com`), returning `(resolved_path, is_batch_script)`.
pub fn resolve_windows_executable(program: &str, effective_path: &str) -> (String, bool) {
    let trimmed = program.trim();
    let lower = trimmed.to_lowercase();
    if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        return (trimmed.to_string(), true);
    }
    if lower.ends_with(".exe") || lower.ends_with(".com") {
        return (trimmed.to_string(), false);
    }

    let has_sep = trimmed.contains('\\') || trimmed.contains('/');
    let exts = [".exe", ".cmd", ".bat", ".com"];

    if has_sep {
        let base = PathBuf::from(trimmed);
        if base.is_file() {
            return (trimmed.to_string(), false);
        }
        for ext in exts {
            let candidate = PathBuf::from(format!("{}{}", trimmed, ext));
            if candidate.is_file() {
                let is_batch = ext == ".cmd" || ext == ".bat";
                return (candidate.to_string_lossy().to_string(), is_batch);
            }
        }
        return (trimmed.to_string(), false);
    }

    for dir_str in effective_path.split(';').filter(|d| !d.trim().is_empty()) {
        let dir = Path::new(dir_str.trim());
        for ext in exts {
            let candidate = dir.join(format!("{}{}", trimmed, ext));
            if candidate.is_file() {
                let is_batch = ext == ".cmd" || ext == ".bat";
                return (candidate.to_string_lossy().to_string(), is_batch);
            }
        }
        let exact = dir.join(trimmed);
        if exact.is_file() {
            return (exact.to_string_lossy().to_string(), false);
        }
    }

    let fallback_batch = matches!(
        lower.as_str(),
        "npm" | "pnpm" | "npx" | "yarn" | "corepack"
    );
    (trimmed.to_string(), fallback_batch)
}

pub fn build_windows_aware_command(
    program: &str,
    args: &[String],
    effective_path: &str,
) -> Command {
    #[cfg(windows)]
    {
        let (resolved, is_batch) = resolve_windows_executable(program, effective_path);
        if is_batch {
            let mut cmd = Command::new("cmd.exe");
            cmd.arg("/D").arg("/C").arg(resolved);
            for a in args {
                cmd.arg(a);
            }
            return cmd;
        }
        let mut cmd = Command::new(resolved);
        cmd.args(args);
        return cmd;
    }
    #[cfg(not(windows))]
    {
        let _ = effective_path;
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd
    }
}

/// Converts Sidecar proxy bypass patterns (`*.domain.com`, `localhost`, `127.*`) into
/// a standard comma-separated `NO_PROXY` environment variable understood by Node, npm, curl, and Go.
pub fn build_no_proxy_env(bypass_domains: &[String]) -> String {
    let mut items: Vec<String> = vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
    ];
    for rule in bypass_domains {
        let r = rule.trim().to_lowercase();
        if r.is_empty() || r.ends_with(".*") {
            continue;
        }
        let normalized = if let Some(suffix) = r.strip_prefix("*.") {
            format!(".{}", suffix)
        } else {
            r
        };
        if !items.contains(&normalized) {
            items.push(normalized);
        }
    }
    items.join(",")
}

/// Removes stray `<projectDir>/Microsoft/.../ModuleAnalysisCache` folders occasionally created by
/// Windows PowerShell inside sandboxes so release CLIs checking for a clean `git status` never fail.
pub fn cleanup_sandbox_powershell_cache_dir(project_dir: &Path) {
    let ms_dir = project_dir.join("Microsoft");
    if !ms_dir.is_dir() {
        return;
    }
    fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            if p.is_dir() {
                collect_files(&p, out)?;
            } else {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    if collect_files(&ms_dir, &mut files).is_ok()
        && files.iter().all(|f| {
            f.to_string_lossy()
                .to_lowercase()
                .contains("moduleanalysiscache")
        })
    {
        let _ = fs::remove_dir_all(&ms_dir);
    }
}

pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn extract_local_url(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| c == ',' || c == ';' || c == ')' || c == '(');
        if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
            && trimmed.len() > 10
        {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn is_error_line(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("error") || l.contains("exception") || l.contains("failed") || l.contains("panic")
}

// ============================================================================
// Built-in Virtual MCP Modules (`core-git`, `core-devserver`, `core-net`)
// ============================================================================

pub fn builtin_git_tools() -> Vec<McpToolSchema> {
    vec![
        McpToolSchema {
            name: "git_sync".to_string(),
            description: "Language-agnostic out-of-sandbox Git workflow (status, diff, log, branch, stash, fetch, pull, commit, push, clone). Force-push is blocked.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "projectDir": { "type": "string", "description": "Absolute repository directory path" },
                    "action": {
                        "type": "string",
                        "enum": ["status", "diff", "log", "branch", "stash", "fetch", "pull", "commit", "push", "clone"]
                    },
                    "repoUrl": { "type": "string", "description": "Repository URL (for clone)" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Files to stage (pass ['.'] for all) when action='commit'" },
                    "message": { "type": "string", "description": "Commit message when action='commit'" },
                    "branch": { "type": "string", "description": "Branch name for checkout/create/pull/push" },
                    "create": { "type": "boolean", "description": "Create new branch (-b) when action='branch'" },
                    "remote": { "type": "string", "description": "Remote name (default origin)" },
                    "rebase": { "type": "boolean", "description": "Use --rebase on pull" },
                    "staged": { "type": "boolean", "description": "Show --staged diff" },
                    "stashAction": { "type": "string", "enum": ["list", "push", "pop", "apply"] }
                },
                "required": ["projectDir", "action"],
                "examples": [
                    { "projectDir": "D:/workspace/my-app", "action": "status" },
                    { "projectDir": "D:/workspace/my-app", "action": "commit", "files": ["."], "message": "feat: add module" }
                ]
            }),
        },
    ]
}

pub fn builtin_devserver_tools() -> Vec<McpToolSchema> {
    vec![
        McpToolSchema {
            name: "dev_start".to_string(),
            description: "Start or reuse a stateful background dev server (Vite, Webpack, backend, or custom command) under a Win32 Job Object.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "projectDir": { "type": "string" },
                    "script": { "type": "string", "description": "package.json script name (e.g. 'dev') or full command" },
                    "id": { "type": "string", "description": "Optional custom server ID" }
                },
                "required": ["projectDir", "script"]
            }),
        },
        McpToolSchema {
            name: "dev_list".to_string(),
            description: "List all managed stateful dev servers, detected URLs, PIDs, and status.".to_string(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        McpToolSchema {
            name: "dev_logs".to_string(),
            description: "Read buffered stdout/stderr lines from a managed dev server.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "limit": { "type": "number" },
                    "onlyErrors": { "type": "boolean" }
                },
                "required": ["id"]
            }),
        },
        McpToolSchema {
            name: "dev_stop".to_string(),
            description: "Stop a managed dev server and terminate its entire child/grandchild process tree.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
        },
        McpToolSchema {
            name: "run_task".to_string(),
            description: "Execute a one-shot build, lint, test, cargo, or package-manager command outside the sandbox with host toolchains.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "projectDir": { "type": "string" },
                    "command": { "type": "string", "description": "Executable name (e.g. pnpm, npm, cargo, node, python, godot)" },
                    "args": { "type": "array", "items": { "type": "string" } },
                    "useProxy": { "type": "boolean", "description": "Inject local proxy env vars (enable when cargo/npm needs to fetch remote packages)" },
                    "timeoutSec": { "type": "number" }
                },
                "required": ["projectDir", "command"],
                "examples": [
                    { "projectDir": "D:/workspace/my-app", "command": "pnpm", "args": ["run", "build"] },
                    { "projectDir": "D:/workspace/my-app/src-tauri", "command": "cargo", "args": ["check"], "useProxy": true }
                ]
            }),
        },
    ]
}

pub fn builtin_net_tools() -> Vec<McpToolSchema> {
    vec![
        McpToolSchema {
            name: "download_assets".to_string(),
            description: "Single or concurrent batch file download outside the sandbox with smart local proxy auto-negotiation (SOCKS5h -> HTTP) and domain bypass.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Single remote URL to download" },
                    "savePath": { "type": "string", "description": "Target file path for single download" },
                    "saveDir": { "type": "string", "description": "Target directory for batch items" },
                    "items": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "url": { "type": "string" },
                                "filename": { "type": "string" }
                            },
                            "required": ["url"]
                        }
                    },
                    "proxyPort": { "type": "number", "description": "Optional explicit local proxy port override (e.g. 10808)" },
                    "direct": { "type": "boolean", "description": "Force direct connection without proxy" },
                    "headers": { "type": "object" }
                }
            }),
        },
        McpToolSchema {
            name: "http_fetch".to_string(),
            description: "Perform an out-of-sandbox HTTP/HTTPS request with smart local proxy routing.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "method": { "type": "string" },
                    "headers": { "type": "object" },
                    "body": { "type": "string" },
                    "proxyPort": { "type": "number" },
                    "direct": { "type": "boolean" }
                },
                "required": ["url"]
            }),
        },
        McpToolSchema {
            name: "inspect_remote_images".to_string(),
            description: "Probe exact pixel width, height, format (PNG/JPEG/GIF/WebP), and byteLength of remote image URLs.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "urls": { "type": "array", "items": { "type": "string" } },
                    "proxyPort": { "type": "number" }
                },
                "required": ["urls"]
            }),
        },
        McpToolSchema {
            name: "pull_drive_file".to_string(),
            description: "Download one or multiple private Google Drive staging files directly to local disk (Direct-first with automatic proxy fallback, optional ZIP extraction, and automatic Drive file deletion after verification — zero public link sharing needed).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "fileId": { "type": "string", "description": "Single Google Drive file ID" },
                    "fileIds": { "type": "array", "items": { "type": "string" }, "description": "Batch Google Drive file IDs downloaded concurrently into destDir (or destPath folder) preserving Drive filenames" },
                    "items": {
                        "type": "array",
                        "description": "Batch items with optional custom filename or destPath",
                        "items": {
                            "type": "object",
                            "properties": {
                                "fileId": { "type": "string" },
                                "filename": { "type": "string" },
                                "destPath": { "type": "string" }
                            },
                            "required": ["fileId"]
                        }
                    },
                    "destPath": { "type": "string", "description": "Local target file path (or target directory when extractZip=true or fileIds is used)" },
                    "destDir": { "type": "string", "description": "Target directory for batch fileIds / items" },
                    "extractZip": { "type": "boolean", "description": "Automatically extract ZIP archive into destination folder (default false)" },
                    "deleteAfterPull": { "type": "boolean", "description": "Automatically delete temporary staging file(s) from Google Drive after local write succeeds (default true)" }
                },
                "usageNotes": [
                    "Upload Cloud-generated images or binary deliverables privately to a _gemini_staging Drive folder (never enable public link sharing), then pull to local disk with deleteAfterPull=true."
                ],
                "examples": [
                    { "fileId": "<drive_file_id>", "destPath": "D:/workspace/app/assets/hero.png", "extractZip": false, "deleteAfterPull": true },
                    { "fileIds": ["<id1>", "<id2>"], "destDir": "D:/workspace/app/assets", "deleteAfterPull": true }
                ]
            }),
        },
        McpToolSchema {
            name: "push_drive_file".to_string(),
            description: "Upload one or multiple local screenshots, images, or binary artifacts privately to Google Drive '_gemini_staging' folder (Direct-first with automatic proxy fallback and zero public link sharing) and return fileId for Cloud multimodal inspection.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "localPath": { "type": "string", "description": "Single local file path to upload privately to Google Drive staging folder" },
                    "localPaths": { "type": "array", "items": { "type": "string" }, "description": "Batch local file paths uploaded concurrently into Google Drive staging folder" },
                    "items": {
                        "type": "array",
                        "description": "Batch upload items with optional custom Drive filename",
                        "items": {
                            "type": "object",
                            "properties": {
                                "localPath": { "type": "string" },
                                "filename": { "type": "string" }
                            },
                            "required": ["localPath"]
                        }
                    },
                    "filename": { "type": "string", "description": "Optional target filename on Google Drive for single localPath upload (defaults to local basename)" },
                    "folderName": { "type": "string", "description": "Private Google Drive staging folder name (default '_gemini_staging')" },
                    "deleteLocal": { "type": "boolean", "description": "Delete local staging file after confirmed Drive upload succeeds (default false)" },
                    "pruneOlderThanHours": { "type": "number", "description": "Automatically prune staging files older than N hours inside the private staging folder in the background (default 24; pass 0 to disable)" }
                },
                "usageNotes": [
                    "Upload local screenshots or binary artifacts privately to '_gemini_staging' in Google Drive (never enable public link sharing), then download into the Cloud VM via drive:download_file_content for multimodal inspection via Cloud view_file. Expired staging files (>24h) are swept automatically in the background.",
                    "Chainable with core-window in a single gsc.ps1 batch call: step 1 capture_window (id='cap'), step 2 push_drive_file with localPath='{{cap.savedPath}}'.",
                    "Google Drive OAuth binding is optional (check driveOAuth=bound|unbound in gsc.ps1 brief). On [DRIVE_OAUTH_NOT_BOUND], fall back to local Python checks or ask the user to attach savedPath, and mention once per session how to bind Google Drive in Gemini Sidecar -> Preferences -> Drive Relay."
                ],
                "examples": [
                    { "localPath": "D:/tmp/capture.png" },
                    { "localPath": "{{cap.savedPath}}", "filename": "viewport_check.png", "deleteLocal": false },
                    { "localPaths": ["D:/tmp/frame_0.png", "D:/tmp/frame_1.png"] }
                ]
            }),
        },
    ]
}

pub async fn execute_builtin_git(
    tool: &str,
    args: &Value,
    settings: &SidecarSettings,
    discovered: &ToolchainPaths,
) -> Result<Value, String> {
    if tool != "git_sync" {
        return Err(format!("Unknown core-git tool '{}'", tool));
    }
    let project_dir = args
        .get("projectDir")
        .and_then(|v| v.as_str())
        .ok_or("Missing 'projectDir'")?;
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .ok_or("Missing 'action'")?;

    let effective_path = build_effective_path(&settings.toolchains, discovered);
    let git_bin = settings
        .toolchains
        .git_path
        .clone()
        .or_else(|| discovered.git_path.clone())
        .unwrap_or_else(|| "git".to_string());

    if action == "clone" {
        let repo_url = args
            .get("repoUrl")
            .and_then(|v| v.as_str())
            .ok_or("Missing 'repoUrl' for clone")?;
        let target = PathBuf::from(project_dir);
        if target.join(".git").exists() {
            return Ok(json!({ "ok": true, "alreadyCloned": true, "targetDir": project_dir }));
        }
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        return run_one_shot(
            &git_bin,
            &["clone".to_string(), repo_url.to_string(), project_dir.to_string()],
            parent,
            &effective_path,
            None,
            120,
        )
        .await;
    }

    let cwd = PathBuf::from(project_dir);
    if !cwd.is_dir() {
        return Err(format!("Directory does not exist: {}", project_dir));
    }
    cleanup_sandbox_powershell_cache_dir(&cwd);

    let git_args: Vec<String> = match action {
        "status" => vec!["status".into(), "--short".into(), "--branch".into()],
        "diff" => {
            let mut a = vec!["diff".into()];
            if args.get("staged").and_then(|v| v.as_bool()).unwrap_or(false) {
                a.push("--staged".into());
            }
            a
        }
        "log" => vec!["log".into(), "-n".into(), "10".into(), "--oneline".into()],
        "branch" => {
            if let Some(b) = args.get("branch").and_then(|v| v.as_str()) {
                if args.get("create").and_then(|v| v.as_bool()).unwrap_or(false) {
                    vec!["checkout".into(), "-b".into(), b.into()]
                } else {
                    vec!["checkout".into(), b.into()]
                }
            } else {
                vec!["branch".into(), "-a".into()]
            }
        }
        "stash" => {
            let sub = args
                .get("stashAction")
                .and_then(|v| v.as_str())
                .unwrap_or("list");
            vec!["stash".into(), sub.into()]
        }
        "fetch" => {
            let mut a = vec!["fetch".into()];
            if let Some(r) = args.get("remote").and_then(|v| v.as_str()) {
                a.push(r.into());
            }
            a
        }
        "pull" => {
            let mut a = vec!["pull".into()];
            if args.get("rebase").and_then(|v| v.as_bool()).unwrap_or(false) {
                a.push("--rebase".into());
            }
            if let Some(r) = args.get("remote").and_then(|v| v.as_str()) {
                a.push(r.into());
            }
            if let Some(b) = args.get("branch").and_then(|v| v.as_str()) {
                a.push(b.into());
            }
            a
        }
        "commit" => {
            let msg = args
                .get("message")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or("Missing commit 'message'")?;
            let files: Vec<String> = args
                .get("files")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_else(|| vec![".".to_string()]);
            let mut add_args = vec!["add".to_string(), "--".to_string()];
            add_args.extend(files);
            let add_res = run_one_shot(&git_bin, &add_args, &cwd, &effective_path, None, 30).await?;
            if !add_res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                return Ok(add_res);
            }
            vec!["commit".into(), "-m".into(), msg.trim().into()]
        }
        "push" => {
            let mut a = vec!["push".into()];
            if let Some(r) = args.get("remote").and_then(|v| v.as_str()) {
                a.push(r.into());
            }
            if let Some(b) = args.get("branch").and_then(|v| v.as_str()) {
                a.push(b.into());
            }
            a
        }
        other => return Err(format!("Unsupported git action '{}'", other)),
    };

    run_one_shot(&git_bin, &git_args, &cwd, &effective_path, None, 90).await
}

pub async fn execute_builtin_devserver(
    tool: &str,
    args: &Value,
    manager: &DevServerManager,
    settings: &SidecarSettings,
    discovered: &ToolchainPaths,
) -> Result<Value, String> {
    match tool {
        "dev_start" => {
            let project_dir = args
                .get("projectDir")
                .and_then(|v| v.as_str())
                .ok_or("Missing 'projectDir'")?;
            let script = args
                .get("script")
                .and_then(|v| v.as_str())
                .ok_or("Missing 'script'")?;
            let id = args.get("id").and_then(|v| v.as_str());
            let info = manager
                .start(project_dir, script, id, settings, discovered)
                .await?;
            serde_json::to_value(info).map_err(|e| e.to_string())
        }
        "dev_list" => {
            let list = manager.list().await;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "dev_logs" => {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("Missing 'id'")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(80) as usize;
            let only_errors = args
                .get("onlyErrors")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let lines = manager.logs(id, limit, only_errors).await?;
            Ok(json!({ "id": id, "lineCount": lines.len(), "lines": lines }))
        }
        "dev_stop" => {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("Missing 'id'")?;
            let stopped = manager.stop(id).await?;
            Ok(json!({ "id": id, "stopped": stopped }))
        }
        "run_task" => {
            let project_dir = args
                .get("projectDir")
                .and_then(|v| v.as_str())
                .ok_or("Missing 'projectDir'")?;
            let command = args
                .get("command")
                .and_then(|v| v.as_str())
                .ok_or("Missing 'command'")?;
            let cmd_args: Vec<String> = args
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let timeout_sec = args
                .get("timeoutSec")
                .and_then(|v| v.as_u64())
                .unwrap_or(300);
            let use_proxy = args
                .get("useProxy")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let proxy_opt = if use_proxy && settings.proxy.enabled {
                Some(&settings.proxy)
            } else {
                None
            };
            let target_dir = Path::new(project_dir);
            cleanup_sandbox_powershell_cache_dir(target_dir);
            let effective_path = build_effective_path(&settings.toolchains, discovered);
            run_one_shot(
                command,
                &cmd_args,
                target_dir,
                &effective_path,
                proxy_opt,
                timeout_sec,
            )
            .await
        }
        other => Err(format!("Unknown core-devserver tool '{}'", other)),
    }
}

pub async fn execute_builtin_net(
    tool: &str,
    args: &Value,
    settings: &SidecarSettings,
) -> Result<Value, String> {
    let direct = args.get("direct").and_then(|v| v.as_bool()).unwrap_or(false);
    let port_override = args
        .get("proxyPort")
        .and_then(|v| v.as_u64())
        .map(|p| p as u16);

    match tool {
        "http_fetch" => {
            let url = args.get("url").and_then(|v| v.as_str()).ok_or("Missing 'url'")?;
            let method = args
                .get("method")
                .and_then(|v| v.as_str())
                .unwrap_or("GET")
                .to_uppercase();
            let body = args.get("body").and_then(|v| v.as_str()).map(|s| s.to_string());
            let headers = extract_headers(args.get("headers"));

            let (bytes, status, content_type, via_proxy) =
                fetch_bytes_with_smart_proxy(url, &method, &headers, body, &settings.proxy, port_override, direct)
                    .await?;
            let text = String::from_utf8_lossy(&bytes).to_string();
            Ok(json!({
                "ok": (200..400).contains(&status),
                "status": status,
                "contentType": content_type,
                "byteLength": bytes.len(),
                "viaProxy": via_proxy,
                "body": text
            }))
        }
        "download_assets" => {
            let headers = extract_headers(args.get("headers"));
            if let Some(items) = args.get("items").and_then(|v| v.as_array()) {
                let save_dir = args
                    .get("saveDir")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing 'saveDir' for batch download")?;
                fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;

                let mut results = Vec::new();
                for (idx, item) in items.iter().enumerate() {
                    let Some(u) = item.get("url").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let fname = item
                        .get("filename")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| infer_filename_from_url(u, idx));
                    let dest = Path::new(save_dir).join(&fname);
                    match fetch_bytes_with_smart_proxy(
                        u,
                        "GET",
                        &headers,
                        None,
                        &settings.proxy,
                        port_override,
                        direct,
                    )
                    .await
                    {
                        Ok((bytes, status, _, via_proxy)) => {
                            if let Some(p) = dest.parent() {
                                let _ = fs::create_dir_all(p);
                            }
                            fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                            results.push(json!({
                                "url": u,
                                "savePath": dest.to_string_lossy(),
                                "ok": (200..400).contains(&status),
                                "status": status,
                                "bytes": bytes.len(),
                                "viaProxy": via_proxy
                            }));
                        }
                        Err(err) => {
                            results.push(json!({ "url": u, "ok": false, "error": err }));
                        }
                    }
                }
                Ok(json!({ "ok": true, "count": results.len(), "results": results }))
            } else {
                let url = args.get("url").and_then(|v| v.as_str()).ok_or("Missing 'url'")?;
                let save_path = args
                    .get("savePath")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing 'savePath'")?;
                let dest = PathBuf::from(save_path);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let (bytes, status, content_type, via_proxy) = fetch_bytes_with_smart_proxy(
                    url,
                    "GET",
                    &headers,
                    None,
                    &settings.proxy,
                    port_override,
                    direct,
                )
                .await?;
                fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                Ok(json!({
                    "ok": (200..400).contains(&status),
                    "status": status,
                    "contentType": content_type,
                    "savePath": dest.to_string_lossy(),
                    "byteLength": bytes.len(),
                    "viaProxy": via_proxy
                }))
            }
        }
        "inspect_remote_images" => {
            let urls = args
                .get("urls")
                .and_then(|v| v.as_array())
                .ok_or("Missing 'urls' array")?;
            let headers = HashMap::new();
            let mut out = Vec::new();
            for u_val in urls {
                let Some(u) = u_val.as_str() else { continue };
                match fetch_bytes_with_smart_proxy(
                    u,
                    "GET",
                    &headers,
                    None,
                    &settings.proxy,
                    port_override,
                    direct,
                )
                .await
                {
                    Ok((bytes, status, _, via_proxy)) => {
                        let dims = probe_image_dimensions(&bytes);
                        out.push(json!({
                            "url": u,
                            "ok": (200..400).contains(&status),
                            "status": status,
                            "byteLength": bytes.len(),
                            "format": dims.as_ref().map(|d| d.0),
                            "width": dims.as_ref().map(|d| d.1),
                            "height": dims.as_ref().map(|d| d.2),
                            "viaProxy": via_proxy
                        }));
                    }
                    Err(e) => out.push(json!({ "url": u, "ok": false, "error": e })),
                }
            }
            Ok(json!({ "images": out }))
        }
        "pull_drive_file" => {
            let extract_zip = args
                .get("extractZip")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let delete_after_pull = args
                .get("deleteAfterPull")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let dest_dir = args
                .get("destDir")
                .or_else(|| args.get("destPath"))
                .and_then(|v| v.as_str());

            if let Some(raw_items) = args.get("items").and_then(|v| v.as_array()) {
                let batch: Vec<crate::gdrive::BatchDrivePullItem> = raw_items
                    .iter()
                    .filter_map(|it| {
                        let fid = it.get("fileId")?.as_str()?.to_string();
                        Some(crate::gdrive::BatchDrivePullItem {
                            file_id: fid,
                            dest_path: it.get("destPath").and_then(|v| v.as_str()).map(|s| s.to_string()),
                            filename: it.get("filename").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        })
                    })
                    .collect();
                return crate::gdrive::pull_private_drive_batch(
                    batch,
                    dest_dir,
                    extract_zip,
                    delete_after_pull,
                    &settings.proxy,
                )
                .await;
            }

            if let Some(raw_ids) = args.get("fileIds").and_then(|v| v.as_array()) {
                let batch: Vec<crate::gdrive::BatchDrivePullItem> = raw_ids
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|fid| crate::gdrive::BatchDrivePullItem {
                        file_id: fid.to_string(),
                        dest_path: None,
                        filename: None,
                    })
                    .collect();
                return crate::gdrive::pull_private_drive_batch(
                    batch,
                    dest_dir,
                    extract_zip,
                    delete_after_pull,
                    &settings.proxy,
                )
                .await;
            }

            let file_id = args
                .get("fileId")
                .and_then(|v| v.as_str())
                .ok_or("Missing 'fileId' (or batch 'fileIds' / 'items')")?;
            let dest_path = args
                .get("destPath")
                .or_else(|| args.get("destDir"))
                .and_then(|v| v.as_str())
                .ok_or("Missing 'destPath'")?;
            crate::gdrive::pull_private_drive_file(
                file_id,
                dest_path,
                extract_zip,
                delete_after_pull,
                &settings.proxy,
            )
            .await
        }
        "push_drive_file" => {
            let folder_name = args
                .get("folderName")
                .and_then(|v| v.as_str())
                .unwrap_or("_gemini_staging");
            let delete_local = args
                .get("deleteLocal")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let prune_older_than_hours = args
                .get("pruneOlderThanHours")
                .and_then(|v| v.as_u64())
                .unwrap_or(crate::gdrive::DEFAULT_STAGING_PRUNE_HOURS);

            if let Some(raw_items) = args.get("items").and_then(|v| v.as_array()) {
                let batch: Vec<crate::gdrive::BatchDrivePushItem> = raw_items
                    .iter()
                    .filter_map(|it| {
                        let lp = it.get("localPath")?.as_str()?.to_string();
                        Some(crate::gdrive::BatchDrivePushItem {
                            local_path: lp,
                            filename: it
                                .get("filename")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                        })
                    })
                    .collect();
                return crate::gdrive::push_private_drive_batch(
                    batch,
                    folder_name,
                    delete_local,
                    prune_older_than_hours,
                    &settings.proxy,
                )
                .await;
            }

            if let Some(raw_paths) = args.get("localPaths").and_then(|v| v.as_array()) {
                let batch: Vec<crate::gdrive::BatchDrivePushItem> = raw_paths
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|lp| crate::gdrive::BatchDrivePushItem {
                        local_path: lp.to_string(),
                        filename: None,
                    })
                    .collect();
                return crate::gdrive::push_private_drive_batch(
                    batch,
                    folder_name,
                    delete_local,
                    prune_older_than_hours,
                    &settings.proxy,
                )
                .await;
            }

            let local_path = args
                .get("localPath")
                .and_then(|v| v.as_str())
                .ok_or("Missing 'localPath' (or batch 'localPaths' / 'items')")?;
            let custom_filename = args.get("filename").and_then(|v| v.as_str());
            crate::gdrive::push_private_drive_file(
                local_path,
                custom_filename,
                folder_name,
                delete_local,
                prune_older_than_hours,
                &settings.proxy,
            )
            .await
        }
        other => Err(format!("Unknown core-net tool '{}'", other)),
    }
}

async fn run_one_shot(
    program: &str,
    args: &[String],
    cwd: &Path,
    effective_path: &str,
    proxy: Option<&ProxySettings>,
    timeout_sec: u64,
) -> Result<Value, String> {
    use tokio::io::AsyncReadExt;

    let started = std::time::Instant::now();
    let mut cmd = build_windows_aware_command(program, args, effective_path);
    cmd.current_dir(cwd)
        .env("PATH", effective_path)
        .env("USERPROFILE", real_user_home())
        .env("HOME", real_user_home())
        .env("FORCE_COLOR", "0")
        .env("PYTHONIOENCODING", "utf-8")
        .env("npm_config_yes", "true")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new",
        )
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    if let Some(p) = proxy {
        let http_p = format!("http://{}:{}", p.host, p.port);
        let no_proxy = build_no_proxy_env(&p.bypass_domains);
        cmd.env("HTTP_PROXY", &http_p)
            .env("HTTPS_PROXY", &http_p)
            .env("CARGO_HTTP_PROXY", &http_p)
            .env("NO_PROXY", &no_proxy)
            .env("no_proxy", &no_proxy);
    }

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {}", program, e))?;
    let pid = child.id();
    let job = WinJobObject::new();
    if let (Some(j), Some(p)) = (&job, pid) {
        j.assign_pid(p);
    }

    let stdout_buf = Arc::new(Mutex::new(Vec::<u8>::with_capacity(8192)));
    let stderr_buf = Arc::new(Mutex::new(Vec::<u8>::with_capacity(4096)));

    let out_task = child.stdout.take().map(|mut reader| {
        let buf_c = Arc::clone(&stdout_buf);
        tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = reader.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let mut guard = buf_c.lock().await;
                guard.extend_from_slice(&chunk[..n]);
                if guard.len() > 262_144 {
                    let drain_to = guard.len() - 200_000;
                    guard.drain(..drain_to);
                }
            }
        })
    });

    let err_task = child.stderr.take().map(|mut reader| {
        let buf_c = Arc::clone(&stderr_buf);
        tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = reader.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let mut guard = buf_c.lock().await;
                guard.extend_from_slice(&chunk[..n]);
                if guard.len() > 262_144 {
                    let drain_to = guard.len() - 200_000;
                    guard.drain(..drain_to);
                }
            }
        })
    });

    let effective_timeout = timeout_sec.clamp(5, 1200);
    let wait_res = tokio::time::timeout(
        std::time::Duration::from_secs(effective_timeout),
        child.wait(),
    )
    .await;

    match wait_res {
        Ok(Ok(status)) => {
            if let Some(t) = out_task {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(250), t).await;
            }
            if let Some(t) = err_task {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(250), t).await;
            }
            let out_str = strip_ansi(&String::from_utf8_lossy(&stdout_buf.lock().await))
                .trim()
                .to_string();
            let err_str = strip_ansi(&String::from_utf8_lossy(&stderr_buf.lock().await))
                .trim()
                .to_string();
            let code = status.code().unwrap_or(-1);
            Ok(json!({
                "ok": status.success(),
                "exitCode": code,
                "durationMs": started.elapsed().as_millis() as u64,
                "stdout": out_str,
                "stderr": err_str
            }))
        }
        Ok(Err(e)) => Err(format!("Process execution failed: {}", e)),
        Err(_) => {
            // Kill entire child/grandchild process tree first, then preserve all partial output!
            if let Some(p) = pid {
                kill_process_tree(p);
            }
            let _ = child.kill().await;
            drop(job);
            if let Some(t) = out_task {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(200), t).await;
            }
            if let Some(t) = err_task {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(200), t).await;
            }
            let out_str = strip_ansi(&String::from_utf8_lossy(&stdout_buf.lock().await))
                .trim()
                .to_string();
            let err_str = strip_ansi(&String::from_utf8_lossy(&stderr_buf.lock().await))
                .trim()
                .to_string();
            Ok(json!({
                "ok": false,
                "timedOut": true,
                "exitCode": -1,
                "durationMs": started.elapsed().as_millis() as u64,
                "error": format!(
                    "Command '{} {}' timed out after {}s (partial stdout/stderr preserved below)",
                    program,
                    args.join(" "),
                    effective_timeout
                ),
                "stdout": out_str,
                "stderr": err_str
            }))
        }
    }
}

fn extract_headers(val: Option<&Value>) -> HashMap<String, String> {
    val.and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn infer_filename_from_url(url: &str, idx: usize) -> String {
    let without_query = url.split('?').next().unwrap_or(url);
    without_query
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && s.contains('.'))
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("asset_{}.bin", idx))
}

pub fn should_bypass_proxy(url: &str, bypass_rules: &[String]) -> bool {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase();
    if host.is_empty() {
        return false;
    }
    for rule in bypass_rules {
        let r = rule.trim().to_lowercase();
        if r.is_empty() {
            continue;
        }
        if let Some(suffix) = r.strip_prefix("*.") {
            if host == suffix || host.ends_with(&format!(".{}", suffix)) {
                return true;
            }
        } else if let Some(prefix) = r.strip_suffix(".*") {
            if host.starts_with(&format!("{}.", prefix)) {
                return true;
            }
        } else if host == r {
            return true;
        }
    }
    false
}

fn direct_blocked_cache() -> &'static std::sync::Mutex<HashMap<String, std::time::Instant>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<String, std::time::Instant>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn extract_url_host(url: &str) -> String {
    let sep = concat!(":", "//");
    url.split(sep)
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase()
}

fn is_host_direct_blocked(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    if let Ok(mut map) = direct_blocked_cache().lock() {
        if let Some(&ts) = map.get(host) {
            if ts.elapsed() < std::time::Duration::from_secs(600) {
                return true;
            }
            map.remove(host);
        }
    }
    false
}

fn mark_host_direct_blocked(host: &str) {
    if !host.is_empty() {
        if let Ok(mut map) = direct_blocked_cache().lock() {
            map.insert(host.to_string(), std::time::Instant::now());
        }
    }
}

fn clear_host_direct_blocked(host: &str) {
    if !host.is_empty() {
        if let Ok(mut map) = direct_blocked_cache().lock() {
            map.remove(host);
        }
    }
}

/// Direct-first smart HTTP engine (UTF-8 string body wrapper).
pub async fn fetch_bytes_with_smart_proxy(
    url: &str,
    method: &str,
    headers: &HashMap<String, String>,
    body: Option<String>,
    proxy_cfg: &ProxySettings,
    port_override: Option<u16>,
    force_direct: bool,
) -> Result<(Vec<u8>, u16, String, String), String> {
    fetch_raw_with_smart_proxy(
        url,
        method,
        headers,
        body.map(|s| s.into_bytes()),
        proxy_cfg,
        port_override,
        force_direct,
    )
    .await
}

/// Direct-first smart HTTP engine supporting raw binary request payloads (e.g. multipart uploads):
/// probes direct connection first (2.5s handshake timeout with 10-minute per-host reachability cache),
/// and falls back automatically to local proxy on failure.
pub async fn fetch_raw_with_smart_proxy(
    url: &str,
    method: &str,
    headers: &HashMap<String, String>,
    body: Option<Vec<u8>>,
    proxy_cfg: &ProxySettings,
    port_override: Option<u16>,
    force_direct: bool,
) -> Result<(Vec<u8>, u16, String, String), String> {
    let sep = concat!(":", "//");
    let host = extract_url_host(url);
    let proxy_allowed = !force_direct
        && (port_override.is_some()
            || (proxy_cfg.enabled && !should_bypass_proxy(url, &proxy_cfg.bypass_domains)));

    let port = port_override.unwrap_or(proxy_cfg.port);
    let s5 = format!("socks5h{}{}:{}", sep, proxy_cfg.host, port);
    let hp = format!("http{}{}:{}", sep, proxy_cfg.host, port);
    let proxy_list: Vec<(String, Option<String>)> = match proxy_cfg.scheme.as_str() {
        "socks5h" => vec![(s5.clone(), Some(s5))],
        "http" => vec![(hp.clone(), Some(hp))],
        _ => vec![(s5.clone(), Some(s5)), (hp.clone(), Some(hp))],
    };

    let mut candidates: Vec<(String, Option<String>)> = Vec::new();
    if force_direct || !proxy_allowed {
        candidates.push(("direct".to_string(), None));
    } else if port_override.is_some() {
        candidates.extend(proxy_list);
        candidates.push(("direct".to_string(), None));
    } else {
        if !is_host_direct_blocked(&host) {
            candidates.push(("direct".to_string(), None));
        }
        candidates.extend(proxy_list);
        if candidates.is_empty() {
            candidates.push(("direct".to_string(), None));
        }
    }

    let total_candidates = candidates.len();
    let mut last_err = String::new();
    for (idx, (label, proxy_url)) in candidates.into_iter().enumerate() {
        let is_direct_probe = proxy_url.is_none() && idx + 1 < total_candidates;
        let mut builder = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(90))
            .user_agent("GeminiSidecar/0.1");
        if is_direct_probe {
            builder = builder.connect_timeout(std::time::Duration::from_millis(2500));
        }
        if let Some(p_url) = proxy_url.clone() {
            match reqwest::Proxy::all(&p_url) {
                Ok(px) => builder = builder.proxy(px),
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            }
        } else {
            builder = builder.no_proxy();
        }
        let client = match builder.build() {
            Ok(c) => c,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };

        let req_method = reqwest::Method::from_bytes(method.as_bytes())
            .unwrap_or(reqwest::Method::GET);
        let mut req = client.request(req_method, url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(b) = &body {
            req = req.body(b.clone());
        }

        match req.send().await {
            Ok(resp) => {
                if proxy_url.is_none() {
                    clear_host_direct_blocked(&host);
                }
                let status = resp.status().as_u16();
                let ct = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let bytes = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
                return Ok((bytes, status, ct, label));
            }
            Err(e) => {
                if is_direct_probe && (e.is_connect() || e.is_timeout()) {
                    mark_host_direct_blocked(&host);
                }
                last_err = format!("{} failed: {}", label, e);
            }
        }
    }

    Err(last_err)
}

/// Lightweight zero-dependency binary header parser for PNG, GIF, WebP, and JPEG dimensions.
pub fn probe_image_dimensions(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some(("png", w, h));
    }
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some(("gif", w, h));
    }
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let chunk = &bytes[12..16];
        if chunk == b"VP8X" {
            let w = 1 + (bytes[24] as u32 | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
            let h = 1 + (bytes[27] as u32 | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
            return Some(("webp", w, h));
        } else if chunk == b"VP8 " && bytes.len() >= 30 {
            let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3fff) as u32;
            let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3fff) as u32;
            return Some(("webp", w, h));
        }
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
                i += 2;
                continue;
            }
            let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
                && i + 8 < bytes.len()
            {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some(("jpeg", w, h));
            }
            if seg_len < 2 {
                break;
            }
            i += 2 + seg_len;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_no_proxy_builder() {
        let rules = vec![
            "localhost".to_string(),
            "127.*".to_string(),
            "*.tuwan.com".to_string(),
            "*.aliyuncs.com".to_string(),
        ];
        let np = build_no_proxy_env(&rules);
        assert!(np.contains("localhost"));
        assert!(np.contains("127.0.0.1"));
        assert!(np.contains(".tuwan.com"));
        assert!(np.contains(".aliyuncs.com"));
        assert!(!np.contains("127.*"));
    }

    #[test]
    fn test_resolve_windows_cmd_script() {
        let temp = std::env::temp_dir().join(format!("gsc_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp);
        let fake_cmd = temp.join("dh.cmd");
        fs::write(&fake_cmd, "@echo off\r\necho ok\r\n").unwrap();

        let (resolved, is_batch) = resolve_windows_executable("dh", &temp.to_string_lossy());
        assert!(is_batch);
        assert!(resolved.to_lowercase().ends_with("dh.cmd"));

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn test_cleanup_sandbox_powershell_cache_only() {
        let temp = std::env::temp_dir().join(format!("gsc_cache_test_{}", std::process::id()));
        let nested = temp.join("Microsoft").join("Windows").join("PowerShell");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("ModuleAnalysisCache"), b"cache").unwrap();

        cleanup_sandbox_powershell_cache_dir(&temp);
        assert!(!temp.join("Microsoft").exists());

        let _ = fs::remove_dir_all(&temp);
    }
}
