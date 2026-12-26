# AGENTS.md — Gemini Sidecar 协作与演进上下文

> **会话接力契约**：本文件是跨 AI 会话的单一事实源（Single Source of Truth）。新会话开始时先读本文件，无需向用户重复询问项目背景；**每次完成新特性、架构调整或发版后，必须在同一笔提交中同步更新底部的「当前进度」与「下一步待办」**。

## 1. 项目定位与核心机制

`gemini-sidecar` 是面向 Windows 官方 Gemini 桌面端的开源（MIT）系统托盘伴侣应用（**Tauri v2 + 100% Rust 后端 + Vue 3 / TypeScript / Vite 6 前端**）：
- **解决痛点**：官方 Windows Gemini 桌面端沙箱未开放本地 `stdio` MCP、每次联网命令均弹审批框、`RequiresNetworkAccess: false` 阻断 `127.0.0.1` 回环端口、跨轮次孙子进程（`vite`/`esbuild`/`chromium`）残留锁端口、缺少 `fnm`/`nvm`/`pnpm`/`cargo`/`uvx` 环境变量及本地代理（`127.0.0.1:10808`）分流能力。
- **零隧道 IPC 架构**：启动时自动扫描 `%USERPROFILE%\.gemini\users\*` 并注入零依赖客户端 `sidecar/gsc.ps1`；Gemini 沙箱在 `RequiresNetworkAccess: false`（零弹窗）下通过 NTFS 原子文件队列与宿主机常驻 Sidecar 通信，多模态 `image/*` Base64 与 `>32KB` 大文本自动落盘至 `$env:GEMINI_WORKSPACE_DIR\sidecar-artifacts\`。

## 2. 常用构建、校验与发版命令

```powershell
# 前端类型检查 + Vite 生产打包（每次改前端必跑）
pnpm run build

# Rust 后端编译校验与单元测试（每次改 src-tauri/ 必跑，目录：src-tauri/）
cargo check
cargo test --lib

# 重新生成全尺寸互补镂空圆形图标（PNG / 多帧 32-bit ICO / SVG）
node scripts/generate-icons.mjs
```

- **Gemini 桌面端自举开发约定**：若当前会话运行在 Windows Gemini 桌面端且本机 Sidecar 已常驻，统一通过 `& "$env:HOME\sidecar\gsc.ps1" call core-devserver run_task`（设置 `RequiresNetworkAccess: false`；`cargo` 拉取新依赖时传 `useProxy: true`）在宿主机执行 `pnpm` / `cargo` / `git` / `node`，全程零网络确认弹窗。
- **版本发布流程**：同步修改 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 三处 `version` → 提交推送 `main` → 打标签推送 `git tag vX.Y.Z && git push origin vX.Y.Z`。GitHub Actions（`.github/workflows/release.yml`，已配好仓库 Secret `TAURI_SIGNING_PRIVATE_KEY`）会自动构建签名版 NSIS 安装包（`-setup.exe`）、`.sig` 与 `latest.json`，供客户端内置更新器检测升级。

## 3. 代码结构索引与硬性红线（Do & Don't）

### 核心模块职责
- `src-tauri/src/win_job.rs`：RAII `WinJobObject`（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）+ `taskkill /T /F`，确保退出或停止时整棵孙子进程树零残留。
- `src-tauri/src/builtins.rs`：3 个进程内模块——`core-net`（纯 Rust `reqwest` + `rustls`，**直连优先 2.5s 握手探测 + 10 分钟主机级不可达缓存 + 自动回退本地 `SOCKS5h/HTTP` 代理**，含 `pull_drive_file` 私有云盘拉取/解压/阅后即焚、远程下载与图片尺寸探测）、`core-git`（调度宿主机 `git.exe` 以复用 SSH 密钥、凭据管理器与 Git 钩子，拦截 `--force`）、`core-devserver`（常驻开发服托管与一次性 `run_task` 执行器）。
- `src-tauri/src/gdrive.rs`：本地回环 Google Drive OAuth 2.0 授权（`%LOCALAPPDATA%\GeminiSidecar\gdrive_auth.json` 持久化与 `refresh_token` 自动续期），支持按私有 `fileId` 直拉文件、自动解压 `.zip` 并在校验落盘后自动删除云盘临时中转文件（无需开放公开外链）。
- `src-tauri/src/mcp_client.rs`：外部 `stdio` 与 `streamable-http` MCP 连接池（支持单服务独立代理开关、`stderr` 尾部捕获、超时 `notifications/cancelled`）。
- `src-tauri/src/config.rs`：`%LOCALAPPDATA%\GeminiSidecar` 原子配置读写（含 `.bak` 快照）、宿主机工具链自动探测、Antigravity / Cursor / Claude Desktop 配置一键扫描导入。
- `src-tauri/src/bridge.rs`：沙箱目录探测、`gsc.ps1` 注入、退避式无锁 IPC 循环、动态 Skill 初始化提示词生成。
- `src-tauri/src/lib.rs`：Tauri 状态中枢、系统托盘菜单、窗口/托盘图标运行时注入、复用本地代理的 `tauri-plugin-updater` 更新检测与先停机清锁后升级逻辑。
- `src/App.vue` & `src/style.css`：Vue 3 单页控制台与 Material You 双主题样式 Token。

### 严禁违反的设计与工程红线
1. **通用开源红线**：仓库内严禁硬编码任何特定公司域名、内部私有路径或业务脚本；更新源仓库标识统一从 `Cargo.toml` 元数据动态派生。
2. **极简低文字密度 UI 红线**：
   - 保持 Google Material You **Gemini Daylight**（冰蓝底壳 `#eef3fa` + 纯白内嵌圆角画布 + 极光渐变 + 语义彩色圆角图标块）默认主题与 **Ocean Slate Dark**（`#151c2c`）一键切换。
   - **严禁堆砌说明性长段落**：保持 `216px` 窄侧栏与四字中文导航（`MCP 服务` / `驻留进程` / `调用记录` / `偏好设置` / `如何开始`），顶栏不写技术副标题；首次复制 Skill 指引统一放在底部 `如何开始` 页签（`偏好设置` 中不重复放置）；`驻留进程` 不放手动路径启动表单；工具详情按钮保持圆圈信息图标 `ⓘ`（点击打开**只读**的方法与结构化参数说明弹窗，**不放** JSON 输入框与运行按钮）；`调用记录` 保持单行折叠流；路径列表浓缩为悬停看完整路径的状态胶囊。
3. **互补镂空图标、半开纸箱安装包图标与缓存红线**：
   - 应用、托盘与侧栏图标为**实心正圆 + 中心真实透明（`alpha = 0` / SVG `evenodd`）C1 连续 Gemini 四芒内凹菱形负空间镂空**，四向色彩严格对齐官方 Gemini 四色（上红 `#F23E34`、左黄 `#FFBC00`、下绿 `#1CB054`、右 Gemini 蓝 `#2B80FF`）；Windows NSIS 安装包图标（`src-tauri/icons/installer-icon.ico`，绑定于 `bundle.windows.nsis.installerIcon`）为**2.5D 半开牛皮纸箱 + 内部嵌入同款互补镂空圆形 App Logo**，两者均统一由 `scripts/generate-icons.mjs` 零依赖生成。
   - 必须保留 `src-tauri/build.rs` 中的 `cargo:rerun-if-changed=icons/*`（含 `installer-icon.ico`）以及 `lib.rs` 中的 `include_bytes!` 依赖追踪与 `main_win.set_icon` 运行时注入，防止 Cargo 过程宏增量缓存或 Windows Explorer `iconcache.db` 导致任务栏图标不刷新。
4. **Windows 子进程兼容红线**：
   - 所有子进程必须加 `CREATE_NO_WINDOW` 并绑定 `WinJobObject`。
   - `run_task` 必须保留基于 `effective_path` 的 Windows `PATHEXT`（`.exe/.cmd/.bat/.com`）解析、注入 `npm_config_yes=true` 与 `Stdio::null()`（防止 `npx` 发版脚本卡死）、从 `bypass_domains` 同步生成 `NO_PROXY`、超时保留已流式输出的 `stdout/stderr`，以及自动清理沙箱遗留的空 `PowerShell\ModuleAnalysisCache` 目录。
5. **私钥安全红线**：签名私钥仅存放在宿主机 `~/.tauri/gemini-sidecar.key` 与 GitHub Actions Secret，**严禁**写入仓库或输出到日志。

## 4. 当前进度（截至 v0.1.9）

- [x] Tauri v2 + Rust + Vue 3 核心架构、3 大内置引擎（`core-git` / `core-devserver` / `core-net`）、外部 `stdio` & `HTTP` MCP 连接池与主流客户端配置一键导入。
- [x] Windows `PATHEXT` 全局 `.cmd` 解析、`npx` 非交互发版加固、`NO_PROXY` 自动同步、流式超时输出保留与 Rust 单元测试。
- [x] `gsc.ps1` 自动注入与 `@gemini-sidecar` 云端 Skill 实机闭环验证（零弹窗驱动 Git、构建与外部 `dd-playwright` / `dingtalk-docs`）。
- [x] Material You 明暗双主题重构、低文字密度减法改版（移除左下角冗余代理胶囊，新增底部 `如何开始` 引导页签）、`ⓘ` 只读工具方法说明弹窗、Google Gemini 四色互补镂空圆形图标。
- [x] 接入 `tauri-plugin-updater` 端内自动更新（开启代理时优先走本地代理检测与下载安装包，不通再回退直连）、`.github/workflows/release.yml` 自动打包签名流水线（已发布 `v0.1.0` ~ `v0.1.5`）。
- [x] 新增 `core-net / pull_drive_file` 私有 Google Drive 中转直拉（直连优先探测 + 失败自动回退本地代理 + 单文件/并发批量 `fileIds`/`items` + ZIP 自动解压 + 落盘后自动清理云盘临时文件；配套带控制台直达跳转的 `?` 帮助说明弹窗）。
- [x] `README.md` 已补充醒目的居中互补镂空 Logo、AI 开发声明与“未做安全审查/权限沙箱隔离”风险提示。
- [x] `v0.1.2` 体验与健壮性全量打磨：Win32 命名互斥量单实例守护（二次启动自动唤醒托盘主窗）、Windows 注册表 `HKCU\...\Run` 开机静默自启（`--minimized`）、`stdio`/`HTTP` MCP 断连透明重连自愈、托盘隐藏零轮询 + Rust 事件推送刷新、7 天 TTL 临时落盘产物自动清理、`添加服务` 一键粘贴 `mcpServers` JSON 解析回填/批量导入、`驻留进程` `localhost:<port>` 胶囊一键浏览器打开、紧凑默认窗口尺寸（`960x640`，最小 `820x540`）。
- [x] `v0.1.3` ~ `v0.1.5` 偏好设置信息架构重构与代理优先更新：移除顶栏全局「保存」按钮；拆出独立「常规启动」单列（一行一个）即时 `m3-switch` 开关卡片（仅保留 `开机静默自启` 与 `关闭驻留托盘` 拨动即存；`gsc.ps1` 固定在每次启动时自动同步最新脚本，并从界面隐藏低频 `大文本落盘` 控件）；「本地代理」默认折叠为单行（仅展示 `host:port` 胶囊、右侧「编辑」按钮与即时总开关，点击「编辑」展开表单、保存后自动收起）；客户端更新检测与安装包下载改为开启代理时优先走代理（180s 超时保障大包下载）、失败再回退直连，并在常驻超过 12 小时唤醒主窗口时自动静默复查更新。
- [x] `v0.1.6` 定制 Windows NSIS 安装包专属图标（`src-tauri/icons/installer-icon.ico` & `installer-icon.png`，通过 `tauri.conf.json` 的 `bundle.windows.nsis.installerIcon` 接入）：替换为 2.5D 半开牛皮纸箱造型，内部自然嵌入互补镂空四色圆形 App Logo。
- [x] `v0.1.7` 偏好设置细节优化：「版本更新」状态后补充本地持久化的等宽数字「上次检查 YYYY-MM-DD HH:mm:ss」时间戳（动态读取 `getVersion()`）；「常规启动」卡片改为单列一行一个全宽开关布局。
- [x] `v0.1.8` `MCP 服务` 列表单行极简化：移除顶部「内置引擎」三张卡片下方的 `core-* · N` 副标题，并移除下方「外部服务」列表每一行的启动命令/地址副标题，全页保持单行垂直居中对齐且避免列表直接裸露长路径与令牌参数。
- [x] `v0.1.9` 修复 `gsc.ps1`（`src-tauri/src/bridge.rs`）多步 PowerShell 脚本编排下的输出捕获与错误熔断问题：将 `[Console]::Out.WriteLine` 替换为标准管道流 `Write-Output`（修复 `$var = & gsc.ps1 ... | ConvertFrom-Json` 拿不到返回值变成 `$null` 导致后续步骤空参数报错的问题）；非 `-Raw` 模式下 `ok == false` 改为 `throw` 终止异常（第一步失败立即熔断父脚本，防止后续请求连环空跑刷屏）；并新增 `gsc.ps1 logs [server] [limit]` 调用记录查询子命令。

## 5. 下一步待办（按优先级排序）

1. **安全与权限护栏阶段（高优，MVP 阶段明确延后项）**：
   - 增加可配置的工作区目录白名单（限制 `core-git` / `core-devserver` 可操作的根目录范围）。
   - 为 `gsc.ps1` 与宿主机 IPC 增加本地会话随机 Token 校验，并支持为高危命令（如生产环境发版脚本或破坏性操作）配置可选原生托盘弹窗确认。
2. **托盘态可观测性打磨（低优）**：
   - 当有活跃驻留进程或正在执行耗时 MCP 调用时，支持系统托盘 Tooltip 动态显示当前活跃进程数与最近调用摘要。
