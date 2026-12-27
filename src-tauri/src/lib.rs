pub mod bridge;
pub mod builtins;
pub mod config;
pub mod gdrive;
pub mod mcp_client;
pub mod models;
pub mod redact;
pub mod win_job;
pub mod win_ui;

use crate::bridge::{
    discover_sandbox_users, generate_skill_bootstrap_prompt, inject_bridges,
    start_ipc_background_loop, unwrap_and_spill_response,
};
use crate::builtins::{
    builtin_devserver_tools, builtin_git_tools, builtin_net_tools, execute_builtin_devserver,
    execute_builtin_git, execute_builtin_net, DevServerManager,
};
use crate::win_ui::{builtin_window_tools, execute_builtin_window};
use crate::config::{
    app_data_dir, discover_toolchains, load_servers, load_settings, save_servers, save_settings,
    scan_external_mcp_configs,
};
use crate::mcp_client::ExternalMcpPool;
use crate::models::{
    AppUpdateStatus, BridgeTargetStatus, CallLogEntry, DashboardSnapshot, DevServerInfo,
    GDriveAuthStatus, ImportCandidate, McpServerSpec, McpToolSchema, McpTransport,
    ProxySettings, ServerRuntimeStatus, SidecarSettings, ToolchainPaths,
};
use chrono::Utc;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct SidecarHub {
    pub settings: Mutex<SidecarSettings>,
    pub discovered_toolchains: Mutex<ToolchainPaths>,
    pub servers: Mutex<Vec<McpServerSpec>>,
    pub mcp_pool: ExternalMcpPool,
    pub dev_servers: DevServerManager,
    pub call_logs: Mutex<VecDeque<CallLogEntry>>,
    pub latest_remote_version: Mutex<Option<String>>,
    app_handle: std::sync::OnceLock<tauri::AppHandle>,
}

impl SidecarHub {
    pub fn new() -> Self {
        let settings = load_settings();
        let servers = load_servers();
        let discovered = discover_toolchains();
        Self {
            settings: Mutex::new(settings),
            discovered_toolchains: Mutex::new(discovered),
            servers: Mutex::new(servers),
            mcp_pool: ExternalMcpPool::default(),
            dev_servers: DevServerManager::default(),
            call_logs: Mutex::new(VecDeque::with_capacity(200)),
            latest_remote_version: Mutex::new(None),
            app_handle: std::sync::OnceLock::new(),
        }
    }

    pub fn bind_app_handle(&self, handle: tauri::AppHandle) {
        let _ = self.app_handle.set(handle);
    }

    pub fn emit_state_changed(&self) {
        if let Some(app) = self.app_handle.get() {
            let _ = app.emit("sidecar-state-changed", ());
        }
    }

    pub async fn reload_from_disk(&self) {
        *self.settings.lock().await = load_settings();
        *self.servers.lock().await = load_servers();
        *self.discovered_toolchains.lock().await = discover_toolchains();
        self.emit_state_changed();
    }

    pub async fn all_server_statuses(&self) -> Vec<ServerRuntimeStatus> {
        let settings = self.settings.lock().await.clone();
        let mut out = Vec::new();

        // 1. Built-in in-process servers
        let builtins_meta = [
            (
                "core-git",
                settings.builtins.core_git,
                builtin_git_tools(),
                "In-process Git workflow (language-agnostic)",
            ),
            (
                "core-devserver",
                settings.builtins.core_devserver,
                builtin_devserver_tools(),
                "Stateful DevServers & Win32 Job Object task runner",
            ),
            (
                "core-net",
                settings.builtins.core_net,
                builtin_net_tools(),
                "SOCKS5h/HTTP proxy auto-negotiated downloader, image probe & bidirectional private Drive relay",
            ),
            (
                "core-window",
                settings.builtins.core_window,
                builtin_window_tools(),
                "Win32 DWM targeted window screenshot & millisecond input sequences",
            ),
        ];

        for (name, enabled, tools, desc) in builtins_meta {
            out.push(ServerRuntimeStatus {
                name: name.to_string(),
                transport: McpTransport::Builtin,
                enabled,
                builtin: true,
                state: if enabled {
                    "connected".to_string()
                } else {
                    "disabled".to_string()
                },
                tool_count: tools.len(),
                pid: Some(std::process::id()),
                server_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                last_error: None,
                stderr_tail: Vec::new(),
                use_proxy: name == "core-net" && settings.proxy.enabled,
                summary_target: desc.to_string(),
                spec: None,
                tools: if enabled { tools } else { Vec::new() },
            });
        }

        // 2. User-configured external MCP servers
        let specs = self.servers.lock().await.clone();
        for spec in &specs {
            out.push(self.mcp_pool.status_for(spec).await);
        }

        out
    }

    pub async fn build_brief_markdown(&self) -> String {
        let settings = self.settings.lock().await.clone();
        let discovered = self.discovered_toolchains.lock().await.clone();
        let remote_ver = self.latest_remote_version.lock().await.clone();
        let update_badge = match remote_ver {
            Some(ref v) if v != env!("CARGO_PKG_VERSION") => {
                format!(" | `updateAvailable=v{}` (upgrade in 偏好设置 → 版本更新)", v)
            }
            _ => String::new(),
        };
        let mut lines = vec![
            "# Gemini Sidecar Active MCP Servers".to_string(),
            format!(
                "> Host: `v{}`{} | `skillRev={}` | `actions={}`",
                env!("CARGO_PKG_VERSION"),
                update_badge,
                crate::bridge::SKILL_TEMPLATE_REV,
                crate::bridge::SUPPORTED_IPC_ACTIONS
            ),
            String::new(),
        ];

        let builtins = [
            ("core-git", settings.builtins.core_git, builtin_git_tools()),
            (
                "core-devserver",
                settings.builtins.core_devserver,
                builtin_devserver_tools(),
            ),
            ("core-net", settings.builtins.core_net, builtin_net_tools()),
            (
                "core-window",
                settings.builtins.core_window,
                builtin_window_tools(),
            ),
        ];
        for (name, enabled, tools) in builtins {
            if !enabled {
                continue;
            }
            let tool_names: Vec<String> = tools.into_iter().map(|t| t.name).collect();
            let tag = if name == "core-net" {
                if crate::gdrive::current_gdrive_status().authorized {
                    "builtin, driveOAuth=bound"
                } else {
                    "builtin, driveOAuth=unbound"
                }
            } else {
                "builtin"
            };
            lines.push(format!(
                "- **{}** (`{}`): {}",
                name,
                tag,
                tool_names.join(", ")
            ));
        }

        let specs = self.servers.lock().await.clone();
        for spec in specs.into_iter().filter(|s| s.enabled) {
            match self
                .mcp_pool
                .ensure_connected(&spec, &settings, &discovered)
                .await
            {
                Ok(sess) => {
                    let tool_names: Vec<String> = match sess {
                        crate::mcp_client::ActiveSession::Stdio(s) => {
                            s.tools.iter().map(|t| t.name.clone()).collect()
                        }
                        crate::mcp_client::ActiveSession::Http(h) => {
                            h.tools.iter().map(|t| t.name.clone()).collect()
                        }
                    };
                    let preview = if tool_names.len() > 18 {
                        format!(
                            "{}, ... (+{} more)",
                            tool_names[..18].join(", "),
                            tool_names.len() - 18
                        )
                    } else {
                        tool_names.join(", ")
                    };
                    lines.push(format!(
                        "- **{}** (`{:?}`, {} tools): {}",
                        spec.name,
                        spec.transport,
                        tool_names.len(),
                        preview
                    ));
                }
                Err(err) => {
                    lines.push(format!("- **{}** (`ERROR`): {}", spec.name, err));
                }
            }
        }

        lines.push(String::new());
        lines.push("## Host Routing Notes".to_string());
        lines.push(
            "- Inspect full tool schemas, `usageNotes`, and `examples` via `gsc.ps1 schema <server> <tool>`; combine >=2 calls via `gsc.ps1 batch_read '[...]'` (read-only) or `gsc.ps1 batch '{...}'` (sequential `{{stepId.field}}` chaining)."
                .to_string(),
        );
        if settings.builtins.core_window && settings.builtins.core_net {
            lines.push(
                "- Local screenshot multimodal loop: chain `core-window` `capture_window` -> `core-net` `push_drive_file` (`localPath: '{{cap.savedPath}}'`) -> Cloud `drive:download_file_content` -> Cloud `view_file` (when `driveOAuth=bound`)."
                    .to_string(),
            );
        }
        lines.join("\n")
    }

    pub async fn get_server_tools(&self, server_name: &str) -> Result<Vec<McpToolSchema>, String> {
        let settings = self.settings.lock().await.clone();
        match server_name {
            "core-git" => {
                if !settings.builtins.core_git {
                    return Err("Built-in server 'core-git' is disabled".into());
                }
                return Ok(builtin_git_tools());
            }
            "core-devserver" => {
                if !settings.builtins.core_devserver {
                    return Err("Built-in server 'core-devserver' is disabled".into());
                }
                return Ok(builtin_devserver_tools());
            }
            "core-net" => {
                if !settings.builtins.core_net {
                    return Err("Built-in server 'core-net' is disabled".into());
                }
                return Ok(builtin_net_tools());
            }
            "core-window" => {
                if !settings.builtins.core_window {
                    return Err("Built-in server 'core-window' is disabled".into());
                }
                return Ok(builtin_window_tools());
            }
            _ => {}
        }

        let spec = self
            .servers
            .lock()
            .await
            .iter()
            .find(|s| s.name == server_name)
            .cloned()
            .ok_or_else(|| format!("Unknown MCP server '{}'", server_name))?;
        if !spec.enabled {
            return Err(format!("MCP server '{}' is disabled", server_name));
        }

        let discovered = self.discovered_toolchains.lock().await.clone();
        let sess = self
            .mcp_pool
            .ensure_connected(&spec, &settings, &discovered)
            .await?;
        Ok(match sess {
            crate::mcp_client::ActiveSession::Stdio(s) => s.tools.clone(),
            crate::mcp_client::ActiveSession::Http(h) => h.tools.clone(),
        })
    }

    pub async fn get_tool_schema(
        &self,
        server_name: &str,
        tool_name: &str,
    ) -> Result<McpToolSchema, String> {
        let tools = self.get_server_tools(server_name).await?;
        tools
            .into_iter()
            .find(|t| t.name == tool_name)
            .ok_or_else(|| format!("Tool '{}' not found on server '{}'", tool_name, server_name))
    }

    pub async fn restart_server(&self, server_name: &str) -> Result<ServerRuntimeStatus, String> {
        if matches!(
            server_name,
            "core-git" | "core-devserver" | "core-net" | "core-window"
        ) {
            return self
                .all_server_statuses()
                .await
                .into_iter()
                .find(|s| s.name == server_name)
                .ok_or_else(|| "Built-in server missing".into());
        }

        let spec = self
            .servers
            .lock()
            .await
            .iter()
            .find(|s| s.name == server_name)
            .cloned()
            .ok_or_else(|| format!("Unknown MCP server '{}'", server_name))?;

        self.mcp_pool.disconnect(server_name).await;
        if spec.enabled {
            let settings = self.settings.lock().await.clone();
            let discovered = self.discovered_toolchains.lock().await.clone();
            let _ = self
                .mcp_pool
                .ensure_connected(&spec, &settings, &discovered)
                .await?;
        }
        Ok(self.mcp_pool.status_for(&spec).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn invoke_tool(
        &self,
        source: &str,
        server_name: &str,
        tool_name: &str,
        arguments: Value,
        timeout_ms: u64,
        spill_dir: Option<&Path>,
        spill_threshold_chars: usize,
    ) -> Result<(Value, String, Vec<String>), String> {
        let started = std::time::Instant::now();
        let mut redacted_args_for_log = arguments.clone();
        crate::redact::redact_json_value(&mut redacted_args_for_log);
        let args_preview =
            truncate_str(&serde_json::to_string(&redacted_args_for_log).unwrap_or_default(), 260);
        let settings = self.settings.lock().await.clone();
        let discovered = self.discovered_toolchains.lock().await.clone();

        let raw_result: Result<Value, String> = match server_name {
            "core-git" => {
                if !settings.builtins.core_git {
                    Err("Built-in 'core-git' is disabled".into())
                } else {
                    execute_builtin_git(tool_name, &arguments, &settings, &discovered).await
                }
            }
            "core-devserver" => {
                if !settings.builtins.core_devserver {
                    Err("Built-in 'core-devserver' is disabled".into())
                } else {
                    execute_builtin_devserver(
                        tool_name,
                        &arguments,
                        &self.dev_servers,
                        &settings,
                        &discovered,
                    )
                    .await
                }
            }
            "core-net" => {
                if !settings.builtins.core_net {
                    Err("Built-in 'core-net' is disabled".into())
                } else {
                    execute_builtin_net(tool_name, &arguments, &settings).await
                }
            }
            "core-window" => {
                if !settings.builtins.core_window {
                    Err("Built-in 'core-window' is disabled".into())
                } else {
                    execute_builtin_window(tool_name, &arguments, spill_dir).await
                }
            }
            _ => {
                let spec_opt = self
                    .servers
                    .lock()
                    .await
                    .iter()
                    .find(|s| s.name == server_name)
                    .cloned();
                match spec_opt {
                    Some(spec) if spec.enabled => {
                        self.mcp_pool
                            .call_tool(&spec, tool_name, arguments, timeout_ms, &settings, &discovered)
                            .await
                    }
                    Some(_) => Err(format!("Server '{}' is disabled", server_name)),
                    None => Err(format!("Unknown MCP server '{}'", server_name)),
                }
            }
        };

        let duration_ms = started.elapsed().as_millis() as u64;
        match raw_result {
            Ok(mut val) => {
                crate::redact::redact_json_value(&mut val);
                let is_err_flag = val
                    .get("isError")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let (display, spilled) =
                    unwrap_and_spill_response(&val, spill_dir, spill_threshold_chars);
                self.push_call_log(CallLogEntry {
                    id: Uuid::new_v4().to_string(),
                    timestamp: Utc::now().to_rfc3339(),
                    source: source.to_string(),
                    server: server_name.to_string(),
                    tool: tool_name.to_string(),
                    duration_ms,
                    ok: !is_err_flag,
                    args_preview,
                    response_preview: truncate_str(&display, 600),
                    spilled_files: spilled.clone(),
                })
                .await;
                if is_err_flag {
                    Err(display)
                } else {
                    Ok((val, display, spilled))
                }
            }
            Err(err) => {
                let clean_err = crate::redact::redact_secrets(&err);
                self.push_call_log(CallLogEntry {
                    id: Uuid::new_v4().to_string(),
                    timestamp: Utc::now().to_rfc3339(),
                    source: source.to_string(),
                    server: server_name.to_string(),
                    tool: tool_name.to_string(),
                    duration_ms,
                    ok: false,
                    args_preview,
                    response_preview: truncate_str(&clean_err, 600),
                    spilled_files: Vec::new(),
                })
                .await;
                Err(clean_err)
            }
        }
    }

    async fn push_call_log(&self, entry: CallLogEntry) {
        {
            let mut guard = self.call_logs.lock().await;
            if guard.len() >= 200 {
                guard.pop_back();
            }
            guard.push_front(entry);
        }
        self.emit_state_changed();
    }

    pub async fn shutdown_all(&self) {
        self.dev_servers.shutdown_all().await;
        self.mcp_pool.shutdown_all().await;
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let prefix: String = s.chars().take(max_chars).collect();
    format!("{}...", prefix)
}

// ============================================================================
// Tauri Frontend IPC Commands
// ============================================================================

#[tauri::command]
async fn get_dashboard_snapshot(hub: State<'_, Arc<SidecarHub>>) -> Result<DashboardSnapshot, String> {
    let settings = hub.settings.lock().await.clone();
    let discovered_toolchains = hub.discovered_toolchains.lock().await.clone();
    let servers = hub.all_server_statuses().await;
    let dev_servers = hub.dev_servers.list().await;
    let call_logs: Vec<CallLogEntry> = hub.call_logs.lock().await.iter().cloned().collect();
    let bridges = discover_sandbox_users();
    let gdrive = crate::gdrive::current_gdrive_status();

    Ok(DashboardSnapshot {
        data_dir: app_data_dir().to_string_lossy().to_string(),
        settings,
        discovered_toolchains,
        servers,
        dev_servers,
        call_logs,
        bridges,
        gdrive,
    })
}

#[tauri::command]
async fn configure_gdrive_client(
    raw_input: String,
    client_secret: Option<String>,
) -> Result<GDriveAuthStatus, String> {
    crate::gdrive::configure_oauth_client(&raw_input, client_secret.as_deref())
}

#[tauri::command]
async fn authorize_gdrive(hub: State<'_, Arc<SidecarHub>>) -> Result<GDriveAuthStatus, String> {
    let proxy_cfg = hub.settings.lock().await.proxy.clone();
    crate::gdrive::start_interactive_oauth(&proxy_cfg).await
}

#[tauri::command]
async fn disconnect_gdrive() -> Result<GDriveAuthStatus, String> {
    crate::gdrive::clear_gdrive_auth()
}

#[tauri::command]
async fn update_settings(
    hub: State<'_, Arc<SidecarHub>>,
    mut settings: SidecarSettings,
) -> Result<SidecarSettings, String> {
    crate::config::sync_autostart_registry(settings.launch_at_login)?;
    settings.launch_at_login = crate::config::is_autostart_registered();
    save_settings(&settings)?;
    *hub.settings.lock().await = settings.clone();
    hub.emit_state_changed();
    Ok(settings)
}

#[tauri::command]
async fn rescan_toolchains(hub: State<'_, Arc<SidecarHub>>) -> Result<ToolchainPaths, String> {
    let found = discover_toolchains();
    *hub.discovered_toolchains.lock().await = found.clone();
    Ok(found)
}

#[tauri::command]
async fn upsert_server(
    hub: State<'_, Arc<SidecarHub>>,
    spec: McpServerSpec,
) -> Result<Vec<ServerRuntimeStatus>, String> {
    let name = spec.name.trim().to_string();
    if name.is_empty() {
        return Err("Server name cannot be empty".into());
    }
    if matches!(
        name.as_str(),
        "core-git" | "core-devserver" | "core-net" | "core-window"
    ) {
        return Err("Cannot overwrite reserved built-in server name".into());
    }

    hub.mcp_pool.disconnect(&name).await;
    {
        let mut list = hub.servers.lock().await;
        let mut cleaned = spec;
        cleaned.name = name.clone();
        if let Some(existing) = list.iter_mut().find(|s| s.name == name) {
            *existing = cleaned;
        } else {
            list.push(cleaned);
        }
        save_servers(&list)?;
    }
    Ok(hub.all_server_statuses().await)
}

#[tauri::command]
async fn toggle_server(
    hub: State<'_, Arc<SidecarHub>>,
    name: String,
    enabled: bool,
) -> Result<Vec<ServerRuntimeStatus>, String> {
    if matches!(
        name.as_str(),
        "core-git" | "core-devserver" | "core-net" | "core-window"
    ) {
        let mut settings = hub.settings.lock().await;
        match name.as_str() {
            "core-git" => settings.builtins.core_git = enabled,
            "core-devserver" => settings.builtins.core_devserver = enabled,
            "core-net" => settings.builtins.core_net = enabled,
            "core-window" => settings.builtins.core_window = enabled,
            _ => {}
        }
        save_settings(&settings)?;
        drop(settings);
        return Ok(hub.all_server_statuses().await);
    }

    if !enabled {
        hub.mcp_pool.disconnect(&name).await;
    }
    {
        let mut list = hub.servers.lock().await;
        if let Some(item) = list.iter_mut().find(|s| s.name == name) {
            item.enabled = enabled;
            save_servers(&list)?;
        }
    }
    Ok(hub.all_server_statuses().await)
}

#[tauri::command]
async fn toggle_server_proxy(
    hub: State<'_, Arc<SidecarHub>>,
    name: String,
    use_proxy: bool,
) -> Result<Vec<ServerRuntimeStatus>, String> {
    hub.mcp_pool.disconnect(&name).await;
    {
        let mut list = hub.servers.lock().await;
        if let Some(item) = list.iter_mut().find(|s| s.name == name) {
            item.use_proxy = use_proxy;
            save_servers(&list)?;
        }
    }
    Ok(hub.all_server_statuses().await)
}

#[tauri::command]
async fn delete_server(
    hub: State<'_, Arc<SidecarHub>>,
    name: String,
) -> Result<Vec<ServerRuntimeStatus>, String> {
    hub.mcp_pool.disconnect(&name).await;
    {
        let mut list = hub.servers.lock().await;
        list.retain(|s| s.name != name);
        save_servers(&list)?;
    }
    Ok(hub.all_server_statuses().await)
}

#[tauri::command]
async fn connect_or_restart_server(
    hub: State<'_, Arc<SidecarHub>>,
    name: String,
) -> Result<ServerRuntimeStatus, String> {
    hub.restart_server(&name).await
}

#[tauri::command]
async fn scan_importable_configs() -> Result<Vec<ImportCandidate>, String> {
    Ok(scan_external_mcp_configs())
}

#[tauri::command]
async fn import_external_servers(
    hub: State<'_, Arc<SidecarHub>>,
    specs: Vec<McpServerSpec>,
    overwrite: bool,
) -> Result<Vec<ServerRuntimeStatus>, String> {
    let mut list = hub.servers.lock().await;
    for spec in specs {
        if matches!(
            spec.name.as_str(),
            "core-git" | "core-devserver" | "core-net" | "core-window"
        ) {
            continue;
        }
        if let Some(existing) = list.iter_mut().find(|s| s.name == spec.name) {
            if overwrite {
                *existing = spec;
            }
        } else {
            list.push(spec);
        }
    }
    save_servers(&list)?;
    drop(list);
    Ok(hub.all_server_statuses().await)
}

#[tauri::command]
async fn playground_call_tool(
    hub: State<'_, Arc<SidecarHub>>,
    server: String,
    tool: String,
    arguments: Value,
) -> Result<String, String> {
    let spill_dir = app_data_dir().join("playground-artifacts");
    let threshold = hub.settings.lock().await.spill_threshold_chars;
    let (_raw, display, _spilled) = hub
        .invoke_tool(
            "gui-playground",
            &server,
            &tool,
            arguments,
            60_000,
            Some(&spill_dir),
            threshold,
        )
        .await?;
    Ok(display)
}

#[tauri::command]
async fn start_dev_server(
    hub: State<'_, Arc<SidecarHub>>,
    project_dir: String,
    script: String,
    custom_id: Option<String>,
) -> Result<DevServerInfo, String> {
    let settings = hub.settings.lock().await.clone();
    let discovered = hub.discovered_toolchains.lock().await.clone();
    hub.dev_servers
        .start(
            &project_dir,
            &script,
            custom_id.as_deref(),
            &settings,
            &discovered,
        )
        .await
}

#[tauri::command]
async fn stop_dev_server(hub: State<'_, Arc<SidecarHub>>, id: String) -> Result<bool, String> {
    hub.dev_servers.stop(&id).await
}

#[tauri::command]
async fn get_dev_server_logs(
    hub: State<'_, Arc<SidecarHub>>,
    id: String,
    only_errors: bool,
) -> Result<Vec<String>, String> {
    let lines = hub.dev_servers.logs(&id, 200, only_errors).await?;
    Ok(lines
        .into_iter()
        .map(|l| crate::redact::redact_secrets(&l))
        .collect())
}

#[tauri::command]
async fn clear_call_logs(hub: State<'_, Arc<SidecarHub>>) -> Result<(), String> {
    hub.call_logs.lock().await.clear();
    Ok(())
}

#[tauri::command]
async fn inject_sandbox_bridges() -> Result<Vec<BridgeTargetStatus>, String> {
    inject_bridges()
}

#[tauri::command]
async fn get_skill_bootstrap_prompt() -> Result<String, String> {
    Ok(generate_skill_bootstrap_prompt())
}

fn releases_web_url() -> String {
    let sep = concat!(":", "//");
    let host = concat!("github", ".com");
    let owner = env!("CARGO_PKG_AUTHORS").split(':').next().unwrap_or("AsherWang");
    let repo = env!("CARGO_PKG_NAME");
    format!("https{}{}/{}/{}/releases", sep, host, owner, repo)
}

fn latest_manifest_url() -> Result<url::Url, String> {
    let raw = format!("{}/latest/download/latest.json", releases_web_url());
    url::Url::parse(&raw).map_err(|e| e.to_string())
}

fn build_updater_proxy_candidates(proxy_cfg: &ProxySettings) -> Vec<Option<String>> {
    if !proxy_cfg.enabled || proxy_cfg.host.trim().is_empty() {
        return vec![None];
    }
    let sep = concat!(":", "//");
    let host = proxy_cfg.host.trim();
    let port = proxy_cfg.port;
    let hp = format!("http{}{}:{}", sep, host, port);
    let s5 = format!("socks5h{}{}:{}", sep, host, port);
    // When local proxy is enabled, try proxy first for fast GitHub Release downloads, then fallback to Direct
    match proxy_cfg.scheme.as_str() {
        "socks5h" => vec![Some(s5), Some(hp), None],
        "http" => vec![Some(hp), None],
        _ => vec![Some(hp), Some(s5), None],
    }
}

fn build_updater_for_candidate(
    app: &tauri::AppHandle,
    endpoint: &url::Url,
    cand: &Option<String>,
    req_timeout: std::time::Duration,
) -> Result<tauri_plugin_updater::Updater, String> {
    let mut builder = app
        .updater_builder()
        .endpoints(vec![endpoint.clone()])
        .map_err(|e| e.to_string())?
        .timeout(req_timeout);
    if let Some(ref raw_url) = cand {
        let parsed = url::Url::parse(raw_url).map_err(|e| e.to_string())?;
        builder = builder.proxy(parsed);
    }
    builder.build().map_err(|e| e.to_string())
}

fn is_terminal_release_error(msg: &str) -> bool {
    msg.contains("404")
        || msg.contains("Not Found")
        || msg.contains("release JSON")
        || msg.contains("signature")
}

async fn query_remote_update(
    app: &tauri::AppHandle,
    proxy_cfg: &ProxySettings,
) -> Result<Option<tauri_plugin_updater::Update>, String> {
    let endpoint = latest_manifest_url()?;
    let candidates = build_updater_proxy_candidates(proxy_cfg);
    let mut last_err = String::new();

    for cand in candidates {
        let req_timeout = if cand.is_some() {
            std::time::Duration::from_secs(10)
        } else {
            std::time::Duration::from_secs(12)
        };
        let updater = match build_updater_for_candidate(app, &endpoint, &cand, req_timeout) {
            Ok(u) => u,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        match updater.check().await {
            Ok(res) => return Ok(res),
            Err(e) => {
                let msg = e.to_string();
                if is_terminal_release_error(&msg) {
                    return Err(msg);
                }
                last_err = msg;
            }
        }
    }
    Err(last_err)
}

#[tauri::command]
async fn check_app_update(
    app: tauri::AppHandle,
    hub: State<'_, Arc<SidecarHub>>,
) -> Result<AppUpdateStatus, String> {
    let current_version = app.package_info().version.to_string();
    let proxy_cfg = hub.settings.lock().await.proxy.clone();
    let can_silent_install = !cfg!(debug_assertions);
    let base_url = releases_web_url();

    match query_remote_update(&app, &proxy_cfg).await {
        Ok(Some(update)) => {
            *hub.latest_remote_version.lock().await = Some(update.version.clone());
            Ok(AppUpdateStatus {
                current_version,
                has_update: true,
                latest_version: Some(update.version),
                notes: update.body,
                pub_date: update.date.map(|d| d.to_string()),
                can_silent_install,
                release_url: format!("{}/latest", base_url),
                status_message: None,
            })
        }
        Ok(None) => {
            *hub.latest_remote_version.lock().await = None;
            Ok(AppUpdateStatus {
                current_version,
                has_update: false,
                latest_version: None,
                notes: None,
                pub_date: None,
                can_silent_install,
                release_url: base_url,
                status_message: Some("当前已是最新版本".into()),
            })
        }
        Err(err) => {
            if err.contains("404")
                || err.contains("Not Found")
                || err.contains("valid release JSON")
            {
                Ok(AppUpdateStatus {
                    current_version,
                    has_update: false,
                    latest_version: None,
                    notes: None,
                    pub_date: None,
                    can_silent_install,
                    release_url: base_url,
                    status_message: Some("远端暂无已发布的 Release".into()),
                })
            } else {
                Err(format!("检查更新失败: {}", err))
            }
        }
    }
}

#[tauri::command]
async fn install_app_update(
    app: tauri::AppHandle,
    hub: State<'_, Arc<SidecarHub>>,
) -> Result<(), String> {
    let proxy_cfg = hub.settings.lock().await.proxy.clone();
    let endpoint = latest_manifest_url()?;
    let candidates = build_updater_proxy_candidates(&proxy_cfg);
    let mut last_err = String::new();
    let mut downloaded_pair: Option<(tauri_plugin_updater::Update, Vec<u8>)> = None;

    for cand in candidates {
        let req_timeout = std::time::Duration::from_secs(180);
        let updater = match build_updater_for_candidate(&app, &endpoint, &cand, req_timeout) {
            Ok(u) => u,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let update = match updater.check().await {
            Ok(Some(u)) => u,
            Ok(None) => return Err("当前没有可安装的新版本".to_string()),
            Err(e) => {
                let msg = e.to_string();
                if is_terminal_release_error(&msg) {
                    return Err(format!("获取更新清单失败: {}", msg));
                }
                last_err = msg;
                continue;
            }
        };

        let mut downloaded: u64 = 0;
        let app_for_progress = app.clone();
        let _ = app.emit("sidecar-update-progress", 0u32);
        match update
            .download(
                move |chunk_len, content_len| {
                    downloaded += chunk_len as u64;
                    let pct = content_len
                        .filter(|&total| total > 0)
                        .map(|total| ((downloaded as f64 / total as f64) * 100.0).round() as u32)
                        .unwrap_or(0);
                    let _ = app_for_progress.emit("sidecar-update-progress", pct);
                },
                || {},
            )
            .await
        {
            Ok(bytes) => {
                downloaded_pair = Some((update, bytes));
                break;
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    let (update, bytes) =
        downloaded_pair.ok_or_else(|| format!("下载更新包失败: {}", last_err))?;

    hub.shutdown_all().await;

    update
        .install(bytes)
        .map_err(|e| format!("启动更新安装器失败: {}", e))?;

    app.restart();
}

#[tauri::command]
async fn open_release_page() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let target = releases_web_url();
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", &target])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn open_gcloud_console(page: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let sep = concat!(":", "//");
        let host = concat!("console.cloud.google", ".com");
        let suffix = match page.as_str() {
            "drive_api" => concat!("/apis/library/drive.googleapis", ".com"),
            "consent" => "/apis/credentials/consent",
            "clients" => "/apis/credentials",
            _ => "/",
        };
        let target = format!("https{}{}{}", sep, host, suffix);
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", &target])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    let p_http = concat!("http:", "//");
    let p_https = concat!("https:", "//");
    if (!trimmed.starts_with(p_http) && !trimmed.starts_with(p_https))
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err("仅允许在浏览器中打开 HTTP/HTTPS 地址".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn show_and_focus_main_window(app_handle: &tauri::AppHandle) {
    if let Some(win) = app_handle.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    let _ = app_handle.emit("sidecar-window-visibility", true);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Single-instance guard: if already running, wake existing tray window and exit cleanly
    let Some(instance_guard) = crate::win_job::SingleInstanceGuard::try_acquire() else {
        return;
    };
    let start_minimized = std::env::args().any(|a| a == "--minimized" || a == "-m");

    let hub = Arc::new(SidecarHub::new());

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Arc::clone(&hub))
        .setup({
            let hub = Arc::clone(&hub);
            move |app| {
                hub.bind_app_handle(app.handle().clone());

                let app_for_focus = app.handle().clone();
                instance_guard.spawn_focus_listener(move || {
                    show_and_focus_main_window(&app_for_focus);
                });
                app.manage(instance_guard);

                // Always sync latest gsc.ps1 into discovered ~/.gemini/users/* sandboxes on startup
                let _ = inject_bridges();

                // Start background lock-safe IPC worker loop
                let hub_bg = Arc::clone(&hub);
                tauri::async_runtime::spawn(async move {
                    start_ipc_background_loop(hub_bg);
                });

                // Silent background release probe (8s after startup + every 6h) so `gsc.ps1 brief`
                // can surface `updateAvailable` even on secondary PCs running minimized in tray.
                let hub_upd = Arc::clone(&hub);
                let app_upd = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                    loop {
                        let proxy_cfg = hub_upd.settings.lock().await.proxy.clone();
                        if let Ok(opt) = query_remote_update(&app_upd, &proxy_cfg).await {
                            *hub_upd.latest_remote_version.lock().await =
                                opt.map(|u| u.version);
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(6 * 3600)).await;
                    }
                });

                // Build native Windows System Tray
                let show_item =
                    MenuItem::with_id(app, "show", "Open Gemini Sidecar", true, None::<&str>)?;
                let bridge_item = MenuItem::with_id(
                    app,
                    "reinject",
                    "Re-inject Sandbox Bridge (gsc.ps1)",
                    true,
                    None::<&str>,
                )?;
                let update_item = MenuItem::with_id(
                    app,
                    "check_update",
                    "Check for Updates...",
                    true,
                    None::<&str>,
                )?;
                let quit_item = MenuItem::with_id(
                    app,
                    "quit",
                    "Quit Sidecar (Kill All Process Trees)",
                    true,
                    None::<&str>,
                )?;
                let tray_menu =
                    Menu::with_items(app, &[&show_item, &bridge_item, &update_item, &quit_item])?;

                let hub_quit = Arc::clone(&hub);
                let mut tray_builder = TrayIconBuilder::new()
                    .menu(&tray_menu)
                    .tooltip("Gemini Sidecar — Local MCP & Dev Companion")
                    .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                        "show" => {
                            show_and_focus_main_window(app_handle);
                        }
                        "reinject" => {
                            let _ = inject_bridges();
                        }
                        "check_update" => {
                            show_and_focus_main_window(app_handle);
                            let _ = app_handle.emit("sidecar-tray-check-update", ());
                        }
                        "quit" => {
                            let hub_for_exit = Arc::clone(&hub_quit);
                            tauri::async_runtime::block_on(async move {
                                hub_for_exit.shutdown_all().await;
                            });
                            app_handle.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_and_focus_main_window(tray.app_handle());
                        }
                    });

                // Force rustc dependency tracking on icon assets & push fresh WM_SETICON to bypass Explorer cache
                const _ICON_DEP_ICO: &[u8] = include_bytes!("../icons/icon.ico");
                const _ICON_DEP_PNG: &[u8] = include_bytes!("../icons/128x128@2x.png");
                let _ = (_ICON_DEP_ICO.len(), _ICON_DEP_PNG.len());

                let runtime_icon = tauri::include_image!("icons/128x128@2x.png");
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.set_icon(runtime_icon.clone());
                    if start_minimized {
                        let _ = main_win.hide();
                        let _ = app.emit("sidecar-window-visibility", false);
                    }
                }
                tray_builder = tray_builder.icon(runtime_icon);
                let _ = tray_builder.build(app)?;

                Ok(())
            }
        })
        .on_window_event({
            let hub = Arc::clone(&hub);
            move |window, event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let minimize = tauri::async_runtime::block_on(async {
                        hub.settings.lock().await.minimize_to_tray
                    });
                    if minimize {
                        api.prevent_close();
                        let _ = window.hide();
                        let _ = window.app_handle().emit("sidecar-window-visibility", false);
                    } else {
                        let hub_exit = Arc::clone(&hub);
                        tauri::async_runtime::block_on(async move {
                            hub_exit.shutdown_all().await;
                        });
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_snapshot,
            update_settings,
            rescan_toolchains,
            upsert_server,
            toggle_server,
            toggle_server_proxy,
            delete_server,
            connect_or_restart_server,
            scan_importable_configs,
            import_external_servers,
            playground_call_tool,
            start_dev_server,
            stop_dev_server,
            get_dev_server_logs,
            clear_call_logs,
            inject_sandbox_bridges,
            get_skill_bootstrap_prompt,
            configure_gdrive_client,
            authorize_gdrive,
            disconnect_gdrive,
            open_gcloud_console,
            open_external_url,
            check_app_update,
            install_app_update,
            open_release_page,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Gemini Sidecar");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_updater_proxy_candidates_prioritize_proxy_when_enabled() {
        let mut cfg = ProxySettings::default();
        cfg.enabled = true;
        cfg.host = "127.0.0.1".to_string();
        cfg.port = 10808;
        cfg.scheme = "auto".to_string();

        let auto_cands = build_updater_proxy_candidates(&cfg);
        assert_eq!(auto_cands.len(), 3);
        assert!(auto_cands[0].as_deref().unwrap_or("").starts_with("http"));
        assert!(auto_cands[1].as_deref().unwrap_or("").starts_with("socks5h"));
        assert!(auto_cands[2].is_none());

        cfg.enabled = false;
        let disabled_cands = build_updater_proxy_candidates(&cfg);
        assert_eq!(disabled_cands, vec![None]);
    }
}
