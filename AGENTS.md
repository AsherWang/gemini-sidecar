# AGENTS.md

`gemini-sidecar` 是面向官方 Windows Gemini 桌面端的开源（MIT）系统托盘伴侣与本地 MCP 网关（**Tauri v2 + 100% Rust 后端 + Vue 3 / TypeScript / Vite 6 前端**，包管理器固定使用 **`pnpm`**）。它向 `%USERPROFILE%\.gemini\users\*\sidecar\gsc.ps1` 注入零依赖客户端，在 `RequiresNetworkAccess: false`（**全程零审批弹窗、零公网隧道**）下通过 NTFS 原子文件队列桥接宿主机 4 大内置引擎（`core-git` / `core-devserver` / `core-net` / `core-window`）与外部 `stdio` / `Streamable-HTTP` MCP 服务。

## 1. 构建、测试与发版命令

```powershell
# 前端类型检查与生产构建（修改 src/ 必跑）
pnpm run build

# Rust 编译检查与单元测试（修改 src-tauri/ 必跑，工作目录：src-tauri/）
cargo check
cargo test --lib

# 重新生成圆形镂空 App Logo 与半开纸箱 NSIS 安装包图标
node scripts/generate-icons.mjs
```

- **Gemini 桌面端自举执行**：若本机 Sidecar 已常驻，一律通过 `& "$env:HOME\sidecar\gsc.ps1" call core-devserver run_task`（保持 `RequiresNetworkAccess: false`；仅 `cargo` 拉取远程新依赖时传 `useProxy: true`）执行宿主机 `pnpm` / `cargo` / `git` / `node`。
- **发版流程**：同步更新 **4 处**版本号（`package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`、`src/App.vue` 中的 `currentAppVersion`）→ 推送 `main` → 推送标签 `git tag vX.Y.Z && git push origin vX.Y.Z` 触发 `.github/workflows/release.yml` 自动签名打包。

## 2. 全局硬性红线（Do & Don't）

- **DO NOT 引入任何交互式审批弹窗**：消除繁琐弹窗是本项目的核心存在价值。严禁增加托盘确认框或 `ask` 审批流；安全与防呆一律通过静态白名单、硬拦截 `git --force`、`redact.rs` 自动脱敏与 `win_ui.rs` 真人动鼠标退让静默实现。
- **DO NOT 硬编码私有信息或泄露私钥**：仓库内严禁写入特定公司域名、个人私有路径或测试密钥；更新源仓库标识统一从 `Cargo.toml` 动态派生，签名私钥仅存于宿主机 `~/.tauri/gemini-sidecar.key` 与 GitHub Secret `TAURI_SIGNING_PRIVATE_KEY`。
- **DO NOT 破坏低文字密度 UI 与图标缓存契约**：保持 Material You 双主题（`#eef3fa` / `#151c2c`）、`196px` 窄侧栏四字导航、无说明性长段落、单行引擎/服务卡片（不展示副标题或连接串）、只读 `ⓘ` 参数弹窗（不放 JSON 运行器）、单列 `常规启动` 开关；保留 `src-tauri/build.rs` 的 `cargo:rerun-if-changed=icons/*` 与 `lib.rs` 的 `include_bytes!` + `set_icon` 运行时图标注入。
- **DO NOT 绕过 Windows 子进程与管道契约**：所有子进程必须加 `CREATE_NO_WINDOW` 并绑定 `WinJobObject`；`run_task` 必须保留 `PATHEXT` 解析、`npm_config_yes=true` + `Stdio::null()`、`NO_PROXY` 同步与流式超时输出保留；`gsc.ps1` 必须使用 `Write-Output` 输出并在非 `-Raw` 失败时 `throw` 终止调用方脚本。
- **DO NOT 在本文件堆砌版本流水账**：本文件随每次对话常驻注入上下文，须严格控制在 80 行以内以保护指令遵循率与 Prompt Cache 命中率。

## 3. 按需深读索引（Progressive Disclosure）

| 任务场景 | 必读文档 | 维护规则 |
| :--- | :--- | :--- |
| 修改 Rust 模块、NTFS IPC、`batch` 插值、脱敏或 `core-window` | [`docs/architecture.md`](docs/architecture.md) | 仅在模块边界或核心协议变更时同步更新 |
| 规划新功能、核对 **`[暂不实现]`** 边界、发版后更新进度与待办 | [`docs/roadmap.md`](docs/roadmap.md) | 每次完成特性、发版或调整待办时在同一笔提交更新该文件 |

## 4. 完成定义（Definition of Done）

- [ ] 前端改动已通过 `pnpm run build`，Rust 改动已通过 `cargo check` 与 `cargo test --lib`（零警告、零失败）。
- [ ] 若修改了 `bridge.rs` 中的 `gsc.ps1` 模板，已校验并同步本机 `$env:HOME\sidecar\gsc.ps1`。
- [ ] 涉及功能演进或待办变更时，已同步更新 `docs/roadmap.md`（且未破坏标记为 `[暂不实现]` 的架构边界）。
