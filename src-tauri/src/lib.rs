pub mod bridge;
pub mod builtins;
pub mod config;
pub mod mcp_client;
pub mod models;
pub mod win_job;

use crate::bridge::{
    discover_sandbox_users, generate_skill_bootstrap_prompt, inject_bridges,
    start_ipc_background_loop, unwrap_and_spill_response,
};
use crate::builtins::{
    builtin_devserver_tools, builtin_git_tools, builtin_net_tools, execute_builtin_devserver,
    execute_builtin_git, execute_builtin_net, DevServerManager,
};
use crate::config::{
    app_data_dir, discover_toolchains, load_servers, load_settings, save_servers, save_settings,
    scan_external_mcp_configs,
};
use crate::mcp_client::ExternalMcpPool;
use crate::models::{
    BridgeTargetStatus, CallLogEntry, DashboardSnapshot, DevServerInfo, ImportCandidate,
    McpServerSpec, McpToolSchema, McpTransport, ServerRuntimeStatus, SidecarSettings,
    ToolchainPaths,
};
use chrono::Utc;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, State, WindowEvent};
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct SidecarHub {
    pub settings: Mutex<SidecarSettings>,
    pub discovered_toolchains: Mutex<ToolchainPaths>,
    pub servers: Mutex<Vec<McpServerSpec>>,
    pub mcp_pool: ExternalMcpPool,
    pub dev_servers: DevServerManager,
    pub call_logs: Mutex<VecDeque<CallLogEntry>>,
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
        }
    }

    pub async fn reload_from_disk(&self) {
        *self.settings.lock().await = load_settings();
        *self.servers.lock().await = load_servers();
        *self.discovered_toolchains.lock().await = discover_toolchains();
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
                "SOCKS5h/HTTP proxy auto-negotiated downloader & image probe",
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
                server_version: Some("0.1.0".to_string()),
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
        let mut lines = vec![
            "# Gemini Sidecar Active MCP Servers".to_string(),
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
        ];
        for (name, enabled, tools) in builtins {
            if !enabled {
                continue;
            }
            let tool_names: Vec<String> = tools.into_iter().map(|t| t.name).collect();
            lines.push(format!(
                "- **{}** (`builtin`): {}",
                name,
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
        lines.push(
            "Tip: Run `gsc.ps1 schema <server> <tool>` to inspect input parameters before calling unfamiliar tools."
                .to_string(),
        );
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
        if matches!(server_name, "core-git" | "core-devserver" | "core-net") {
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
        let args_preview = truncate_str(&serde_json::to_string(&arguments).unwrap_or_default(), 260);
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
            Ok(val) => {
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
                self.push_call_log(CallLogEntry {
                    id: Uuid::new_v4().to_string(),
                    timestamp: Utc::now().to_rfc3339(),
                    source: source.to_string(),
                    server: server_name.to_string(),
                    tool: tool_name.to_string(),
                    duration_ms,
                    ok: false,
                    args_preview,
                    response_preview: truncate_str(&err, 600),
                    spilled_files: Vec::new(),
                })
                .await;
                Err(err)
            }
        }
    }

    async fn push_call_log(&self, entry: CallLogEntry) {
        let mut guard = self.call_logs.lock().await;
        if guard.len() >= 200 {
            guard.pop_back();
        }
        guard.push_front(entry);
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

    Ok(DashboardSnapshot {
        data_dir: app_data_dir().to_string_lossy().to_string(),
        settings,
        discovered_toolchains,
        servers,
        dev_servers,
        call_logs,
        bridges,
    })
}

#[tauri::command]
async fn update_settings(
    hub: State<'_, Arc<SidecarHub>>,
    settings: SidecarSettings,
) -> Result<SidecarSettings, String> {
    save_settings(&settings)?;
    *hub.settings.lock().await = settings.clone();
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
    if matches!(name.as_str(), "core-git" | "core-devserver" | "core-net") {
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
    if matches!(name.as_str(), "core-git" | "core-devserver" | "core-net") {
        let mut settings = hub.settings.lock().await;
        match name.as_str() {
            "core-git" => settings.builtins.core_git = enabled,
            "core-devserver" => settings.builtins.core_devserver = enabled,
            "core-net" => settings.builtins.core_net = enabled,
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
            "core-git" | "core-devserver" | "core-net"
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
    hub.dev_servers.logs(&id, 200, only_errors).await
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let hub = Arc::new(SidecarHub::new());

    tauri::Builder::default()
        .manage(Arc::clone(&hub))
        .setup({
            let hub = Arc::clone(&hub);
            move |app| {
                // Auto-inject gsc.ps1 into discovered ~/.gemini/users/* sandboxes on startup
                let auto_inject = tauri::async_runtime::block_on(async {
                    hub.settings.lock().await.auto_inject_bridge
                });
                if auto_inject {
                    let _ = inject_bridges();
                }

                // Start background lock-safe IPC worker loop
                let hub_bg = Arc::clone(&hub);
                tauri::async_runtime::spawn(async move {
                    start_ipc_background_loop(hub_bg);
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
                let quit_item = MenuItem::with_id(
                    app,
                    "quit",
                    "Quit Sidecar (Kill All Process Trees)",
                    true,
                    None::<&str>,
                )?;
                let tray_menu =
                    Menu::with_items(app, &[&show_item, &bridge_item, &quit_item])?;

                let hub_quit = Arc::clone(&hub);
                let mut tray_builder = TrayIconBuilder::new()
                    .menu(&tray_menu)
                    .tooltip("Gemini Sidecar — Local MCP & Dev Companion")
                    .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                        "show" => {
                            if let Some(win) = app_handle.get_webview_window("main") {
                                let _ = win.show();
                                let _ = win.unminimize();
                                let _ = win.set_focus();
                            }
                        }
                        "reinject" => {
                            let _ = inject_bridges();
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
                            let app_handle = tray.app_handle();
                            if let Some(win) = app_handle.get_webview_window("main") {
                                let _ = win.show();
                                let _ = win.unminimize();
                                let _ = win.set_focus();
                            }
                        }
                    });

                // Force rustc dependency tracking on icon assets & push fresh WM_SETICON to bypass Explorer cache
                const _ICON_DEP_ICO: &[u8] = include_bytes!("../icons/icon.ico");
                const _ICON_DEP_PNG: &[u8] = include_bytes!("../icons/128x128@2x.png");
                let _ = (_ICON_DEP_ICO.len(), _ICON_DEP_PNG.len());

                let runtime_icon = tauri::include_image!("icons/128x128@2x.png");
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.set_icon(runtime_icon.clone());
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running Gemini Sidecar");
}
