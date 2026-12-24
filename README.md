# Gemini Sidecar

A native **Windows System Tray Sidecar** (built with **Tauri v2 + Rust + Vue 3**) for the official Windows Gemini Desktop App — run local `stdio` & `Streamable-HTTP` MCP servers, stateful DevServers, language-agnostic Git, and proxy-routed requests outside the sandbox with **zero network approval popups** and **zero public tunnels**.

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
  - `core-devserver`: Stateful DevServer & Task Runner bound to **Win32 Job Objects (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)** — zero orphaned `esbuild`/`node` processes locking ports on stop or exit.
  - `core-net`: Smart proxy-aware single/batch downloader (`download_assets`), `http_fetch`, and binary header image dimension prober (`PNG`/`JPEG`/`GIF`/`WebP`) with automatic `SOCKS5h -> HTTP` negotiation and domain bypass rules.
- **One-Click Existing MCP Config Import**:
  - Instantly scan and import configured MCP servers from **Antigravity (`~/.gemini/config/mcp_config.json`)**, **Cursor (`~/.cursor/mcp.json`)**, **Claude Desktop**, and legacy `mcp-hub`.
- **Per-Server Local Proxy & Toolchain Auto-Discovery**:
  - Toggle `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` injection per external MCP server and auto-bind host `fnm`, `nvm`, `pnpm`, `uvx`, `git`, and `cargo` paths.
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
2. Open the **Proxy & Bridge** tab and click **"一键复制 Gemini Skill 初始化指令"**.
3. Paste the copied prompt into a Gemini chat once to save the `@gemini-sidecar` skill. Any MCP server you toggle or import in the GUI becomes immediately usable in Gemini with zero `SKILL.md` edits!

## License

[MIT](./LICENSE)
