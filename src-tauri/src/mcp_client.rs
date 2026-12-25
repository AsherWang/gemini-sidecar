use crate::builtins::{build_windows_aware_command, strip_ansi};
use crate::config::{build_effective_path, real_user_home};
use crate::models::{
    McpServerSpec, McpToolSchema, McpTransport, ServerRuntimeStatus, SidecarSettings,
    ToolchainPaths,
};
use crate::win_job::{kill_process_tree, WinJobObject};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{oneshot, Mutex};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub struct StdioSession {
    pub spec: McpServerSpec,
    pub pid: Option<u32>,
    pub server_version: Option<String>,
    pub tools: Vec<McpToolSchema>,
    pub stderr_tail: Arc<Mutex<VecDeque<String>>>,
    pub last_error: Arc<Mutex<Option<String>>>,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    next_id: AtomicU64,
    child: Arc<Mutex<Child>>,
    _job: Option<WinJobObject>,
}

impl StdioSession {
    pub async fn connect(
        spec: &McpServerSpec,
        settings: &SidecarSettings,
        discovered: &ToolchainPaths,
    ) -> Result<Arc<Self>, String> {
        let raw_cmd = spec
            .command
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("[{}] Missing stdio command", spec.name))?;

        let effective_path = build_effective_path(&settings.toolchains, discovered);
        let resolved_prog = resolve_program_with_toolchains(raw_cmd, settings, discovered);

        let mut cmd = build_windows_aware_command(&resolved_prog, &spec.args, &effective_path);
        if let Some(cwd) = &spec.cwd {
            if std::path::Path::new(cwd).is_dir() {
                cmd.current_dir(cwd);
            }
        }
        cmd.env("PATH", &effective_path)
            .env("USERPROFILE", real_user_home())
            .env("HOME", real_user_home())
            .env("PYTHONIOENCODING", "utf-8")
            .env("npm_config_yes", "true")
            .envs(&spec.env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        if spec.use_proxy && settings.proxy.enabled {
            let http_proxy = format!("http://{}:{}", settings.proxy.host, settings.proxy.port);
            let all_proxy = if settings.proxy.scheme == "socks5h" {
                format!("socks5h://{}:{}", settings.proxy.host, settings.proxy.port)
            } else {
                http_proxy.clone()
            };
            let no_proxy = crate::builtins::build_no_proxy_env(&settings.proxy.bypass_domains);
            cmd.env("HTTP_PROXY", &http_proxy)
                .env("HTTPS_PROXY", &http_proxy)
                .env("ALL_PROXY", &all_proxy)
                .env("NO_PROXY", &no_proxy)
                .env("no_proxy", &no_proxy);
        }

        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("[{}] Failed to spawn '{}': {}", spec.name, resolved_prog, e))?;
        let pid = child.id();
        let job = WinJobObject::new();
        if let (Some(j), Some(p)) = (&job, pid) {
            j.assign_pid(p);
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("[{}] Failed to capture stdin", spec.name))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("[{}] Failed to capture stdout", spec.name))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| format!("[{}] Failed to capture stderr", spec.name))?;

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(80)));
        let last_error = Arc::new(Mutex::new(None::<String>));

        // Background stderr collector (surfaces npx/uvx download progress & startup errors)
        {
            let tail_c = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let clean = strip_ansi(&line);
                    if clean.trim().is_empty() {
                        continue;
                    }
                    let mut guard = tail_c.lock().await;
                    if guard.len() >= 80 {
                        guard.pop_front();
                    }
                    guard.push_back(clean);
                }
            });
        }

        // Background stdout JSON-RPC demuxer
        {
            let pending_c = Arc::clone(&pending);
            let err_c = Arc::clone(&last_error);
            let server_name = spec.name.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.starts_with('{') {
                        continue;
                    }
                    let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                        continue;
                    };
                    if let Some(id) = msg.get("id").and_then(|v| v.as_u64()) {
                        if let Some(tx) = pending_c.lock().await.remove(&id) {
                            if let Some(err_obj) = msg.get("error") {
                                let err_msg = err_obj
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| err_obj.to_string());
                                let _ = tx.send(Err(err_msg));
                            } else {
                                let _ = tx.send(Ok(msg.get("result").cloned().unwrap_or(Value::Null)));
                            }
                        }
                    }
                }
                let disconnect_msg = format!("[{}] Stdio stream closed", server_name);
                *err_c.lock().await = Some(disconnect_msg.clone());
                let mut map = pending_c.lock().await;
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(disconnect_msg.clone()));
                }
            });
        }

        let mut session = Self {
            spec: spec.clone(),
            pid,
            server_version: None,
            tools: Vec::new(),
            stderr_tail,
            last_error,
            stdin: Arc::new(Mutex::new(stdin)),
            pending,
            next_id: AtomicU64::new(1),
            child: Arc::new(Mutex::new(child)),
            _job: job,
        };

        let init_res = session
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "gemini-sidecar", "version": env!("CARGO_PKG_VERSION") }
                }),
                35_000,
            )
            .await?;

        session.server_version = init_res
            .get("serverInfo")
            .and_then(|s| s.get("version"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        session
            .notify("notifications/initialized", json!({}))
            .await?;
        session.tools = session.fetch_all_tools().await?;

        Ok(Arc::new(session))
    }

    pub async fn is_alive(&self) -> bool {
        let mut guard = self.child.lock().await;
        matches!(guard.try_wait(), Ok(None))
    }

    pub async fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        let mut line = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut guard = self.stdin.lock().await;
        guard
            .write_all(line.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        guard.flush().await.map_err(|e| e.to_string())
    }

    pub async fn request(&self, method: &str, params: Value, timeout_ms: u64) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        let mut line = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        line.push('\n');

        {
            let mut guard = self.stdin.lock().await;
            if let Err(e) = guard.write_all(line.as_bytes()).await {
                self.pending.lock().await.remove(&id);
                return Err(format!("[{}] Write failed: {}", self.spec.name, e));
            }
            let _ = guard.flush().await;
        }

        match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(format!("[{}] Request channel closed", self.spec.name)),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                let _ = self
                    .notify(
                        "notifications/cancelled",
                        json!({ "requestId": id, "reason": "Timed out in Gemini Sidecar" }),
                    )
                    .await;
                Err(format!(
                    "[{}] Request '{}' timed out after {}ms",
                    self.spec.name, method, timeout_ms
                ))
            }
        }
    }

    pub async fn fetch_all_tools(&self) -> Result<Vec<McpToolSchema>, String> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let res = self.request("tools/list", params, 25_000).await?;
            if let Some(arr) = res.get("tools").and_then(|v| v.as_array()) {
                for t in arr {
                    if let Some(name) = t.get("name").and_then(|v| v.as_str()) {
                        all.push(McpToolSchema {
                            name: name.to_string(),
                            description: t
                                .get("description")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            input_schema: t
                                .get("inputSchema")
                                .cloned()
                                .unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
                        });
                    }
                }
            }
            cursor = res
                .get("nextCursor")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            if cursor.is_none() {
                break;
            }
        }
        Ok(all)
    }

    pub async fn shutdown(&self) {
        if let Some(pid) = self.pid {
            kill_process_tree(pid);
        }
        let _ = self.child.lock().await.kill().await;
    }
}

pub struct HttpSession {
    pub spec: McpServerSpec,
    pub server_version: Option<String>,
    pub tools: Vec<McpToolSchema>,
    session_id: Mutex<Option<String>>,
    next_id: AtomicU64,
    client: reqwest::Client,
}

impl HttpSession {
    pub async fn connect(spec: &McpServerSpec, settings: &SidecarSettings) -> Result<Arc<Self>, String> {
        let url = spec
            .url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("[{}] Missing HTTP MCP URL", spec.name))?;

        let mut builder = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(65))
            .user_agent("GeminiSidecar/0.1");

        if spec.use_proxy && settings.proxy.enabled {
            let p_url = if settings.proxy.scheme == "socks5h" {
                format!("socks5h://{}:{}", settings.proxy.host, settings.proxy.port)
            } else {
                format!("http://{}:{}", settings.proxy.host, settings.proxy.port)
            };
            if let Ok(px) = reqwest::Proxy::all(&p_url) {
                builder = builder.proxy(px);
            }
        } else {
            builder = builder.no_proxy();
        }

        let client = builder.build().map_err(|e| e.to_string())?;
        let mut session = Self {
            spec: spec.clone(),
            server_version: None,
            tools: Vec::new(),
            session_id: Mutex::new(None),
            next_id: AtomicU64::new(1),
            client,
        };

        let init_res = session
            .post_rpc(
                url,
                json!({
                    "jsonrpc": "2.0",
                    "id": session.next_id.fetch_add(1, Ordering::SeqCst),
                    "method": "initialize",
                    "params": {
                        "protocolVersion": "2024-11-05",
                        "capabilities": {},
                        "clientInfo": { "name": "gemini-sidecar", "version": env!("CARGO_PKG_VERSION") }
                    }
                }),
                true,
            )
            .await?;

        session.server_version = init_res
            .get("serverInfo")
            .and_then(|s| s.get("version"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let _ = session
            .post_rpc(
                url,
                json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/initialized",
                    "params": {}
                }),
                false,
            )
            .await;

        session.tools = session.fetch_all_tools().await?;
        Ok(Arc::new(session))
    }

    async fn post_rpc(&self, url: &str, body: Value, expect_reply: bool) -> Result<Value, String> {
        let mut req = self
            .client
            .post(url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");

        for (k, v) in &self.spec.headers {
            req = req.header(k, v);
        }
        if let Some(sid) = self.session_id.lock().await.clone() {
            req = req.header("Mcp-Session-Id", sid);
        }

        let resp = req
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("[{}] HTTP error: {}", self.spec.name, e))?;

        if let Some(new_sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session_id.lock().await = Some(new_sid.to_string());
        }

        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            return Err(format!(
                "[{}] HTTP {}: {}",
                self.spec.name,
                status.as_u16(),
                err_body
            ));
        }

        if !expect_reply {
            return Ok(Value::Null);
        }

        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        let text = resp.text().await.map_err(|e| e.to_string())?;

        if ct.contains("text/event-stream") {
            for line in text.lines() {
                if let Some(data) = line.strip_prefix("data:") {
                    let trimmed = data.trim();
                    if trimmed.starts_with('{') {
                        if let Ok(msg) = serde_json::from_str::<Value>(trimmed) {
                            if let Some(err) = msg.get("error") {
                                return Err(err.to_string());
                            }
                            if let Some(res) = msg.get("result") {
                                return Ok(res.clone());
                            }
                        }
                    }
                }
            }
            Err(format!("[{}] No JSON-RPC result found in SSE response", self.spec.name))
        } else {
            let msg: Value = serde_json::from_str(&text)
                .map_err(|e| format!("[{}] Invalid JSON response: {}", self.spec.name, e))?;
            if let Some(err) = msg.get("error") {
                return Err(err.to_string());
            }
            Ok(msg.get("result").cloned().unwrap_or(Value::Null))
        }
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let url = self.spec.url.as_deref().ok_or("Missing URL")?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.post_rpc(
            url,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params
            }),
            true,
        )
        .await
    }

    pub async fn fetch_all_tools(&self) -> Result<Vec<McpToolSchema>, String> {
        let res = self.request("tools/list", json!({})).await?;
        let mut out = Vec::new();
        if let Some(arr) = res.get("tools").and_then(|v| v.as_array()) {
            for t in arr {
                if let Some(name) = t.get("name").and_then(|v| v.as_str()) {
                    out.push(McpToolSchema {
                        name: name.to_string(),
                        description: t
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        input_schema: t
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
                    });
                }
            }
        }
        Ok(out)
    }
}

pub enum ActiveSession {
    Stdio(Arc<StdioSession>),
    Http(Arc<HttpSession>),
}

#[derive(Default)]
pub struct ExternalMcpPool {
    sessions: Mutex<HashMap<String, ActiveSession>>,
    errors: Mutex<HashMap<String, String>>,
}

impl ExternalMcpPool {
    pub async fn ensure_connected(
        &self,
        spec: &McpServerSpec,
        settings: &SidecarSettings,
        discovered: &ToolchainPaths,
    ) -> Result<ActiveSession, String> {
        let mut stale_stdio: Option<Arc<StdioSession>> = None;
        {
            let mut guard = self.sessions.lock().await;
            if let Some(existing) = guard.get(&spec.name) {
                match existing {
                    ActiveSession::Stdio(s) => {
                        if s.is_alive().await {
                            return Ok(ActiveSession::Stdio(Arc::clone(s)));
                        }
                        stale_stdio = Some(Arc::clone(s));
                        guard.remove(&spec.name);
                    }
                    ActiveSession::Http(h) => return Ok(ActiveSession::Http(Arc::clone(h))),
                }
            }
        }
        if let Some(dead) = stale_stdio {
            dead.shutdown().await;
        }

        let connected = match spec.transport {
            McpTransport::Stdio => {
                let s = StdioSession::connect(spec, settings, discovered).await;
                match s {
                    Ok(sess) => ActiveSession::Stdio(sess),
                    Err(e) => {
                        self.errors.lock().await.insert(spec.name.clone(), e.clone());
                        return Err(e);
                    }
                }
            }
            McpTransport::StreamableHttp => {
                let h = HttpSession::connect(spec, settings).await;
                match h {
                    Ok(sess) => ActiveSession::Http(sess),
                    Err(e) => {
                        self.errors.lock().await.insert(spec.name.clone(), e.clone());
                        return Err(e);
                    }
                }
            }
            McpTransport::Builtin => return Err("Builtin servers do not use ExternalMcpPool".into()),
        };

        self.errors.lock().await.remove(&spec.name);
        let cloned = match &connected {
            ActiveSession::Stdio(s) => ActiveSession::Stdio(Arc::clone(s)),
            ActiveSession::Http(h) => ActiveSession::Http(Arc::clone(h)),
        };
        self.sessions.lock().await.insert(spec.name.clone(), connected);
        Ok(cloned)
    }

    pub async fn call_tool(
        &self,
        spec: &McpServerSpec,
        tool: &str,
        arguments: Value,
        timeout_ms: u64,
        settings: &SidecarSettings,
        discovered: &ToolchainPaths,
    ) -> Result<Value, String> {
        let session = self.ensure_connected(spec, settings, discovered).await?;
        let params = json!({
            "name": tool,
            "arguments": arguments
        });

        let first_attempt = match &session {
            ActiveSession::Stdio(s) => s.request("tools/call", params.clone(), timeout_ms).await,
            ActiveSession::Http(h) => h.request("tools/call", params.clone()).await,
        };

        match first_attempt {
            Ok(val) => Ok(val),
            Err(err) => {
                let should_reconnect = match &session {
                    ActiveSession::Stdio(s) => {
                        !s.is_alive().await || is_stdio_transport_broken(&err)
                    }
                    ActiveSession::Http(_) => is_http_session_expired(&err),
                };
                if !should_reconnect {
                    return Err(err);
                }

                // Transparently heal crashed / post-sleep broken MCP session and retry once
                self.disconnect(&spec.name).await;
                let fresh = self.ensure_connected(spec, settings, discovered).await?;
                match fresh {
                    ActiveSession::Stdio(s) => s.request("tools/call", params, timeout_ms).await,
                    ActiveSession::Http(h) => h.request("tools/call", params).await,
                }
            }
        }
    }

    pub async fn disconnect(&self, name: &str) {
        if let Some(removed) = self.sessions.lock().await.remove(name) {
            if let ActiveSession::Stdio(s) = removed {
                s.shutdown().await;
            }
        }
    }

    pub async fn shutdown_all(&self) {
        let mut guard = self.sessions.lock().await;
        for (_, sess) in guard.drain() {
            if let ActiveSession::Stdio(s) = sess {
                s.shutdown().await;
            }
        }
    }

    pub async fn status_for(&self, spec: &McpServerSpec) -> ServerRuntimeStatus {
        let summary_target = match spec.transport {
            McpTransport::Stdio => format!(
                "{} {}",
                spec.command.as_deref().unwrap_or(""),
                spec.args.join(" ")
            )
            .trim()
            .to_string(),
            McpTransport::StreamableHttp => spec.url.clone().unwrap_or_default(),
            McpTransport::Builtin => "In-process Rust Native".to_string(),
        };

        if !spec.enabled {
            return ServerRuntimeStatus {
                name: spec.name.clone(),
                transport: spec.transport.clone(),
                enabled: false,
                builtin: false,
                state: "disabled".to_string(),
                tool_count: 0,
                pid: None,
                server_version: None,
                last_error: None,
                stderr_tail: Vec::new(),
                use_proxy: spec.use_proxy,
                summary_target,
                spec: Some(spec.clone()),
                tools: Vec::new(),
            };
        }

        let last_pool_err = self.errors.lock().await.get(&spec.name).cloned();
        let guard = self.sessions.lock().await;
        if let Some(active) = guard.get(&spec.name) {
            match active {
                ActiveSession::Stdio(s) => {
                    let alive = s.is_alive().await;
                    let tail: Vec<String> = s.stderr_tail.lock().await.iter().cloned().collect();
                    let err = s.last_error.lock().await.clone().or(last_pool_err);
                    return ServerRuntimeStatus {
                        name: spec.name.clone(),
                        transport: McpTransport::Stdio,
                        enabled: true,
                        builtin: false,
                        state: if alive {
                            "connected".to_string()
                        } else {
                            "error".to_string()
                        },
                        tool_count: s.tools.len(),
                        pid: if alive { s.pid } else { None },
                        server_version: s.server_version.clone(),
                        last_error: err,
                        stderr_tail: tail,
                        use_proxy: spec.use_proxy,
                        summary_target,
                        spec: Some(spec.clone()),
                        tools: s.tools.clone(),
                    };
                }
                ActiveSession::Http(h) => {
                    return ServerRuntimeStatus {
                        name: spec.name.clone(),
                        transport: McpTransport::StreamableHttp,
                        enabled: true,
                        builtin: false,
                        state: "connected".to_string(),
                        tool_count: h.tools.len(),
                        pid: None,
                        server_version: h.server_version.clone(),
                        last_error: last_pool_err,
                        stderr_tail: Vec::new(),
                        use_proxy: spec.use_proxy,
                        summary_target,
                        spec: Some(spec.clone()),
                        tools: h.tools.clone(),
                    };
                }
            }
        }

        ServerRuntimeStatus {
            name: spec.name.clone(),
            transport: spec.transport.clone(),
            enabled: true,
            builtin: false,
            state: if last_pool_err.is_some() {
                "error".to_string()
            } else {
                "idle".to_string()
            },
            tool_count: 0,
            pid: None,
            server_version: None,
            last_error: last_pool_err,
            stderr_tail: Vec::new(),
            use_proxy: spec.use_proxy,
            summary_target,
            spec: Some(spec.clone()),
            tools: Vec::new(),
        }
    }
}

fn resolve_program_with_toolchains(
    raw_cmd: &str,
    settings: &SidecarSettings,
    discovered: &ToolchainPaths,
) -> String {
    let lower = raw_cmd.trim().to_lowercase();
    match lower.as_str() {
        "node" | "node.exe" => settings
            .toolchains
            .node_path
            .clone()
            .or_else(|| discovered.node_path.clone())
            .unwrap_or_else(|| raw_cmd.to_string()),
        "npx" | "npx.cmd" => settings
            .toolchains
            .npx_path
            .clone()
            .or_else(|| discovered.npx_path.clone())
            .unwrap_or_else(|| raw_cmd.to_string()),
        "npm" | "npm.cmd" => settings
            .toolchains
            .npm_path
            .clone()
            .or_else(|| discovered.npm_path.clone())
            .unwrap_or_else(|| raw_cmd.to_string()),
        "pnpm" | "pnpm.cmd" => settings
            .toolchains
            .pnpm_path
            .clone()
            .or_else(|| discovered.pnpm_path.clone())
            .unwrap_or_else(|| raw_cmd.to_string()),
        "uvx" | "uvx.exe" => settings
            .toolchains
            .uvx_path
            .clone()
            .or_else(|| discovered.uvx_path.clone())
            .unwrap_or_else(|| raw_cmd.to_string()),
        "python" | "python3" | "python.exe" => settings
            .toolchains
            .python_path
            .clone()
            .or_else(|| discovered.python_path.clone())
            .unwrap_or_else(|| raw_cmd.to_string()),
        _ => raw_cmd.to_string(),
    }
}

fn is_stdio_transport_broken(err: &str) -> bool {
    err.contains("Write failed:")
        || err.contains("Request channel closed")
        || err.contains("Stdio stream closed")
}

fn is_http_session_expired(err: &str) -> bool {
    let lower = err.to_lowercase();
    (err.contains("HTTP 404") || err.contains("HTTP 410"))
        || (err.contains("HTTP 400") && lower.contains("session"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_transport_broken_detection() {
        assert!(is_stdio_transport_broken("[dd] Write failed: broken pipe"));
        assert!(is_stdio_transport_broken("[dd] Request channel closed"));
        assert!(is_stdio_transport_broken("[dd] Stdio stream closed"));
        assert!(!is_stdio_transport_broken("[dd] Request 'tools/call' timed out after 90000ms"));
        assert!(!is_stdio_transport_broken("Invalid argument 'url'"));
    }
}
