# Gemini Sidecar 架构与模块契约

> 本文档作为根 `AGENTS.md` 的按需深读参考（Progressive Disclosure），仅在修改对应后端模块、IPC 协议或前端控制台结构时查阅与同步。

## 1. 后端模块职责（`src-tauri/src/`）

| 文件 | 核心职责与关键契约 |
| :--- | :--- |
| `win_job.rs` | RAII `WinJobObject`（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）+ `taskkill /T /F`，确保应用退出或服务停止时整棵孙子进程树（`vite` / `esbuild` / `chromium` / `godot`）零残留。 |
| `win_ui.rs` | 第 4 个内置引擎 `core-window`：纯 Rust Win32 DWM `list_windows`、`capture_window`（优先 `PrintWindow(PW_RENDERFULLCONTENT)` 抓取硬件加速 Vulkan/OpenGL/WebView2 后台窗口，失败回退桌面裁剪；支持 `clientOnly` 与 `drawGrid` 坐标刻度尺）及 `window_input_seq`（毫秒级 `SendInput` 同时填充 `wVk` 与硬件扫描码 `wScan`、中途 `capture` 截帧、RAII `HeldInputGuard` 自动松键、焦点丢失或真人大幅移动鼠标 `>45px` 立即安全退让熔断）。 |
| `builtins.rs` | 3 个内置引擎：`core-net`（`reqwest` + `rustls`，直连优先 `2.5s` 探测 + 10 分钟主机级不可达缓存 + 自动回退本地 `SOCKS5h -> HTTP` 代理；支持二进制请求体 `fetch_raw_with_smart_proxy`、双向私有云盘中转 `pull_drive_file` / `push_drive_file`、远程下载与图片尺寸探测）、`core-git`（复用宿主机 `git.exe` 的 SSH 密钥/凭据管理器/钩子，硬拦截 `--force`）、`core-devserver`（常驻开发服托管与一次性 `run_task` 执行器）。 |
| `redact.rs` | 零外部依赖高置信度输出密钥脱敏引擎：在 `SidecarHub::invoke_tool` 与 `get_dev_server_logs` 出口自动遮蔽 PEM 私钥块、内嵌账密、Bearer/3 段式 JWT、主流厂商固定前缀 Token（`ghp_`、`github_pat_`、`sk-proj-`、`sk-ant-`、高熵 `sk-`、`AIza`、`ya29.`、`1//0`、`AKIA`/`ASIA`、`npm_`、`hf_`、`xox*-`、`glpat-`）及明确机密键值（保留末尾 4 位指纹）；自动跳过 `image/*` Base64 数据与 `workspaceToken`、`sessionId`、`pageToken`、`fileId`、Git SHA 等非机密句柄。 |
| `gdrive.rs` | 本地回环 Google Drive OAuth 2.0 授权（持久化于 `%LOCALAPPDATA%\GeminiSidecar\gdrive_auth.json` 并自动续期 `refresh_token`，未绑定时返回结构化 `[DRIVE_OAUTH_NOT_BOUND]` 标识），支持双向私有 `_gemini_staging` 目录单文件或 4 路并发批量拉取（`pull_private_drive_*`，含 `.zip` 解压与阅后即焚）与本地截图/二进制回传（`push_private_drive_*`，零公开分享链接、目录缓存 30 分钟刷新与 404 自愈重建、后台静默清理超过 24 小时的过期中转文件）。 |
| `mcp_client.rs` | 外部 `stdio` 与 `streamable-http` MCP 连接池：支持单服务独立代理开关、`stderr` 尾部缓冲、断连自动重连与超时 `notifications/cancelled` 通知。 |
| `config.rs` | `%LOCALAPPDATA%\GeminiSidecar` 原子配置读写（含 `.bak` 快照）、宿主机工具链（`fnm` / `nvm` / `pnpm` / `cargo` / `uvx`）路径探测、Antigravity / Cursor / Claude Desktop 配置扫描与一键粘贴 JSON 导入。 |
| `bridge.rs` | 沙箱目录 `%USERPROFILE%\.gemini\users\*` 探测与 `sidecar/gsc.ps1` + `SKILL.md` 启动注入、退避式无锁 NTFS IPC 队列、7 天 TTL 产物清理、单次 IPC 批量编排引擎（`batch_read` / `batch` / `skill_md` / `logs`）以及**账号全局 `Use ALWAYS when...` 强触发瘦路由 `SKILL.md`（禁止出现自改写、沙箱绕过或弹窗规避字眼以防触发云端 `ZIP_NOT_CLEAN` 安全扫描拦截）+ 按设备实时 `brief`/`schema` 自热更与多电脑版本兼容协商架构**。 |
| `lib.rs` | Tauri 状态中枢（`brief` 头部实时透出当前设备 `Host: vX.Y.Z`、支持动作集 `actions=...`、后台 6 小时静默探测到的 `updateAvailable=vX.Y.Z` 提示、`driveOAuth=bound\|unbound` 及动态 `Host Routing Notes`）、Win32 单实例唤醒、系统托盘菜单、托盘隐藏态零轮询事件推送、图标运行时注入与代理优先的 `tauri-plugin-updater` 更新器。 |

## 2. 前端与构建脚本（`src/` & `scripts/`）

- `src/App.vue` & `src/style.css`：Vue 3 单页控制台，采用 Material You 双主题（默认冰蓝底壳 **Gemini Daylight** `#eef3fa` 与深色 **Ocean Slate Dark** `#151c2c`）、`196px` 窄侧栏四字导航、`MCP 服务` 2x2 对称单行内置引擎卡片（`Git` / `DevServer` / `Net` / `Window`）与单行外部服务列表。
- `scripts/generate-icons.mjs`：零依赖像素级图标生成器，同时产出四向官方 Gemini 配色的 C1 连续内凹四芒星镂空圆形 App Logo（PNG / 多帧 32-bit ICO / SVG）与内嵌同款圆形 Logo 的 2.5D 半开牛皮纸箱 NSIS 安装包图标（`src-tauri/icons/installer-icon.ico`）。
