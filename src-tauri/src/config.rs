use crate::models::{
    ImportCandidate, McpServerSpec, McpTransport, SidecarSettings, ToolchainPaths,
};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub fn real_user_home() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            return PathBuf::from(profile);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home);
        }
    }
    PathBuf::from(".")
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| real_user_home().join("AppData").join("Local"));
    let dir = base.join("GeminiSidecar");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(dir.join("backups"));
    dir
}

fn write_json_atomic_with_backup<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;

    // Preserve previous copy in backups/ before overwriting so configs never disappear
    if path.exists() {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            let bak_dir = app_data_dir().join("backups");
            let _ = fs::create_dir_all(&bak_dir);
            let bak_path = bak_dir.join(format!("{}.latest.bak.json", stem));
            let _ = fs::copy(path, bak_path);
        }
    }

    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, content.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

const AUTOSTART_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_REG_VALUE: &str = "GeminiSidecar";

pub fn is_autostart_registered() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        return std::process::Command::new("reg.exe")
            .args(["query", AUTOSTART_REG_KEY, "/v", AUTOSTART_REG_VALUE])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn sync_autostart_registry(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command_value = format!("\"{}\" --minimized", exe.to_string_lossy());
            let out = std::process::Command::new("reg.exe")
                .args([
                    "add",
                    AUTOSTART_REG_KEY,
                    "/v",
                    AUTOSTART_REG_VALUE,
                    "/t",
                    "REG_SZ",
                    "/d",
                    &command_value,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("写入开机自启注册表失败: {}", e))?;
            if !out.status.success() {
                return Err(format!(
                    "设置开机自启失败: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        } else if is_autostart_registered() {
            let out = std::process::Command::new("reg.exe")
                .args(["delete", AUTOSTART_REG_KEY, "/v", AUTOSTART_REG_VALUE, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("移除开机自启注册表失败: {}", e))?;
            if !out.status.success() {
                return Err(format!(
                    "取消开机自启失败: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
    }
    Ok(())
}

pub fn load_settings() -> SidecarSettings {
    let path = app_data_dir().join("settings.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        let trimmed = raw.trim_start_matches('\u{feff}');
        if let Ok(mut parsed) = serde_json::from_str::<SidecarSettings>(trimmed) {
            parsed.launch_at_login = is_autostart_registered();
            return parsed;
        }
    }
    let mut defaults = SidecarSettings::default();
    defaults.launch_at_login = is_autostart_registered();
    let _ = save_settings(&defaults);
    defaults
}

pub fn save_settings(settings: &SidecarSettings) -> Result<(), String> {
    let path = app_data_dir().join("settings.json");
    write_json_atomic_with_backup(&path, settings)
}

pub fn load_servers() -> Vec<McpServerSpec> {
    let path = app_data_dir().join("servers.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        let trimmed = raw.trim_start_matches('\u{feff}');
        if let Ok(parsed) = serde_json::from_str::<Vec<McpServerSpec>>(trimmed) {
            return parsed;
        }
    }
    Vec::new()
}

pub fn save_servers(servers: &[McpServerSpec]) -> Result<(), String> {
    let path = app_data_dir().join("servers.json");
    write_json_atomic_with_backup(&path, &servers)
}

/// Auto-discovers host developer toolchains (`node`, `npm`, `pnpm`, `npx`, `git`, `uvx`, `python`, `cargo`)
/// across standard Windows install paths, `fnm`, `nvm`, `volta`, `scoop`, and `D:\env`.
pub fn discover_toolchains() -> ToolchainPaths {
    let home = real_user_home();
    let appdata = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home.join("AppData").join("Roaming"));
    let local_appdata = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home.join("AppData").join("Local"));

    let mut search_dirs: Vec<PathBuf> = Vec::new();

    // Scan fnm node-versions (newest lexicographically last -> reverse)
    for fnm_base in [
        appdata.join("fnm").join("node-versions"),
        home.join("scoop").join("persist").join("fnm").join("node-versions"),
    ] {
        if let Ok(entries) = fs::read_dir(&fnm_base) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("installation"))
                .filter(|p| p.join("node.exe").exists())
                .collect();
            versions.sort();
            versions.reverse();
            search_dirs.extend(versions);
        }
    }

    let static_candidates = [
        home.join(".volta").join("bin"),
        home.join(".cargo").join("bin"),
        home.join(".local").join("bin"),
        local_appdata.join("pnpm"),
        appdata.join("npm"),
        appdata.join("nvm"),
        PathBuf::from(r"C:\Program Files\nodejs"),
        PathBuf::from(r"D:\Program Files\nodejs"),
        PathBuf::from(r"D:\env\npm-global"),
        PathBuf::from(r"D:\env\.cargo\bin"),
        PathBuf::from(r"D:\env\Git\cmd"),
        PathBuf::from(r"D:\env\Git\bin"),
        PathBuf::from(r"C:\Program Files\Git\cmd"),
        PathBuf::from(r"D:\Program Files\Git\cmd"),
        PathBuf::from(r"D:\env\miniconda"),
        PathBuf::from(r"D:\env\miniconda\Scripts"),
    ];
    for c in static_candidates {
        if c.exists() {
            search_dirs.push(c);
        }
    }

    if let Ok(env_path) = std::env::var("PATH") {
        for part in env_path.split(';').filter(|s| !s.trim().is_empty()) {
            let pb = PathBuf::from(part);
            if pb.exists() {
                search_dirs.push(pb);
            }
        }
    }

    // Deduplicate case-insensitively
    let mut seen = std::collections::HashSet::new();
    let mut unique_dirs = Vec::new();
    for d in search_dirs {
        let key = d.to_string_lossy().to_lowercase();
        if seen.insert(key) {
            unique_dirs.push(d);
        }
    }

    let find_bin = |names: &[&str]| -> Option<String> {
        for dir in &unique_dirs {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().to_string());
                }
            }
        }
        None
    };

    ToolchainPaths {
        node_path: find_bin(&["node.exe"]),
        npm_path: find_bin(&["npm.cmd", "npm.exe"]),
        pnpm_path: find_bin(&["pnpm.cmd", "pnpm.exe"]),
        npx_path: find_bin(&["npx.cmd", "npx.exe"]),
        git_path: find_bin(&["git.exe"]),
        uvx_path: find_bin(&["uvx.exe", "uvx.cmd"]),
        python_path: find_bin(&["python.exe"]),
        cargo_path: find_bin(&["cargo.exe"]),
        extra_path_dirs: unique_dirs
            .iter()
            .take(24)
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
    }
}

/// Builds a merged `PATH` string prioritizing user-configured toolchain paths + auto-discovered dirs.
pub fn build_effective_path(configured: &ToolchainPaths, discovered: &ToolchainPaths) -> String {
    let mut dirs: Vec<String> = Vec::new();

    for opt in [
        &configured.node_path,
        &configured.npm_path,
        &configured.pnpm_path,
        &configured.npx_path,
        &configured.git_path,
        &configured.uvx_path,
        &configured.python_path,
        &configured.cargo_path,
    ]
    .into_iter()
    .flatten()
    {
        if let Some(parent) = Path::new(opt).parent() {
            dirs.push(parent.to_string_lossy().to_string());
        }
    }

    dirs.extend(configured.extra_path_dirs.clone());
    dirs.extend(discovered.extra_path_dirs.clone());
    if let Ok(sys_path) = std::env::var("PATH") {
        dirs.extend(sys_path.split(';').map(|s| s.to_string()));
    }

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for d in dirs {
        let trimmed = d.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_lowercase()) {
            out.push(trimmed.to_string());
        }
    }
    out.join(";")
}

/// Scans standard external MCP config files on the user's Windows machine:
/// 1. Antigravity (`~/.gemini/config/mcp_config.json`)
/// 2. Cursor (`~/.cursor/mcp.json`)
/// 3. Claude Desktop (`%APPDATA%\Claude\claude_desktop_config.json`)
/// 4. Legacy Local MCP Hub (`~/.gemini/users/user1/mcp-hub/mcp.json`)
pub fn scan_external_mcp_configs() -> Vec<ImportCandidate> {
    let home = real_user_home();
    let appdata = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home.join("AppData").join("Roaming"));

    let targets = vec![
        (
            "Antigravity (~/.gemini/config)",
            home.join(".gemini").join("config").join("mcp_config.json"),
        ),
        ("Cursor (~/.cursor/mcp.json)", home.join(".cursor").join("mcp.json")),
        (
            "Claude Desktop",
            appdata.join("Claude").join("claude_desktop_config.json"),
        ),
        (
            "Legacy Local MCP Hub (user1)",
            home.join(".gemini")
                .join("users")
                .join("user1")
                .join("mcp-hub")
                .join("mcp.json"),
        ),
    ];

    targets
        .into_iter()
        .map(|(label, path)| {
            let path_str = path.to_string_lossy().to_string();
            if !path.is_file() {
                return ImportCandidate {
                    source_name: label.to_string(),
                    config_path: path_str,
                    found: false,
                    servers: Vec::new(),
                };
            }
            let servers = parse_mcp_json_file(&path, label);
            ImportCandidate {
                source_name: label.to_string(),
                config_path: path_str,
                found: true,
                servers,
            }
        })
        .collect()
}

fn parse_mcp_json_file(path: &Path, source_label: &str) -> Vec<McpServerSpec> {
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let trimmed = raw.trim_start_matches('\u{feff}');
    let root: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let map_obj = root
        .get("mcpServers")
        .or_else(|| root.get("servers"))
        .and_then(|v| v.as_object());

    let Some(entries) = map_obj else {
        return Vec::new();
    };

    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut specs = Vec::new();

    for (name, val) in entries {
        let Some(obj) = val.as_object() else {
            continue;
        };
        let disabled = obj
            .get("disabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let url = obj
            .get("url")
            .or_else(|| obj.get("serverUrl"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let command = obj
            .get("command")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let mut args: Vec<String> = obj
            .get("args")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        // Resolve relative script paths (`./servers/...`) against the source config file's directory
        for arg in &mut args {
            if arg.starts_with("./") || arg.starts_with(".\\") {
                let resolved = base_dir.join(&*arg);
                if resolved.exists() {
                    *arg = resolved.to_string_lossy().to_string();
                }
            }
        }

        let cwd = obj
            .get("cwd")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| Some(base_dir.to_string_lossy().to_string()));

        let env: HashMap<String, String> = obj
            .get("env")
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();

        let headers: HashMap<String, String> = obj
            .get("headers")
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();

        if let Some(u) = url {
            specs.push(McpServerSpec {
                name: name.clone(),
                transport: McpTransport::StreamableHttp,
                enabled: !disabled,
                command: None,
                args: Vec::new(),
                cwd: None,
                env,
                url: Some(u),
                headers,
                use_proxy: false,
                source_tag: Some(source_label.to_string()),
            });
        } else if let Some(cmd) = command {
            specs.push(McpServerSpec {
                name: name.clone(),
                transport: McpTransport::Stdio,
                enabled: !disabled,
                command: Some(cmd),
                args,
                cwd,
                env,
                url: None,
                headers: HashMap::new(),
                use_proxy: false,
                source_tag: Some(source_label.to_string()),
            });
        }
    }

    specs
}
