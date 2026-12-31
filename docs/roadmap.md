# Gemini Sidecar 演进路线图与里程碑归档

> 本文档统一管理项目的**待办优先级**、**明确暂缓边界（`[暂不实现]` / `[暂不考虑]`）**与**历史版本归档**。每次完成新特性或发版后，请在此文件同步状态，保持根目录 `AGENTS.md` 精简稳定。

## 1. 待办演进队列（Active Backlog，按优先级排序）

1. **静默工作区护栏与本地会话校验（中优）**
   - 提供可选的工作区根目录静态白名单（例如限定 `core-git` / `core-devserver` 可操作的根目录范围；留空时默认无感全权限，**严禁引入任何交互式确认弹窗**）。
   - 为 `gsc.ps1` 与宿主机 NTFS IPC 增加本地会话随机 Token 校验。
2. **IDE 伴生上下文桥接（中优）**
   - 对齐本地 `%TEMP%\gemini\ide\gemini-ide-server-*.json` 伴生发现协议，支持按需读取 VS Code / Cursor 当前激活文件、光标选区并唤起原生 `openDiff` 差异对比视图。
3. **托盘态轻量可观测性（低优）**
   - 当存在活跃驻留进程或长耗时 MCP 调用时，支持系统托盘 Tooltip 动态展示活跃进程数与最近调用摘要。

## 2. 明确暂缓 / 架构边界项（Deferred — 除非用户明确指令，否则不启动）

- **`[暂不考虑]` 免 OAuth 本地图片预览替代通道（本地 `AES-256-GCM` 端到端加密 + 免费匿名临时文件站 / 自备 OSS·R2 预签名直传）**
  - **背景与方案设想**：针对未配置 Google Drive OAuth 的场景，可在 Sidecar 本地使用每次随机生成的 256-bit `AES-256-GCM` 密钥与 Nonce 将截图加密为纯密文块（`.enc`），上传至支持 1 小时自动销毁的免费匿名临时文件站（或用户自配的阿里云 OSS / 腾讯云 COS / Cloudflare R2 预签名桶）；一次性密钥不触网、仅通过本地 NTFS IPC 返回给当前会话，由云端 Linux 容器下载密文后在本地 Python 解密还原出 `.png` 并调用云端 `view_file` 多模态看图。
  - **暂不考虑原因**：当前 `core-net` 已基于用户自有 Google Drive 私有 `_gemini_staging` 目录完成 `push_drive_file` / `pull_drive_file` 双向闭环（配合 24 小时过期临时文件自动清理、`driveOAuth=bound|unbound` 状态透出及未绑定优雅降级），官方自有云盘稳定性高、零第三方公共站点限流或可用性风险，现阶段无需引入外部免费站依赖或额外对象存储配置项。
- **`[暂不实现]` 收编或内置托管外部重度桌面管控子插件（如 `gemini-pc-mcp` / Windows UIA 无障碍控件树与系统管家套件）**
  - **背景与方案设想**：社区项目（如 `Waddah0-0/gemini-pc-mcp`）支持 `gemini-pc-mcp.exe start --transport stdio` 纯本地模式，可提供基于 Windows UIA 无障碍控件树的语义点击（`ui_inspect` / `ui_click`）、本地 OCR 以及系统音量/剪贴板/进程服务管理等 30+ 项 OS 桌面管家工具；理论上可将其作为 `gemini-sidecar` 内置一键启停的托管 `stdio` 子插件/预设集成，同时免除公网或 Tailscale 隧道配置。
  - **暂不实现原因**：当前内置 `core-window`（DWM `PrintWindow` 后台定点截图 + 坐标刻度尺 + 毫秒级 `SendInput` 键鼠追帧序列）配合外部 `dd-playwright` 已闭环覆盖核心编码、桌面端与 Godot 硬件加速窗口验收场景。现阶段保持 `<10MB` 纯 Rust 轻量内核，不内置捆绑重度 OS 管家面；若有临时需求，可直接通过现有的外部 `stdio` MCP 服务配置手动挂载。
- **`[暂不实现]` 任何形式的交互式审批弹窗（原生托盘确认框 / `ask` 审批模式）**
  - **暂不实现原因**：`gemini-sidecar` 的核心价值正是消除官方沙箱繁琐的逐次确认弹窗；安全边界一律通过静态配置（如目录白名单、硬拦截 `--force`、输出密钥自动脱敏、真人动鼠标自动退让）静默执行。

## 3. 已完成里程碑归档（截至 v0.2.3）

- **v0.2.3**：
  - 内置「复制 Skill」引导模板升级至 `SKILL_TEMPLATE_REV = 3`：采用高召回率 `Use ALWAYS when working on local projects or folders...` 强触发描述（覆盖本地 UI/组件/草稿预览、原型验证、`node`/`python` 脚本、构建、Git、桌面/Godot 窗口截图键鼠、浏览器验证与云盘中转），清理触发 Google 云端 `ZIP_NOT_CLEAN` 安全扫描拦截的敏感措辞并补充回归单测。
- **v0.2.2**：
  - 按设备静默热更与多电脑版本兼容协商架构：云端 `SKILL.md` 锁定为账号全局通用瘦路由（严禁内嵌自改写指令以符合 Google Skill `ZIP_NOT_CLEAN` 安全扫描规范），动态路由规则（`Host Routing Notes`）、工具级 `usageNotes`/`examples` 与支持的 CLI 动作集全部随本机客户端启动经 `gsc.ps1 brief` / `schema` 实时静默下发。
  - 跨设备旧版客户端防冲突与后台升级提醒：Rust 守护进程在启动后 8 秒及每 6 小时静默检查远端新版本（即使最小化驻留托盘未开界面亦生效），在 `gsc.ps1 brief` 头部输出 `> Host: vX.Y.Z | updateAvailable=vA.B.C | actions=...`；同一 Gemini 账号切换至旧版电脑时自动按该机实际 `brief` 能力优雅降级执行（不篡改云端 Skill、零跨机乒乓覆盖）并友好提示一次客户端可更新。
- **v0.2.1**：
  - `core-net` 双向私有云盘中转闭环：新增 `push_drive_file`（单文件 `localPath` 与 4 路并发批量 `localPaths`/`items` 原生二进制上传至私有 `_gemini_staging` 目录，零公开链接分享，支持与 `core-window` `capture_window` 在 `gsc.ps1 batch` 中链式回传 `fileId` 供云端多模态看图）。
  - 云盘 `_gemini_staging` 临时文件自动过期清理与目录缓存自愈：上传成功后按节流周期在后台静默清理 `_gemini_staging` 内超过 24 小时（可通过 `pruneOlderThanHours` 调整）的历史截图/临时产物，目录 ID 缓存支持 30 分钟新鲜度刷新与 `404` 自愈重建。
  - 状态透出与定型瘦路由 Skill：`gsc.ps1 brief` 实时透出 `driveOAuth=bound|unbound`，未绑定时返回确定性 `[DRIVE_OAUTH_NOT_BOUND]` 标识并优雅降级；根 `AGENTS.md` 重构为单层渐进式披露架构，云端 `SKILL.md` 收敛定型并将工具级范例下沉至内置 `input_schema`。
- **v0.2.0**：
  - 单次 IPC 批量与链式编排（`gsc.ps1 batch_read` 8 路只读并发与写操作原子预检拦截；`gsc.ps1 batch` 顺序 `{{<stepId>.<field>}}` / `{{prev.<field>}}` 强类型跨步插值与空值熔断；`argumentsRaw` 无损 JSON 透传）。
  - 零外部依赖高置信度输出密钥脱敏（`redact.rs` 自动遮蔽 PEM 私钥、内嵌账密、Bearer/JWT、主流厂商前缀 Token 与明确机密键值并保留 4 位指纹，跳过 `image/*` Base64 与业务句柄，无冗余 UI 开关）。
  - 新增第 4 个内置引擎 `core-window`（`win_ui.rs` + 2x2 `Window` 对称卡片），提供 `list_windows`、`capture_window`（`PW_RENDERFULLCONTENT` 硬件加速窗口/Godot 画布定点截图 + 可选坐标刻度尺）与 `window_input_seq`（毫秒级 `SendInput` 扫描码+虚拟键追帧序列、中途截帧、RAII 松键保护与真人动鼠标退让熔断，14/14 单元测试通过）。
- **v0.1.6 ~ v0.1.9**：
  - `v0.1.9`：修复 `gsc.ps1` 进程内调用管道捕获问题（改用 `Write-Output` + 非 `-Raw` 失败 `throw` 熔断），新增 `gsc.ps1 logs [server] [limit]` 诊断子命令。
  - `v0.1.8`：移除 `内置引擎` 与 `外部服务` 副标题行，保持单行对齐并隐藏含敏感路径或 Token 的连接串。
  - `v0.1.7`：`版本更新` 持久化精确到秒的 `上次检查` 时间戳并实时读取运行版本；`常规启动` 改为单列独立行开关。
  - `v0.1.6`：设计并接入内嵌圆形 App Logo 的 2.5D 半开牛皮纸箱专属 NSIS 安装包图标（`installer-icon.ico`）。
- **v0.1.0 ~ v0.1.5**：
  - Tauri v2 + 100% Rust + Vue 3 核心架构，内置 `core-git` / `core-devserver` / `core-net`（含直连优先探测回退本地代理与 `pull_drive_file` 私有云盘拉取解压阅后即焚）、外部 `stdio` & `Streamable-HTTP` MCP 连接池、主流客户端配置一键导入、`PATHEXT` 与非交互 `npx` 加固、Material You 明暗双主题与 C1 互补镂空四色圆形图标、`tauri-plugin-updater` 代理优先自动更新与 GitHub Actions 自动签名发版流水线。
