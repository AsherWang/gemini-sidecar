# Gemini Sidecar 演进路线图与里程碑归档

> 本文档统一管理项目的**待办优先级**、**明确暂缓边界（`[暂不实现]`）**与**历史版本归档**。每次完成新特性或发版后，请在此文件同步状态，保持根目录 `AGENTS.md` 精简稳定。

## 1. 待办演进队列（Active Backlog，按优先级排序）

1. **静默工作区护栏与本地会话校验（中优）**
   - 提供可选的工作区根目录静态白名单（例如限定 `core-git` / `core-devserver` 可操作的根目录范围；留空时默认无感全权限，**严禁引入任何交互式确认弹窗**）。
   - 为 `gsc.ps1` 与宿主机 NTFS IPC 增加本地会话随机 Token 校验。
2. **IDE 伴生上下文桥接（中优）**
   - 对齐本地 `%TEMP%\gemini\ide\gemini-ide-server-*.json` 伴生发现协议，支持按需读取 VS Code / Cursor 当前激活文件、光标选区并唤起原生 `openDiff` 差异对比视图。
3. **托盘态轻量可观测性（低优）**
   - 当存在活跃驻留进程或长耗时 MCP 调用时，支持系统托盘 Tooltip 动态展示活跃进程数与最近调用摘要。

## 2. 明确暂缓 / 架构边界项（Deferred — 除非用户明确指令，否则暂不实现）

- **`[暂不实现]` 收编或内置托管外部重度桌面管控子插件（如 `gemini-pc-mcp` / Windows UIA 无障碍控件树与系统管家套件）**
  - **背景与方案设想**：社区项目（如 `Waddah0-0/gemini-pc-mcp`）支持 `gemini-pc-mcp.exe start --transport stdio` 纯本地模式，可提供基于 Windows UIA 无障碍控件树的语义点击（`ui_inspect` / `ui_click`）、本地 OCR 以及系统音量/剪贴板/进程服务管理等 30+ 项 OS 桌面管家工具；理论上可将其作为 `gemini-sidecar` 内置一键启停的托管 `stdio` 子插件/预设集成，同时免除公网或 Tailscale 隧道配置。
  - **暂不实现原因**：当前内置 `core-window`（DWM `PrintWindow` 后台定点截图 + 坐标刻度尺 + 毫秒级 `SendInput` 键鼠追帧序列）配合外部 `dd-playwright` 已闭环覆盖核心编码、桌面端与 Godot 硬件加速窗口验收场景。现阶段保持 `<10MB` 纯 Rust 轻量内核，不内置捆绑重度 OS 管家面；若有临时需求，可直接通过现有的外部 `stdio` MCP 服务配置手动挂载。
- **`[暂不实现]` 任何形式的交互式审批弹窗（原生托盘确认框 / `ask` 审批模式）**
  - **暂不实现原因**：`gemini-sidecar` 的核心价值正是消除官方沙箱繁琐的逐次确认弹窗；安全边界一律通过静态配置（如目录白名单、硬拦截 `--force`、输出密钥自动脱敏、真人动鼠标自动退让）静默执行。

## 3. 已完成里程碑归档（截至 v0.2.0+）

- **Unreleased (post-v0.2.0)**：
  - `core-net` 双向私有云盘中转闭环：新增 `push_drive_file`（单文件 `localPath` 与 4 路并发批量 `localPaths`/`items` 上传至私有 `_gemini_staging` 目录，零公开链接分享，支持与 `core-window` `capture_window` 在 `gsc.ps1 batch` 中链式回传 `fileId` 供云端多模态看图），`gsc.ps1 brief` 实时透出 `driveOAuth=bound|unbound`，未绑定时返回确定性 `[DRIVE_OAUTH_NOT_BOUND]` 标识并在 Skill 模板中沉淀会话级降级提醒策略。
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
