use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxySettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    /// "auto" | "socks5h" | "http"
    pub scheme: String,
    pub bypass_domains: Vec<String>,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port: 10808,
            scheme: "auto".to_string(),
            bypass_domains: vec![
                "localhost".to_string(),
                "127.*".to_string(),
                "10.*".to_string(),
                "192.168.*".to_string(),
                "*.local".to_string(),
                "*.aliyuncs.com".to_string(),
                "*.alicdn.com".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainPaths {
    pub node_path: Option<String>,
    pub npm_path: Option<String>,
    pub pnpm_path: Option<String>,
    pub npx_path: Option<String>,
    pub git_path: Option<String>,
    pub uvx_path: Option<String>,
    pub python_path: Option<String>,
    pub cargo_path: Option<String>,
    pub extra_path_dirs: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinModulesConfig {
    pub core_git: bool,
    pub core_devserver: bool,
    pub core_net: bool,
    #[serde(default = "default_true")]
    pub core_window: bool,
}

impl Default for BuiltinModulesConfig {
    fn default() -> Self {
        Self {
            core_git: true,
            core_devserver: true,
            core_net: true,
            core_window: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarSettings {
    #[serde(default)]
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
    pub auto_inject_bridge: bool,
    pub spill_threshold_chars: usize,
    pub proxy: ProxySettings,
    pub toolchains: ToolchainPaths,
    pub builtins: BuiltinModulesConfig,
}

impl Default for SidecarSettings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            minimize_to_tray: true,
            auto_inject_bridge: true,
            spill_threshold_chars: 32_000,
            proxy: ProxySettings::default(),
            toolchains: ToolchainPaths::default(),
            builtins: BuiltinModulesConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum McpTransport {
    Stdio,
    StreamableHttp,
    Builtin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerSpec {
    pub name: String,
    pub transport: McpTransport,
    pub enabled: bool,
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    pub url: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    /// Inject HTTP_PROXY / HTTPS_PROXY / ALL_PROXY into child process or HTTP client
    #[serde(default)]
    pub use_proxy: bool,
    pub source_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolSchema {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerRuntimeStatus {
    pub name: String,
    pub transport: McpTransport,
    pub enabled: bool,
    pub builtin: bool,
    /// "connected" | "idle" | "error" | "disabled"
    pub state: String,
    pub tool_count: usize,
    pub pid: Option<u32>,
    pub server_version: Option<String>,
    pub last_error: Option<String>,
    pub stderr_tail: Vec<String>,
    pub use_proxy: bool,
    pub summary_target: String,
    pub spec: Option<McpServerSpec>,
    pub tools: Vec<McpToolSchema>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevServerInfo {
    pub id: String,
    pub project_dir: String,
    pub command_label: String,
    pub pid: Option<u32>,
    pub running: bool,
    pub detected_url: Option<String>,
    pub started_at: String,
    pub error_count: usize,
    pub recent_logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallLogEntry {
    pub id: String,
    pub timestamp: String,
    /// "gemini-ipc" | "gui-playground"
    pub source: String,
    pub server: String,
    pub tool: String,
    pub duration_ms: u64,
    pub ok: bool,
    pub args_preview: String,
    pub response_preview: String,
    pub spilled_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeTargetStatus {
    pub user_id: String,
    pub sandbox_home: String,
    pub script_path: String,
    pub installed: bool,
    pub requests_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCandidate {
    pub source_name: String,
    pub config_path: String,
    pub found: bool,
    pub servers: Vec<McpServerSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GDriveAuthStatus {
    pub configured: bool,
    pub authorized: bool,
    pub user_email: Option<String>,
    pub client_id_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSnapshot {
    pub data_dir: String,
    pub settings: SidecarSettings,
    pub discovered_toolchains: ToolchainPaths,
    pub servers: Vec<ServerRuntimeStatus>,
    pub dev_servers: Vec<DevServerInfo>,
    pub call_logs: Vec<CallLogEntry>,
    pub bridges: Vec<BridgeTargetStatus>,
    pub gdrive: GDriveAuthStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateStatus {
    pub current_version: String,
    pub has_update: bool,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub can_silent_install: bool,
    pub release_url: String,
    pub status_message: Option<String>,
}
