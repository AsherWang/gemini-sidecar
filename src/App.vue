<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from "vue";
import { sidecarApi } from "./api";
import type {
  BridgeTargetStatus,
  CallLogEntry,
  DashboardSnapshot,
  DevServerInfo,
  ImportCandidate,
  McpServerSpec,
  McpToolSchema,
  ServerRuntimeStatus,
  SidecarSettings,
} from "./types";

type TabId = "servers" | "devservers" | "inspector" | "bridge";

const activeTab = ref<TabId>("servers");
const loading = ref(false);
const toastMsg = ref<string | null>(null);
const busyServer = ref<string | null>(null);

const snapshot = ref<DashboardSnapshot | null>(null);

// Editable settings copy
const settingsDraft = ref<SidecarSettings | null>(null);
const bypassDomainsText = ref("");

// External config import modal
const showImportModal = ref(false);
const importCandidates = ref<ImportCandidate[]>([]);
const selectedImportKeys = ref<Record<string, boolean>>({});
const importOverwrite = ref(false);

// Add / Edit server modal
const showServerModal = ref(false);
const editingServer = reactive({
  name: "",
  transport: "stdio" as "stdio" | "streamable-http",
  command: "npx",
  argsText: "-y @modelcontextprotocol/server-filesystem D:/workspace",
  cwd: "",
  envText: "",
  url: "",
  headersText: "",
  useProxy: false,
});

// Tool Playground modal
const showPlayground = ref(false);
const pgServer = ref<ServerRuntimeStatus | null>(null);
const pgSelectedTool = ref<McpToolSchema | null>(null);
const pgArgsText = ref("{}");
const pgOutput = ref("");
const pgRunning = ref(false);

// DevServer starter & log drawer
const devForm = reactive({
  projectDir: "D:/workspace",
  script: "dev",
  customId: "",
});
const activeLogServerId = ref<string | null>(null);
const devOnlyErrors = ref(false);
const devLogLines = ref<string[]>([]);

let pollTimer: number | null = null;

function showToast(msg: string) {
  toastMsg.value = msg;
  window.setTimeout(() => {
    if (toastMsg.value === msg) toastMsg.value = null;
  }, 3200);
}

async function refreshSnapshot(syncSettings = false) {
  try {
    const data = await sidecarApi.getSnapshot();
    snapshot.value = data;
    if (syncSettings || !settingsDraft.value) {
      settingsDraft.value = JSON.parse(JSON.stringify(data.settings));
      bypassDomainsText.value = data.settings.proxy.bypassDomains.join(", ");
    }
    if (activeLogServerId.value) {
      const exists = data.devServers.some((d) => d.id === activeLogServerId.value);
      if (exists) {
        devLogLines.value = await sidecarApi.getDevServerLogs(
          activeLogServerId.value,
          devOnlyErrors.value
        );
      }
    }
  } catch (err) {
    console.error("Failed to fetch snapshot:", err);
  }
}

onMounted(async () => {
  loading.value = true;
  await refreshSnapshot(true);
  loading.value = false;
  pollTimer = window.setInterval(() => {
    refreshSnapshot(false);
  }, 2500);
});

onUnmounted(() => {
  if (pollTimer !== null) window.clearInterval(pollTimer);
});

const builtinServers = computed<ServerRuntimeStatus[]>(() =>
  (snapshot.value?.servers ?? []).filter((s) => s.builtin)
);

const externalServers = computed<ServerRuntimeStatus[]>(() =>
  (snapshot.value?.servers ?? []).filter((s) => !s.builtin)
);

const connectedCount = computed(
  () => (snapshot.value?.servers ?? []).filter((s) => s.state === "connected").length
);

const runningDevCount = computed(
  () => (snapshot.value?.devServers ?? []).filter((d) => d.running).length
);

const bridgeInstalledCount = computed(
  () => (snapshot.value?.bridges ?? []).filter((b: BridgeTargetStatus) => b.installed).length
);

async function handleToggleServer(srv: ServerRuntimeStatus, enabled: boolean) {
  try {
    const list = await sidecarApi.toggleServer(srv.name, enabled);
    if (snapshot.value) snapshot.value.servers = list;
    await refreshSnapshot(true);
  } catch (e) {
    showToast(`切换失败: ${String(e)}`);
  }
}

async function handleToggleProxy(srv: ServerRuntimeStatus, useProxy: boolean) {
  try {
    const list = await sidecarApi.toggleServerProxy(srv.name, useProxy);
    if (snapshot.value) snapshot.value.servers = list;
    showToast(`${srv.name} 本地代理注入已${useProxy ? "开启" : "关闭"}`);
  } catch (e) {
    showToast(`代理切换失败: ${String(e)}`);
  }
}

async function handleConnectOrRestart(srv: ServerRuntimeStatus) {
  busyServer.value = srv.name;
  try {
    const updated = await sidecarApi.connectOrRestartServer(srv.name);
    await refreshSnapshot(false);
    showToast(`${updated.name} 已连接 (${updated.toolCount} 个工具)`);
  } catch (e) {
    await refreshSnapshot(false);
    showToast(`连接失败: ${String(e)}`);
  } finally {
    busyServer.value = null;
  }
}

async function handleDeleteServer(name: string) {
  try {
    const list = await sidecarApi.deleteServer(name);
    if (snapshot.value) snapshot.value.servers = list;
    showToast(`已移除服务 ${name}`);
  } catch (e) {
    showToast(`删除失败: ${String(e)}`);
  }
}

function openAddServerModal(existing?: ServerRuntimeStatus) {
  if (existing && existing.spec) {
    const sp = existing.spec;
    editingServer.name = sp.name;
    editingServer.transport = sp.transport === "streamable-http" ? "streamable-http" : "stdio";
    editingServer.command = sp.command || "";
    editingServer.argsText = sp.args.join(" ");
    editingServer.cwd = sp.cwd || "";
    editingServer.envText = Object.entries(sp.env)
      .map(([k, v]) => `${k}=${v}`)
      .join("\n");
    editingServer.url = sp.url || "";
    editingServer.headersText = Object.entries(sp.headers)
      .map(([k, v]) => `${k}=${v}`)
      .join("\n");
    editingServer.useProxy = sp.useProxy;
  } else {
    editingServer.name = "";
    editingServer.transport = "stdio";
    editingServer.command = "npx";
    editingServer.argsText = "-y @modelcontextprotocol/server-everything";
    editingServer.cwd = "";
    editingServer.envText = "";
    editingServer.url = "";
    editingServer.headersText = "";
    editingServer.useProxy = false;
  }
  showServerModal.value = true;
}

function parseKeyValueLines(raw: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of raw.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const eq = trimmed.indexOf("=");
    if (eq > 0) {
      out[trimmed.slice(0, eq).trim()] = trimmed.slice(eq + 1).trim();
    }
  }
  return out;
}

async function handleSaveServer() {
  if (!editingServer.name.trim()) {
    showToast("请填写 MCP 服务名称");
    return;
  }
  const args = editingServer.argsText
    .trim()
    .split(/\s+/)
    .filter(Boolean);

  const spec: McpServerSpec = {
    name: editingServer.name.trim(),
    transport: editingServer.transport,
    enabled: true,
    command: editingServer.transport === "stdio" ? editingServer.command.trim() : null,
    args: editingServer.transport === "stdio" ? args : [],
    cwd: editingServer.cwd.trim() || null,
    env: parseKeyValueLines(editingServer.envText),
    url: editingServer.transport === "streamable-http" ? editingServer.url.trim() : null,
    headers: parseKeyValueLines(editingServer.headersText),
    useProxy: editingServer.useProxy,
    sourceTag: "Manual",
  };

  try {
    await sidecarApi.upsertServer(spec);
    showServerModal.value = false;
    await refreshSnapshot(false);
    showToast(`已保存服务 ${spec.name}`);
  } catch (e) {
    showToast(`保存失败: ${String(e)}`);
  }
}

async function openImportModal() {
  try {
    const list = await sidecarApi.scanImportableConfigs();
    importCandidates.value = list;
    const nextSel: Record<string, boolean> = {};
    for (const src of list) {
      for (const srv of src.servers) {
        nextSel[`${src.sourceName}::${srv.name}`] = true;
      }
    }
    selectedImportKeys.value = nextSel;
    showImportModal.value = true;
  } catch (e) {
    showToast(`扫描配置失败: ${String(e)}`);
  }
}

async function confirmImport() {
  const chosen: McpServerSpec[] = [];
  for (const src of importCandidates.value) {
    for (const srv of src.servers) {
      if (selectedImportKeys.value[`${src.sourceName}::${srv.name}`]) {
        chosen.push(srv);
      }
    }
  }
  if (chosen.length === 0) {
    showToast("未勾选任何服务");
    return;
  }
  try {
    await sidecarApi.importExternalServers(chosen, importOverwrite.value);
    showImportModal.value = false;
    await refreshSnapshot(false);
    showToast(`成功导入 ${chosen.length} 个 MCP 服务`);
  } catch (e) {
    showToast(`导入失败: ${String(e)}`);
  }
}

async function openPlayground(srv: ServerRuntimeStatus) {
  let target = srv;
  if (!srv.builtin && srv.tools.length === 0 && srv.enabled) {
    busyServer.value = srv.name;
    try {
      target = await sidecarApi.connectOrRestartServer(srv.name);
      await refreshSnapshot(false);
    } catch (e) {
      showToast(`预热获取工具失败: ${String(e)}`);
      busyServer.value = null;
      return;
    } finally {
      busyServer.value = null;
    }
  }
  pgServer.value = target;
  pgSelectedTool.value = target.tools[0] ?? null;
  pgArgsText.value = buildSampleArgs(pgSelectedTool.value);
  pgOutput.value = "";
  showPlayground.value = true;
}

function selectPlaygroundTool(t: McpToolSchema) {
  pgSelectedTool.value = t;
  pgArgsText.value = buildSampleArgs(t);
  pgOutput.value = "";
}

function buildSampleArgs(tool: McpToolSchema | null): string {
  if (!tool) return "{}";
  const props = (tool.inputSchema?.properties as Record<string, { type?: string }> | undefined) ?? {};
  const sample: Record<string, unknown> = {};
  for (const [k, meta] of Object.entries(props)) {
    if (meta?.type === "boolean") sample[k] = false;
    else if (meta?.type === "number" || meta?.type === "integer") sample[k] = 0;
    else if (meta?.type === "array") sample[k] = [];
    else sample[k] = "";
  }
  return JSON.stringify(sample, null, 2);
}

async function runPlaygroundTool() {
  if (!pgServer.value || !pgSelectedTool.value) return;
  let parsed: Record<string, unknown> = {};
  try {
    parsed = JSON.parse(pgArgsText.value || "{}");
  } catch (e) {
    pgOutput.value = `JSON 参数格式错误: ${String(e)}`;
    return;
  }
  pgRunning.value = true;
  pgOutput.value = "Running...";
  try {
    const res = await sidecarApi.playgroundCallTool(
      pgServer.value.name,
      pgSelectedTool.value.name,
      parsed
    );
    pgOutput.value = res;
    await refreshSnapshot(false);
  } catch (e) {
    pgOutput.value = `ERROR:\n${String(e)}`;
    await refreshSnapshot(false);
  } finally {
    pgRunning.value = false;
  }
}

async function handleStartDevServer() {
  if (!devForm.projectDir.trim() || !devForm.script.trim()) {
    showToast("请填写项目目录和启动脚本/命令");
    return;
  }
  try {
    const info = await sidecarApi.startDevServer(
      devForm.projectDir.trim(),
      devForm.script.trim(),
      devForm.customId.trim() || undefined
    );
    activeLogServerId.value = info.id;
    await refreshSnapshot(false);
    showToast(`已启动 ${info.id}`);
  } catch (e) {
    showToast(`启动失败: ${String(e)}`);
  }
}

async function handleStopDevServer(ds: DevServerInfo) {
  try {
    await sidecarApi.stopDevServer(ds.id);
    if (activeLogServerId.value === ds.id) {
      activeLogServerId.value = null;
      devLogLines.value = [];
    }
    await refreshSnapshot(false);
    showToast(`已终止进程树 ${ds.id}`);
  } catch (e) {
    showToast(`停止失败: ${String(e)}`);
  }
}

async function inspectDevLogs(ds: DevServerInfo) {
  activeLogServerId.value = ds.id;
  devLogLines.value = await sidecarApi.getDevServerLogs(ds.id, devOnlyErrors.value);
}

async function handleClearLogs() {
  await sidecarApi.clearCallLogs();
  await refreshSnapshot(false);
}

async function handleSaveSettings() {
  if (!settingsDraft.value) return;
  settingsDraft.value.proxy.bypassDomains = bypassDomainsText.value
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  try {
    await sidecarApi.updateSettings(settingsDraft.value);
    await refreshSnapshot(true);
    showToast("配置已保存并自动生成快照备份");
  } catch (e) {
    showToast(`保存配置失败: ${String(e)}`);
  }
}

async function handleRescanToolchains() {
  try {
    const found = await sidecarApi.rescanToolchains();
    if (snapshot.value) snapshot.value.discoveredToolchains = found;
    showToast("已重新扫描宿主机工具链");
  } catch (e) {
    showToast(`扫描失败: ${String(e)}`);
  }
}

async function handleInjectBridge() {
  try {
    const res = await sidecarApi.injectSandboxBridges();
    if (snapshot.value) snapshot.value.bridges = res;
    showToast(`已向 ${res.length} 个 Gemini 沙箱目录注入 gsc.ps1`);
  } catch (e) {
    showToast(`注入失败: ${String(e)}`);
  }
}

async function handleCopySkillPrompt() {
  try {
    const prompt = await sidecarApi.getSkillBootstrapPrompt();
    await navigator.clipboard.writeText(prompt);
    showToast("已复制 Skill 初始化指令！直接粘贴到 Gemini 对话框即可永久生效");
  } catch (e) {
    showToast(`复制失败: ${String(e)}`);
  }
}

function formatTime(iso: string): string {
  try {
    return new Date(iso).toLocaleTimeString();
  } catch {
    return iso;
  }
}
</script>

<template>
  <div class="layout">
    <!-- Left Sidebar -->
    <aside class="sidebar">
      <div class="brand">
        <div class="brand-icon">✦</div>
        <div>
          <div class="brand-title">Gemini Sidecar</div>
          <div class="brand-sub">v0.1.0 · Zero-Tunnel Hub</div>
        </div>
      </div>

      <nav class="nav">
        <button
          :class="['nav-item', { active: activeTab === 'servers' }]"
          @click="activeTab = 'servers'"
        >
          <span>⚡ MCP Servers</span>
          <span class="nav-pill">{{ connectedCount }}</span>
        </button>
        <button
          :class="['nav-item', { active: activeTab === 'devservers' }]"
          @click="activeTab = 'devservers'"
        >
          <span>🖥️ DevServers & Jobs</span>
          <span class="nav-pill">{{ runningDevCount }}</span>
        </button>
        <button
          :class="['nav-item', { active: activeTab === 'inspector' }]"
          @click="activeTab = 'inspector'"
        >
          <span>📡 Live Inspector</span>
          <span class="nav-pill">{{ snapshot?.callLogs.length ?? 0 }}</span>
        </button>
        <button
          :class="['nav-item', { active: activeTab === 'bridge' }]"
          @click="activeTab = 'bridge'"
        >
          <span>🔗 Proxy & Bridge</span>
          <span class="nav-pill">{{ bridgeInstalledCount }}</span>
        </button>
      </nav>

      <div class="sidebar-footer">
        <div class="status-row">
          <span class="dot dot-connected"></span>
          <span>Local Proxy: {{ snapshot?.settings.proxy.enabled ? `${snapshot.settings.proxy.host}:${snapshot.settings.proxy.port}` : "Off" }}</span>
        </div>
        <div class="status-row muted mono" style="font-size: 11px; margin-top: 4px">
          Win32 Job Object Guard Active
        </div>
      </div>
    </aside>

    <!-- Main Content -->
    <main class="content">
      <!-- Toast Banner -->
      <div v-if="toastMsg" class="toast">{{ toastMsg }}</div>

      <!-- TAB 1: MCP SERVERS -->
      <section v-if="activeTab === 'servers'" class="tab-pane">
        <header class="pane-header">
          <div>
            <h2>MCP Servers & Built-in Core</h2>
            <p class="subtitle">
              宿主机沙箱外常驻托管 · 支持按服务一键注入本地代理与一键同步 Antigravity / Cursor / Claude 配置
            </p>
          </div>
          <div class="header-actions">
            <button @click="openImportModal">📥 一键导入现有配置</button>
            <button class="btn-primary" @click="openAddServerModal()">+ 添加 MCP 服务</button>
          </div>
        </header>

        <!-- Built-in Native Modules -->
        <div class="section-label">内置零配置原生基座 (In-Process Rust Native · &lt;1ms)</div>
        <div class="builtin-grid">
          <div v-for="b in builtinServers" :key="b.name" class="card builtin-card">
            <div class="card-top">
              <div class="srv-title">
                <span :class="['dot', `dot-${b.state}`]"></span>
                <strong>{{ b.name }}</strong>
                <span class="badge badge-connected">{{ b.toolCount }} tools</span>
              </div>
              <label class="switch">
                <input
                  type="checkbox"
                  :checked="b.enabled"
                  @change="handleToggleServer(b, ($event.target as HTMLInputElement).checked)"
                />
                <span class="slider"></span>
              </label>
            </div>
            <p class="card-desc">{{ b.summaryTarget }}</p>
            <div class="card-actions">
              <button @click="openPlayground(b)" :disabled="!b.enabled">🧪 调试工具</button>
            </div>
          </div>
        </div>

        <!-- External MCP Servers -->
        <div class="section-label" style="margin-top: 20px">
          外部挂载 MCP 服务 ({{ externalServers.length }})
        </div>

        <div v-if="externalServers.length === 0" class="empty-box">
          <p>暂未挂载外部 MCP 服务。</p>
          <p class="muted" style="margin: 6px 0 14px">
            点击上方「一键导入现有配置」可直接把本机 Antigravity (~/.gemini/config/mcp_config.json)、Cursor 或旧版 Local MCP Hub 的服务全部接管过来。
          </p>
          <button class="btn-primary" @click="openImportModal">📥 立即扫描本机 MCP 配置</button>
        </div>

        <div v-else class="server-list">
          <div v-for="srv in externalServers" :key="srv.name" class="card server-row">
            <div class="server-main">
              <div class="srv-title">
                <span :class="['dot', `dot-${srv.state}`]"></span>
                <strong style="font-size: 14px">{{ srv.name }}</strong>
                <span :class="['badge', `badge-${srv.state}`]">{{ srv.state }}</span>
                <span class="tag mono">{{ srv.transport }}</span>
                <span v-if="srv.toolCount > 0" class="tag">{{ srv.toolCount }} tools</span>
                <span v-if="srv.pid" class="tag mono">PID {{ srv.pid }}</span>
                <span v-if="srv.spec?.sourceTag" class="tag muted">{{ srv.spec.sourceTag }}</span>
              </div>
              <div class="srv-target mono">{{ srv.summaryTarget }}</div>
              <div v-if="srv.lastError" class="err-banner mono">{{ srv.lastError }}</div>
              <details v-if="srv.stderrTail.length > 0" class="stderr-box">
                <summary>查看最近 stderr 输出 ({{ srv.stderrTail.length }} 行)</summary>
                <pre>{{ srv.stderrTail.join("\n") }}</pre>
              </details>
            </div>

            <div class="server-controls">
              <label class="proxy-toggle" title="为该子进程或 HTTP 连接注入本地代理 (如 10808)">
                <input
                  type="checkbox"
                  :checked="srv.useProxy"
                  @change="handleToggleProxy(srv, ($event.target as HTMLInputElement).checked)"
                />
                <span>走代理</span>
              </label>

              <button
                @click="handleConnectOrRestart(srv)"
                :disabled="!srv.enabled || busyServer === srv.name"
              >
                {{ busyServer === srv.name ? "连接中..." : srv.state === "connected" ? "🔄 重连" : "▶ 预热连接" }}
              </button>
              <button @click="openPlayground(srv)" :disabled="!srv.enabled">🧪 工具</button>
              <button @click="openAddServerModal(srv)">✏️</button>
              <button class="btn-danger" @click="handleDeleteServer(srv.name)">🗑️</button>

              <label class="switch" style="margin-left: 4px">
                <input
                  type="checkbox"
                  :checked="srv.enabled"
                  @change="handleToggleServer(srv, ($event.target as HTMLInputElement).checked)"
                />
                <span class="slider"></span>
              </label>
            </div>
          </div>
        </div>
      </section>

      <!-- TAB 2: DEV SERVERS & PROCESS TREES -->
      <section v-if="activeTab === 'devservers'" class="tab-pane">
        <header class="pane-header">
          <div>
            <h2>Stateful DevServers & Process Trees</h2>
            <p class="subtitle">
              跨对话常驻托管 Vite / Webpack / 后端服务 · 绑定 Win32 Job Object 停止时整棵孙子进程树零残留清端口
            </p>
          </div>
        </header>

        <div class="card form-bar">
          <div style="flex: 2">
            <label class="field-label">项目目录 (projectDir)</label>
            <input v-model="devForm.projectDir" placeholder="D:/workspace/my-vue-app" />
          </div>
          <div style="flex: 1">
            <label class="field-label">package.json 脚本或命令</label>
            <input v-model="devForm.script" placeholder="dev" />
          </div>
          <div style="width: 150px">
            <label class="field-label">自定义 ID (可选)</label>
            <input v-model="devForm.customId" placeholder="my-app:dev" />
          </div>
          <div style="align-self: flex-end">
            <button class="btn-primary" @click="handleStartDevServer">▶ 启动驻留服务</button>
          </div>
        </div>

        <div v-if="(snapshot?.devServers.length ?? 0) === 0" class="empty-box" style="margin-top: 16px">
          当前没有正在托管的开发服。Gemini 调用 <code>core-devserver / dev_start</code> 或在上方手动启动后会在此实时显示。
        </div>

        <div v-else class="server-list" style="margin-top: 16px">
          <div v-for="ds in snapshot?.devServers" :key="ds.id" class="card">
            <div class="card-top">
              <div class="srv-title">
                <span :class="['dot', ds.running ? 'dot-connected' : 'dot-error']"></span>
                <strong>{{ ds.id }}</strong>
                <span class="tag mono">{{ ds.commandLabel }}</span>
                <span v-if="ds.pid" class="tag mono">PID {{ ds.pid }}</span>
                <span v-if="ds.detectedUrl" class="badge badge-connected mono">{{ ds.detectedUrl }}</span>
                <span v-if="ds.errorCount > 0" class="badge badge-error">{{ ds.errorCount }} errors</span>
              </div>
              <div class="header-actions">
                <button @click="inspectDevLogs(ds)">📜 查看实时日志</button>
                <button class="btn-danger" @click="handleStopDevServer(ds)">⏹ 强杀进程树</button>
              </div>
            </div>
            <div class="srv-target mono">{{ ds.projectDir }}</div>
          </div>
        </div>

        <div v-if="activeLogServerId" class="card log-viewer" style="margin-top: 16px">
          <div class="card-top" style="margin-bottom: 8px">
            <strong>实时日志流: {{ activeLogServerId }}</strong>
            <label class="proxy-toggle">
              <input
                type="checkbox"
                v-model="devOnlyErrors"
                @change="
                  sidecarApi
                    .getDevServerLogs(activeLogServerId!, devOnlyErrors)
                    .then((r) => (devLogLines = r))
                "
              />
              <span>仅看报错 (onlyErrors)</span>
            </label>
          </div>
          <pre class="terminal-pre">{{ devLogLines.join("\n") || "(暂无输出)" }}</pre>
        </div>
      </section>

      <!-- TAB 3: LIVE CALL INSPECTOR -->
      <section v-if="activeTab === 'inspector'" class="tab-pane">
        <header class="pane-header">
          <div>
            <h2>Live Call Inspector</h2>
            <p class="subtitle">
              实时观测 Gemini 沙箱 IPC 与面板测试的每一次工具调用、耗时、参数与大文件/图片自动落盘路径
            </p>
          </div>
          <button @click="handleClearLogs">🧹 清空记录</button>
        </header>

        <div v-if="(snapshot?.callLogs.length ?? 0) === 0" class="empty-box">
          暂无调用记录。当 Gemini 通过 <code>gsc.ps1</code> 调用任何工具或在「调试工具」中测试时将实时滚屏展示。
        </div>

        <div v-else class="server-list">
          <div v-for="log in (snapshot?.callLogs as CallLogEntry[])" :key="log.id" class="card log-item">
            <div class="card-top">
              <div class="srv-title">
                <span :class="['badge', log.ok ? 'badge-connected' : 'badge-error']">
                  {{ log.ok ? "OK" : "ERR" }}
                </span>
                <strong class="mono">{{ log.server }} → {{ log.tool }}</strong>
                <span class="tag mono">{{ log.durationMs }} ms</span>
                <span class="tag muted">{{ log.source }}</span>
              </div>
              <span class="muted mono" style="font-size: 11.5px">{{ formatTime(log.timestamp) }}</span>
            </div>
            <div class="mono log-args">Args: {{ log.argsPreview }}</div>
            <pre class="log-resp">{{ log.responsePreview }}</pre>
            <div v-if="log.spilledFiles.length > 0" class="spill-notice mono">
              📎 已自动落盘附件: {{ log.spilledFiles.join(", ") }}
            </div>
          </div>
        </div>
      </section>

      <!-- TAB 4: PROXY, TOOLCHAINS & GEMINI BRIDGE -->
      <section v-if="activeTab === 'bridge' && settingsDraft" class="tab-pane">
        <header class="pane-header">
          <div>
            <h2>Gemini Sandbox Bridge, Proxy & Toolchains</h2>
            <p class="subtitle">
              自动向 <code>~/.gemini/users/*</code> 注入零弹窗桥接脚本 · 智能本地代理分流 · 宿主机工具链自动绑定
            </p>
          </div>
          <button class="btn-primary" @click="handleSaveSettings">💾 保存全部设置</button>
        </header>

        <!-- Gemini Sandbox Bridge Card -->
        <div class="card" style="margin-bottom: 16px">
          <div class="card-top">
            <div>
              <strong>1. Gemini App 沙箱桥接与免维护动态 Skill</strong>
              <p class="card-desc">
                只需复制一次初始化指令发给 Gemini，后续在 GUI 中增删任何 MCP 服务都无需再改 Skill。
              </p>
            </div>
            <div class="header-actions">
              <button @click="handleInjectBridge">🔄 重新注入 gsc.ps1</button>
              <button class="btn-primary" @click="handleCopySkillPrompt">
                📋 一键复制 Gemini Skill 初始化指令
              </button>
            </div>
          </div>

          <div class="bridge-list">
            <div v-for="b in snapshot?.bridges" :key="b.userId" class="bridge-row mono">
              <span :class="['badge', b.installed ? 'badge-connected' : 'badge-idle']">
                {{ b.installed ? "已就绪" : "待注入" }}
              </span>
              <strong>{{ b.userId }}</strong>
              <span class="muted">{{ b.scriptPath }}</span>
            </div>
            <div v-if="(snapshot?.bridges.length ?? 0) === 0" class="muted">
              未检测到 ~/.gemini/users/* 目录（首次打开 Gemini Desktop 本地任务后会自动生成）。
            </div>
          </div>
        </div>

        <!-- Proxy Engine Card -->
        <div class="card" style="margin-bottom: 16px">
          <div class="card-top" style="margin-bottom: 12px">
            <div>
              <strong>2. 智能本地代理分流引擎 (SOCKS5h / HTTP 自动协商)</strong>
              <p class="card-desc">
                供内置 <code>core-net</code> 下载器以及勾选了「走代理」的外部 MCP 服务（如 GitHub / 海外 API）使用。
              </p>
            </div>
            <label class="switch">
              <input type="checkbox" v-model="settingsDraft.proxy.enabled" />
              <span class="slider"></span>
            </label>
          </div>

          <div class="grid-3">
            <div>
              <label class="field-label">代理 Host</label>
              <input v-model="settingsDraft.proxy.host" />
            </div>
            <div>
              <label class="field-label">本地代理端口 (如 10808 / 7890)</label>
              <input type="number" v-model.number="settingsDraft.proxy.port" />
            </div>
            <div>
              <label class="field-label">协议协商策略</label>
              <select v-model="settingsDraft.proxy.scheme">
                <option value="auto">auto (优先 SOCKS5h 失败回退 HTTP)</option>
                <option value="socks5h">socks5h</option>
                <option value="http">http</option>
              </select>
            </div>
          </div>

          <div style="margin-top: 10px">
            <label class="field-label">直连免代理域名白名单 (逗号分隔，支持 *.domain.com 与 192.168.*)</label>
            <input v-model="bypassDomainsText" class="mono" />
          </div>

          <div class="grid-3" style="margin-top: 10px">
            <div>
              <label class="field-label">大输出自动落盘阈值 (字符数)</label>
              <input type="number" v-model.number="settingsDraft.spillThresholdChars" />
            </div>
            <label class="proxy-toggle" style="align-self: flex-end; padding-bottom: 8px">
              <input type="checkbox" v-model="settingsDraft.minimizeToTray" />
              <span>点关闭按钮时最小化常驻系统托盘</span>
            </label>
            <label class="proxy-toggle" style="align-self: flex-end; padding-bottom: 8px">
              <input type="checkbox" v-model="settingsDraft.autoInjectBridge" />
              <span>启动时自动检查并注入沙箱桥接脚本</span>
            </label>
          </div>
        </div>

        <!-- Discovered Host Toolchains Card -->
        <div class="card">
          <div class="card-top" style="margin-bottom: 10px">
            <div>
              <strong>3. 宿主机工具链自动探测 (解决 GUI 启动丢失 fnm / nvm / uv / cargo PATH)</strong>
            </div>
            <button @click="handleRescanToolchains">🔍 重新扫描本机环境</button>
          </div>
          <div class="toolchain-grid mono">
            <div><span class="muted">node:</span> {{ snapshot?.discoveredToolchains.nodePath || "未检测到" }}</div>
            <div><span class="muted">pnpm:</span> {{ snapshot?.discoveredToolchains.pnpmPath || "未检测到" }}</div>
            <div><span class="muted">npx:</span> {{ snapshot?.discoveredToolchains.npxPath || "未检测到" }}</div>
            <div><span class="muted">git:</span> {{ snapshot?.discoveredToolchains.gitPath || "未检测到" }}</div>
            <div><span class="muted">cargo:</span> {{ snapshot?.discoveredToolchains.cargoPath || "未检测到" }}</div>
            <div><span class="muted">uvx:</span> {{ snapshot?.discoveredToolchains.uvxPath || "未检测到" }}</div>
          </div>
        </div>
      </section>
    </main>

    <!-- MODAL 1: IMPORT EXISTING MCP CONFIGS -->
    <div v-if="showImportModal" class="modal-backdrop" @click.self="showImportModal = false">
      <div class="modal">
        <div class="card-top" style="margin-bottom: 12px">
          <h3>导入本机现有 MCP 配置</h3>
          <button @click="showImportModal = false">✕</button>
        </div>

        <div class="import-list">
          <div v-for="src in importCandidates" :key="src.sourceName" class="card" style="margin-bottom: 10px">
            <div class="card-top">
              <strong>{{ src.sourceName }}</strong>
              <span :class="['badge', src.found ? 'badge-connected' : 'badge-disabled']">
                {{ src.found ? `发现 ${src.servers.length} 个服务` : "未找到文件" }}
              </span>
            </div>
            <div class="muted mono" style="font-size: 11.5px; margin: 4px 0 8px">{{ src.configPath }}</div>
            <div v-if="src.servers.length > 0" class="import-checks">
              <label
                v-for="srv in src.servers"
                :key="srv.name"
                class="proxy-toggle"
                style="margin-right: 14px"
              >
                <input
                  type="checkbox"
                  v-model="selectedImportKeys[`${src.sourceName}::${srv.name}`]"
                />
                <span class="mono">{{ srv.name }} ({{ srv.transport }})</span>
              </label>
            </div>
          </div>
        </div>

        <div class="card-top" style="margin-top: 12px">
          <label class="proxy-toggle">
            <input type="checkbox" v-model="importOverwrite" />
            <span>覆盖同名已存在服务</span>
          </label>
          <div class="header-actions">
            <button @click="showImportModal = false">取消</button>
            <button class="btn-primary" @click="confirmImport">确认导入勾选服务</button>
          </div>
        </div>
      </div>
    </div>

    <!-- MODAL 2: ADD / EDIT MCP SERVER -->
    <div v-if="showServerModal" class="modal-backdrop" @click.self="showServerModal = false">
      <div class="modal">
        <div class="card-top" style="margin-bottom: 12px">
          <h3>配置外部 MCP 服务</h3>
          <button @click="showServerModal = false">✕</button>
        </div>

        <div class="grid-2">
          <div>
            <label class="field-label">服务唯一名称 (Name)</label>
            <input v-model="editingServer.name" placeholder="github-mcp" />
          </div>
          <div>
            <label class="field-label">传输协议 (Transport)</label>
            <select v-model="editingServer.transport">
              <option value="stdio">stdio (本地进程 node / npx / uvx)</option>
              <option value="streamable-http">streamable-http (远程 HTTP / SSE)</option>
            </select>
          </div>
        </div>

        <template v-if="editingServer.transport === 'stdio'">
          <div class="grid-2" style="margin-top: 10px">
            <div>
              <label class="field-label">启动命令 (Command)</label>
              <input v-model="editingServer.command" placeholder="npx / node / uvx" class="mono" />
            </div>
            <div>
              <label class="field-label">工作目录 (CWD，可选)</label>
              <input v-model="editingServer.cwd" placeholder="D:/workspace" class="mono" />
            </div>
          </div>
          <div style="margin-top: 10px">
            <label class="field-label">启动参数 (空格分隔)</label>
            <input v-model="editingServer.argsText" class="mono" />
          </div>
          <div style="margin-top: 10px">
            <label class="field-label">环境变量 (每行 KEY=VALUE，可选)</label>
            <textarea v-model="editingServer.envText" rows="3" placeholder="API_KEY=xxx"></textarea>
          </div>
        </template>

        <template v-else>
          <div style="margin-top: 10px">
            <label class="field-label">远程 MCP Endpoint URL</label>
            <input v-model="editingServer.url" placeholder="https://example.com/mcp" class="mono" />
          </div>
          <div style="margin-top: 10px">
            <label class="field-label">自定义请求头 (每行 Header=Value，可选)</label>
            <textarea v-model="editingServer.headersText" rows="3" placeholder="Authorization=Bearer xxx"></textarea>
          </div>
        </template>

        <div class="card-top" style="margin-top: 14px">
          <label class="proxy-toggle">
            <input type="checkbox" v-model="editingServer.useProxy" />
            <span>自动为该服务注入本机代理 (HTTP_PROXY / HTTPS_PROXY)</span>
          </label>
          <div class="header-actions">
            <button @click="showServerModal = false">取消</button>
            <button class="btn-primary" @click="handleSaveServer">保存服务</button>
          </div>
        </div>
      </div>
    </div>

    <!-- MODAL 3: TOOL PLAYGROUND -->
    <div v-if="showPlayground && pgServer" class="modal-backdrop" @click.self="showPlayground = false">
      <div class="modal modal-wide">
        <div class="card-top" style="margin-bottom: 12px">
          <h3>🧪 Tool Playground — {{ pgServer.name }} ({{ pgServer.tools.length }} tools)</h3>
          <button @click="showPlayground = false">✕</button>
        </div>

        <div class="pg-layout">
          <div class="pg-tool-list">
            <button
              v-for="t in pgServer.tools"
              :key="t.name"
              :class="['pg-tool-btn', { active: pgSelectedTool?.name === t.name }]"
              @click="selectPlaygroundTool(t)"
            >
              <strong class="mono">{{ t.name }}</strong>
              <span class="pg-tool-desc">{{ t.description }}</span>
            </button>
          </div>

          <div v-if="pgSelectedTool" class="pg-editor">
            <div class="muted" style="margin-bottom: 8px">{{ pgSelectedTool.description }}</div>
            <label class="field-label">Arguments (JSON)</label>
            <textarea v-model="pgArgsText" rows="7"></textarea>
            <div style="margin: 10px 0">
              <button class="btn-primary" :disabled="pgRunning" @click="runPlaygroundTool">
                {{ pgRunning ? "执行中..." : "▶ 执行调用" }}
              </button>
            </div>
            <label class="field-label">Response Preview</label>
            <pre class="terminal-pre" style="max-height: 210px">{{ pgOutput || "(点击执行查看返回结果)" }}</pre>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.layout {
  display: flex;
  height: 100vh;
  width: 100vw;
}

.sidebar {
  width: 235px;
  background: var(--bg-panel);
  border-right: 1px solid var(--border-subtle);
  display: flex;
  flex-direction: column;
  padding: 16px 12px;
  flex-shrink: 0;
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 4px 8px 18px;
  border-bottom: 1px solid var(--border-subtle);
}

.brand-icon {
  width: 32px;
  height: 32px;
  border-radius: 8px;
  background: linear-gradient(135deg, #4f46e5, #0ea5e9);
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 17px;
  font-weight: bold;
  color: #fff;
}

.brand-title {
  font-weight: 700;
  font-size: 14.5px;
}

.brand-sub {
  font-size: 11px;
  color: var(--text-muted);
}

.nav {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin-top: 14px;
  flex: 1;
}

.nav-item {
  width: 100%;
  justify-content: space-between;
  background: transparent;
  border-color: transparent;
  padding: 9px 10px;
  color: var(--text-secondary);
  font-size: 13px;
}

.nav-item.active {
  background: rgba(99, 102, 241, 0.16);
  color: #fff;
  border-color: rgba(99, 102, 241, 0.35);
}

.nav-pill {
  background: #1e293b;
  padding: 1px 7px;
  border-radius: 99px;
  font-size: 11px;
  color: var(--text-secondary);
}

.sidebar-footer {
  border-top: 1px solid var(--border-subtle);
  padding-top: 12px;
  font-size: 12px;
}

.status-row {
  display: flex;
  align-items: center;
  gap: 7px;
}

.content {
  flex: 1;
  overflow-y: auto;
  padding: 22px 26px;
  position: relative;
}

.toast {
  position: fixed;
  top: 16px;
  right: 24px;
  background: #312e81;
  border: 1px solid #6366f1;
  color: #fff;
  padding: 8px 14px;
  border-radius: 8px;
  z-index: 100;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
}

.pane-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  margin-bottom: 18px;
  gap: 16px;
}

.pane-header h2 {
  font-size: 18px;
  font-weight: 700;
}

.subtitle {
  color: var(--text-secondary);
  font-size: 12.5px;
  margin-top: 3px;
}

.header-actions {
  display: flex;
  gap: 8px;
  flex-shrink: 0;
}

.section-label {
  font-size: 11.5px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--text-muted);
  margin-bottom: 10px;
}

.builtin-grid {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 12px;
}

.card {
  background: var(--bg-card);
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  padding: 13px 15px;
}

.card-top {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
}

.card-desc {
  color: var(--text-secondary);
  font-size: 12.5px;
  margin: 7px 0 10px;
}

.card-actions {
  display: flex;
  gap: 6px;
}

.server-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.server-row {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 16px;
}

.server-main {
  flex: 1;
  min-width: 0;
}

.srv-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.srv-target {
  color: var(--text-secondary);
  font-size: 12px;
  margin-top: 5px;
  word-break: break-all;
}

.server-controls {
  display: flex;
  align-items: center;
  gap: 7px;
  flex-shrink: 0;
}

.tag {
  background: #0f172a;
  border: 1px solid var(--border-subtle);
  padding: 1px 7px;
  border-radius: 5px;
  font-size: 11px;
}

.muted {
  color: var(--text-muted);
}

.proxy-toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--text-secondary);
  cursor: pointer;
}

.proxy-toggle input {
  width: auto;
}

.err-banner {
  margin-top: 7px;
  padding: 6px 9px;
  border-radius: 6px;
  background: rgba(239, 68, 68, 0.12);
  color: #fca5a5;
  font-size: 11.5px;
}

.stderr-box {
  margin-top: 6px;
  font-size: 11.5px;
  color: var(--text-secondary);
}

.stderr-box pre,
.terminal-pre {
  background: #090d14;
  border: 1px solid var(--border-subtle);
  border-radius: 6px;
  padding: 9px;
  font-size: 11.5px;
  max-height: 260px;
  overflow: auto;
  white-space: pre-wrap;
  word-break: break-word;
  color: #cbd5e1;
}

.empty-box {
  background: rgba(22, 31, 48, 0.55);
  border: 1px dashed var(--border-subtle);
  border-radius: 10px;
  padding: 28px;
  text-align: center;
}

.form-bar {
  display: flex;
  gap: 10px;
  align-items: center;
}

.field-label {
  display: block;
  font-size: 11.5px;
  color: var(--text-secondary);
  margin-bottom: 4px;
}

.log-args {
  font-size: 11.5px;
  color: #93c5fd;
  margin: 6px 0;
}

.log-resp {
  background: #0b101b;
  padding: 8px;
  border-radius: 6px;
  font-size: 11.5px;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 140px;
  overflow: auto;
}

.spill-notice {
  margin-top: 6px;
  font-size: 11.5px;
  color: #34d399;
}

.bridge-list {
  display: flex;
  flex-direction: column;
  gap: 7px;
  margin-top: 8px;
}

.bridge-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 10px;
  background: #0d1320;
  border-radius: 6px;
  font-size: 12px;
}

.grid-3 {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 10px;
}

.grid-2 {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 10px;
}

.toolchain-grid {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 7px 16px;
  font-size: 12px;
}

.modal-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(3, 7, 18, 0.72);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 50;
}

.modal {
  width: 660px;
  max-width: 92vw;
  max-height: 86vh;
  overflow-y: auto;
  background: var(--bg-panel);
  border: 1px solid #2e3c54;
  border-radius: 12px;
  padding: 18px 20px;
  box-shadow: 0 20px 50px rgba(0, 0, 0, 0.6);
}

.modal-wide {
  width: 880px;
}

.import-checks {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pg-layout {
  display: grid;
  grid-template-columns: 260px 1fr;
  gap: 14px;
}

.pg-tool-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 440px;
  overflow-y: auto;
}

.pg-tool-btn {
  flex-direction: column;
  align-items: flex-start;
  text-align: left;
  padding: 8px 10px;
}

.pg-tool-btn.active {
  border-color: var(--accent);
  background: rgba(99, 102, 241, 0.16);
}

.pg-tool-desc {
  font-size: 11px;
  color: var(--text-secondary);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
</style>
