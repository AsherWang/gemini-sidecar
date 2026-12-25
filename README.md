<div align="center">
  <img src="./src-tauri/icons/icon.png" width="108" height="108" alt="Gemini Sidecar Logo" />
  <h1>Gemini Sidecar</h1>
  <p>
    A native <strong>Windows System Tray Sidecar</strong> (built with <strong>Tauri v2 + Rust + Vue 3</strong>) for the official Windows Gemini Desktop App — run local <code>stdio</code> &amp; <code>Streamable-HTTP</code> MCP servers, stateful DevServers, language-agnostic Git, and proxy-routed requests outside the sandbox with <strong>zero network approval popups</strong> and <strong>zero public tunnels</strong>.
  </p>
</div>

> [!WARNING]
> **AI-Developed & Security Disclaimer / AI 开发与安全免责声明**
>
> - **AI-Developed (AI 开发)**：本项目（包括架构设计、Rust/Tauri 后端、Vue 3 界面及图标生成脚本）均由 AI 编写生成。  
>   *This project (architecture, Rust/Tauri backend, Vue 3 frontend, and icon generator) was developed by AI.*
> - **No Security Review or Sandboxing (未做安全审查与权限隔离)**：本工具仅面向个人本地开发提效设计，**目前未进行任何安全审计、命令白名单限制、IPC 鉴权或权限沙箱隔离**。其核心机制正是将 Gemini 桌面端沙箱内的请求直接桥接至宿主机当前用户权限执行（如 `run_task` 任意命令执行、Git 操作、网络下载与外部 MCP 调用）且免去确认弹窗。请勿在处理不可信网页/文档（存在 Prompt Injection 风险）或挂载不可信 MCP 服务时开启本工具，使用风险完全由使用者自行承担。  
>   *This tool has **NOT** undergone security review, command allowlisting, IPC authentication, or privilege sandboxing. By design, it bridges requests from the Gemini Desktop sandbox directly to your Windows host user account without confirmation prompts. Do NOT use it while processing untrusted inputs (prompt-injection risk) or untrusted MCP servers. Use entirely at your own risk.*

## Why Gemini Sidecar?

The official Windows Gemini Desktop App executes local commands inside a restricted sandbox where:
- Local `~/.gemini/config/mcp_config.json` (`stdio` MCP) is not natively exposed in Settings.
- Enabling network access triggers repetitive confirmation popups on every command, while `RequiresNetworkAccess: false` blocks even `127.0.0.1` loopback sockets.
- Child processes (`Vite`, `Webpack`, `Playwright`) die across turns or leave orphaned grandchild processes (`node.exe`, `esbuild.exe`, `chromium`) locking Windows ports and directories.
- GUI-spawned tools often miss `fnm` / `nvm` / `pnpm` / `uv` / `cargo` `PATH` entries or fail behind local proxies (e.g. `127.0.0.1:10808`).

**Gemini Sidecar** runs natively in your Windows system tray (~20 MB RAM, no Tailscale/Cloudflare/ngrok public tunnel required) and bridges `%USERPROFILE%\.gemini\users\*` directly to the host OS.

## Key Features

- **In-Process Rust Native Built-ins (`<1ms` latency)**:
  - `core-git`: Language-agnostic Git (`status`, `diff`, `log`, `branch`, `stash`, `fetch`, `pull`, `commit`, `push`, `clone` — works for Frontend, Rust, Python, Godot, Unity; `--force` blocked).
  - `core-devserver`: Stateful DevServer & Task Runner bound to **Win32 Job Objects (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)** — zero orphaned `esbuild`/`node` processes locking ports on stop or exit, with 1-click clickable `localhost:<port>` pills in the dashboard.
  - `core-net`: **Direct-first (`2.5s` probe + 10-min per-host cache) with automatic `SOCKS5h -> HTTP` local proxy fallback** — includes single & concurrent batch `pull_drive_file` (`fileId` / `fileIds` / `items` private Google Drive staging pull + optional `.zip` extraction + automatic Drive cleanup with zero public link sharing), single/batch `download_assets`, `http_fetch`, and binary header image dimension prober (`PNG`/`JPEG`/`GIF`/`WebP`).
- **One-Click Existing MCP Config Import & JSON Snippet Paste**:
  - Instantly scan and import configured MCP servers from **Antigravity (`~/.gemini/config/mcp_config.json`)**, **Cursor (`~/.cursor/mcp.json`)**, **Claude Desktop**, and legacy `mcp-hub`, or 1-click paste any `mcpServers` JSON snippet to autofill or batch-import.
- **Resilient Tray Lifecycle**:
  - Win32 Named Mutex single-instance guard (wakes existing tray window on duplicate launch), optional Windows login silent autostart (`--minimized`), zero-polling idle tray with Rust event-driven UI push, transparent `stdio` MCP crash/sleep-wake auto-reconnect, and automatic 7-day TTL cleanup for temporary artifact files.
- **Per-Server Local Proxy & Toolchain Auto-Discovery**:
  - Toggle `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY` injection per external MCP server and auto-bind host `fnm`, `nvm`, `pnpm`, `uvx`, `git`, and `cargo` paths (with Windows `PATHEXT` `.cmd`/`.exe` resolution).
- **Proxy-Aware GitHub Releases Self-Updater**:
  - Built-in signed update checker (`tauri-plugin-updater`) automatically routes through your configured local proxy and cleanly shuts down managed child process trees before applying NSIS updates.
- **Zero-Maintenance Dynamic Gemini Skill (`gsc.ps1`)**:
  - Auto-injects `sidecar/gsc.ps1` with NTFS lock-safe exponential backoff into `~/.gemini/users/*`, supports `<2 KB` `gsc.ps1 brief` + on-demand `gsc.ps1 schema <server> <tool>`, and automatically spills MCP `image/*` Base64 blocks and `>32 KB` outputs to `$env:GEMINI_WORKSPACE_DIR\sidecar-artifacts\`.

## Quick Start (Development)

### Prerequisites
- Windows 10 / 11 (x64)
- Node.js 20+ & `pnpm`
- Rust stable toolchain (`cargo` / `rustc` with MSVC Build Tools)

### Run & Build

```powershell
pnpm install
pnpm tauri dev
```

To build a standalone native Windows installer / `.exe`:

```powershell
pnpm tauri build
```

## Connecting Gemini Desktop App (One-Time Setup)

1. Launch **Gemini Sidecar** — it automatically injects `gsc.ps1` into `%USERPROFILE%\.gemini\users\*`.
2. Open the **如何开始 (Getting Started)** tab at the bottom of the left sidebar and click **"复制 Skill"**.
3. Paste the copied prompt into a Gemini chat once to save the `@gemini-sidecar` skill. Any MCP server you toggle or import in the GUI becomes immediately usable in Gemini with zero `SKILL.md` edits!

## License

[MIT](./LICENSE)
