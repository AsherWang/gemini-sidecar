<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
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
type ThemeMode = "light" | "dark";

const activeTab = ref<TabId>("servers");
const themeMode = ref<ThemeMode>(
  (localStorage.getItem("gsc-theme") as ThemeMode) || "light"
);
const toastMsg = ref<string | null>(null);
const busyServer = ref<string | null>(null);

const snapshot = ref<DashboardSnapshot | null>(null);

function applyTheme(mode: ThemeMode) {
  document.documentElement.setAttribute("data-theme", mode);
  localStorage.setItem("gsc-theme", mode);
}

watch(themeMode, (val) => applyTheme(val), { immediate: true });

function toggleTheme() {
  themeMode.value = themeMode.value === "light" ? "dark" : "light";
}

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
const isEditingExisting = ref(false);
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

// DevServer log drawer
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
  applyTheme(themeMode.value);
  await refreshSnapshot(true);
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

function stateLabel(state: ServerRuntimeStatus["state"]): string {
  switch (state) {
    case "connected":
      return "已就绪";
    case "idle":
      return "按需待命";
    case "error":
      return "异常";
    default:
      return "已停用";
  }
}

function coreHueClass(name: string): string {
  if (name === "core-git") return "hue-coral";
  if (name === "core-devserver") return "hue-emerald";
  return "hue-blue";
}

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
    showToast(`${srv.name} 本地代理分流已${useProxy ? "启用" : "关闭"}`);
  } catch (e) {
    showToast(`代理切换失败: ${String(e)}`);
  }
}

async function handleConnectOrRestart(srv: ServerRuntimeStatus) {
  busyServer.value = srv.name;
  try {
    const updated = await sidecarApi.connectOrRestartServer(srv.name);
    await refreshSnapshot(false);
    showToast(`${updated.name} 已连接 (${updated.toolCount} tools)`);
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
    isEditingExisting.value = true;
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
    isEditingExisting.value = false;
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
        const isObsolete =
          src.sourceName.includes("Legacy") &&
          (srv.name === "asset-inspector" || srv.name === "tuwan-deploy");
        nextSel[`${src.sourceName}::${srv.name}`] = !isObsolete;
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
    showToast(`已导入 ${chosen.length} 个 MCP 服务`);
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
  const props =
    (tool.inputSchema?.properties as Record<string, { type?: string }> | undefined) ?? {};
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
  pgOutput.value = "Executing...";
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

async function handleStopAllDevServers() {
  const list = snapshot.value?.devServers ?? [];
  if (list.length === 0) return;
  try {
    for (const ds of list) {
      await sidecarApi.stopDevServer(ds.id);
    }
    activeLogServerId.value = null;
    devLogLines.value = [];
    await refreshSnapshot(false);
    showToast(`已清理全部 ${list.length} 个驻留服务进程树`);
  } catch (e) {
    showToast(`批量停止失败: ${String(e)}`);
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
    showToast("设置已保存并写入备份快照");
  } catch (e) {
    showToast(`保存配置失败: ${String(e)}`);
  }
}

async function handleRescanToolchains() {
  try {
    const found = await sidecarApi.rescanToolchains();
    if (snapshot.value) snapshot.value.discoveredToolchains = found;
    showToast("已刷新宿主机工具链路径");
  } catch (e) {
    showToast(`扫描失败: ${String(e)}`);
  }
}

async function handleInjectBridge() {
  try {
    const res = await sidecarApi.injectSandboxBridges();
    if (snapshot.value) snapshot.value.bridges = res;
    showToast(`已向 ${res.length} 个 Gemini 沙箱环境更新 gsc.ps1`);
  } catch (e) {
    showToast(`注入失败: ${String(e)}`);
  }
}

async function handleCopySkillPrompt() {
  try {
    const prompt = await sidecarApi.getSkillBootstrapPrompt();
    await navigator.clipboard.writeText(prompt);
    showToast("已复制 Skill 初始化指令至剪贴板");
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
  <div class="m3-shell">
    <!-- M3 Standard Navigation Drawer -->
    <aside class="m3-drawer">
      <div class="drawer-top">
        <div class="drawer-brand">
          <div class="spark-logo" aria-hidden="true">
            <img src="/icon.svg" alt="" width="36" height="36" class="spark-logo-img" />
          </div>
          <div class="brand-copy">
            <div class="brand-name">Gemini Sidecar</div>
            <div class="brand-meta">Windows Companion</div>
          </div>
        </div>

        <!-- Daylight / Ocean Dark Theme Switcher -->
        <button
          class="btn-icon theme-btn"
          :title="themeMode === 'light' ? '切换至海洋深蓝主题' : '切换至 Gemini 明亮主题'"
          @click="toggleTheme"
        >
          <svg
            v-if="themeMode === 'light'"
            width="18"
            height="18"
            viewBox="0 0 24 24"
            fill="currentColor"
          >
            <path
              d="M12 3a9 9 0 109 9c0-.46-.04-.92-.1-1.36a5.389 5.389 0 01-4.4 2.26 5.403 5.403 0 01-3.14-9.8c-.44-.06-.9-.1-1.36-.1z"
            />
          </svg>
          <svg v-else width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
            <path
              d="M6.76 4.84l-1.8-1.79-1.41 1.41 1.79 1.79 1.42-1.41zM4 10.5H1v2h3v-2zm9-9.95h-2V3.5h2V.55zm7.45 3.91l-1.41-1.41-1.79 1.79 1.41 1.41 1.79-1.79zm-3.21 13.7l1.79 1.8 1.41-1.41-1.8-1.79-1.4 1.4zM20 10.5v2h3v-2h-3zm-8-5c-3.31 0-6 2.69-6 6s2.69 6 6 6 6-2.69 6-6-2.69-6-6-6zm-1 16.95h2V19.5h-2v2.95zm-7.45-3.91l1.41 1.41 1.79-1.8-1.41-1.41-1.79 1.8z"
            />
          </svg>
        </button>
      </div>

      <div class="drawer-section-title">CONSOLE</div>

      <nav class="drawer-nav">
        <button
          :class="['drawer-item', { active: activeTab === 'servers' }]"
          @click="activeTab = 'servers'"
        >
          <span class="item-lead">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M20.5 11H19V7c0-1.1-.9-2-2-2h-4V3.5C13 2.12 11.88 1 10.5 1S8 2.12 8 3.5V5H4c-1.1 0-1.99.9-1.99 2v3.8H3.5c1.49 0 2.7 1.21 2.7 2.7s-1.21 2.7-2.7 2.7H2V20c0 1.1.9 2 2 2h3.8v-1.5c0-1.49 1.21-2.7 2.7-2.7 1.49 0 2.7 1.21 2.7 2.7V22H17c1.1 0 2-.9 2-2v-4h1.5c1.38 0 2.5-1.12 2.5-2.5S21.88 11 20.5 11z"
              />
            </svg>
            <span>MCP Servers</span>
          </span>
          <span class="drawer-badge">{{ connectedCount }}</span>
        </button>

        <button
          :class="['drawer-item', { active: activeTab === 'devservers' }]"
          @click="activeTab = 'devservers'"
        >
          <span class="item-lead">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M20 4H4c-1.11 0-2 .9-2 2v12c0 1.1.89 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2zm0 14H4V8h16v10zm-10-1h6v-2h-6v2zm-3.5-3.5L9.09 11 6.5 8.41 5.09 9.82 7.67 12.4 5.09 15l1.41 1.41 2.59-2.59z"
              />
            </svg>
            <span>DevServers</span>
          </span>
          <span v-if="runningDevCount > 0" class="drawer-badge active-pill">
            {{ runningDevCount }}
          </span>
        </button>

        <button
          :class="['drawer-item', { active: activeTab === 'inspector' }]"
          @click="activeTab = 'inspector'"
        >
          <span class="item-lead">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M3.5 18.49l6-6.01 4 4L22 6.92l-1.41-1.41-7.09 7.97-4-4L2 16.99z"
              />
            </svg>
            <span>Live Inspector</span>
          </span>
          <span v-if="(snapshot?.callLogs.length ?? 0) > 0" class="drawer-badge">
            {{ snapshot?.callLogs.length }}
          </span>
        </button>

        <button
          :class="['drawer-item', { active: activeTab === 'bridge' }]"
          @click="activeTab = 'bridge'"
        >
          <span class="item-lead">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M17 7h-4v2h4c1.65 0 3 1.35 3 3s-1.35 3-3 3h-4v2h4c2.76 0 5-2.24 5-5s-2.24-5-5-5zm-6 8H7c-1.65 0-3-1.35-3-3s1.35-3 3-3h4V7H7c-2.76 0-5 2.24-5 5s2.24 5 5 5h4v-2zm-3-4h8v2H8z"
              />
            </svg>
            <span>Proxy & Bridge</span>
          </span>
          <span class="drawer-badge">{{ bridgeInstalledCount }}</span>
        </button>
      </nav>

      <div class="drawer-status-card">
        <div class="status-card-row">
          <span
            :class="[
              'status-dot',
              snapshot?.settings.proxy.enabled ? 'dot-connected' : 'dot-disabled',
            ]"
          ></span>
          <span class="status-card-title">
            Proxy
            {{
              snapshot?.settings.proxy.enabled
                ? `${snapshot.settings.proxy.host}:${snapshot.settings.proxy.port}`
                : "Off"
            }}
          </span>
        </div>
        <div class="status-card-sub">Win32 Job Guard · Zero-Tunnel</div>
      </div>
    </aside>

    <!-- Google Gemini Style Inset Workspace Canvas with Aurora Ambient Wash -->
    <main class="m3-workspace">
      <div class="workspace-scroll">
        <!-- TAB 1: MCP SERVERS -->
        <section v-if="activeTab === 'servers'" class="pane">
          <header class="top-app-bar">
            <div>
              <h1 class="gradient-heading">MCP Servers</h1>
              <p class="supporting-text">
                宿主机沙箱外常驻连接池，支持按服务分流代理及一键同步 Antigravity / Cursor / Claude 配置
              </p>
            </div>
            <div class="bar-actions">
              <button class="btn-tonal" @click="openImportModal">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M19 9h-4V3H9v6H5l7 7 7-7zM5 18v2h14v-2H5z" />
                </svg>
                <span>导入现有配置</span>
              </button>
              <button class="btn-filled" @click="openAddServerModal()">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2z" />
                </svg>
                <span>添加服务</span>
              </button>
            </div>
          </header>

          <!-- Built-in Native Modules with Multi-Hue Icon Squircles -->
          <div class="group-header">
            <span class="group-title">Built-in Core</span>
            <span class="group-caption">进程内 Rust 原生引擎 (&lt;1ms 零进程开销)</span>
          </div>

          <div class="core-grid">
            <div
              v-for="b in builtinServers"
              :key="b.name"
              :class="['m3-card', 'core-card', { muted: !b.enabled }]"
            >
              <div class="card-header">
                <div class="title-cluster">
                  <div :class="['icon-squircle', coreHueClass(b.name)]">
                    <!-- Git icon -->
                    <svg
                      v-if="b.name === 'core-git'"
                      width="18"
                      height="18"
                      viewBox="0 0 24 24"
                      fill="currentColor"
                    >
                      <path
                        d="M17 12c-1.1 0-2 .9-2 2 0 .74.4 1.38 1 1.72V17c0 1.1-.9 2-2 2h-4v-4.28c.6-.35 1-.98 1-1.72 0-1.1-.9-2-2-2V7.72c.6-.35 1-.98 1-1.72 0-1.1-.9-2-2-2s-2 .9-2 2c0 .74.4 1.38 1 1.72v8.56c-.6.35-1 .98-1 1.72 0 1.1.9 2 2 2s2-.9 2-2c0-.38-.11-.73-.29-1.03L10 21h4c2.21 0 4-1.79 4-4v-1.28c.6-.35 1-.98 1-1.72 0-1.1-.9-2-2-2z"
                      />
                    </svg>
                    <!-- DevServer terminal icon -->
                    <svg
                      v-else-if="b.name === 'core-devserver'"
                      width="18"
                      height="18"
                      viewBox="0 0 24 24"
                      fill="currentColor"
                    >
                      <path
                        d="M20 4H4a2 2 0 00-2 2v12a2 2 0 002 2h16a2 2 0 002-2V6a2 2 0 00-2-2zm0 14H4V8h16v10zm-10-1h6v-2h-6v2zm-3.5-3.5L9.09 11 6.5 8.41 5.09 9.82 7.67 12.4 5.09 15l1.41 1.41 2.59-2.59z"
                      />
                    </svg>
                    <!-- Network / Proxy cloud icon -->
                    <svg v-else width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                      <path
                        d="M19.35 10.04A7.49 7.49 0 0012 4C9.11 4 6.6 5.64 5.35 8.04A5.994 5.994 0 000 14c0 3.31 2.69 6 6 6h13c2.76 0 5-2.24 5-5 0-2.64-2.05-4.78-4.65-4.96zM17 13l-5 5-5-5h3V9h4v4h3z"
                      />
                    </svg>
                  </div>
                  <div>
                    <div class="card-title">{{ b.name }}</div>
                    <span class="mini-status">
                      <span :class="['status-dot', `dot-${b.state}`]"></span>
                      {{ b.toolCount }} tools
                    </span>
                  </div>
                </div>

                <label class="m3-switch">
                  <input
                    type="checkbox"
                    :checked="b.enabled"
                    @change="handleToggleServer(b, ($event.target as HTMLInputElement).checked)"
                  />
                  <span class="m3-switch-track"></span>
                  <span class="m3-switch-thumb"></span>
                </label>
              </div>

              <p class="card-body-text">{{ b.summaryTarget }}</p>

              <div class="card-footer">
                <span class="chip chip-blue">Rust Native</span>
                <button
                  class="btn-text-compact"
                  :disabled="!b.enabled"
                  @click="openPlayground(b)"
                >
                  <span>调试工具</span>
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path d="M10 6L8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z" />
                  </svg>
                </button>
              </div>
            </div>
          </div>

          <!-- External MCP Servers -->
          <div class="group-header" style="margin-top: 28px">
            <span class="group-title">External Servers</span>
            <span class="group-caption">已挂载 {{ externalServers.length }} 项外部服务</span>
          </div>

          <div v-if="externalServers.length === 0" class="m3-empty">
            <div class="icon-squircle hue-violet" style="width: 52px; height: 52px; margin-bottom: 14px">
              <svg width="26" height="26" viewBox="0 0 24 24" fill="currentColor">
                <path
                  d="M20.5 11H19V7c0-1.1-.9-2-2-2h-4V3.5C13 2.12 11.88 1 10.5 1S8 2.12 8 3.5V5H4c-1.1 0-1.99.9-1.99 2v3.8H3.5c1.49 0 2.7 1.21 2.7 2.7s-1.21 2.7-2.7 2.7H2V20c0 1.1.9 2 2 2h3.8v-1.5c0-1.49 1.21-2.7 2.7-2.7 1.49 0 2.7 1.21 2.7 2.7V22H17c1.1 0 2-.9 2-2v-4h1.5c1.38 0 2.5-1.12 2.5-2.5S21.88 11 20.5 11z"
                />
              </svg>
            </div>
            <div class="empty-title">尚未添加外部 MCP 服务</div>
            <p class="empty-desc">
              支持一键扫描并导入本机 Antigravity (<code>~/.gemini/config/mcp_config.json</code>)、Cursor 或 Claude Desktop 的现有配置。
            </p>
            <button class="btn-filled" @click="openImportModal">扫描并导入本机配置</button>
          </div>

          <div v-else class="stack-list">
            <div
              v-for="srv in externalServers"
              :key="srv.name"
              :class="['m3-card', 'server-item', { muted: !srv.enabled }]"
            >
              <div class="server-lead">
                <div
                  :class="[
                    'icon-squircle',
                    srv.transport === 'streamable-http' ? 'hue-cyan' : 'hue-violet',
                  ]"
                >
                  <svg
                    v-if="srv.transport === 'streamable-http'"
                    width="18"
                    height="18"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                  >
                    <path
                      d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39z"
                    />
                  </svg>
                  <svg v-else width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M9.4 16.6L4.8 12l4.6-4.6L8 6l-6 6 6 6 1.4-1.4zm5.2 0l4.6-4.6-4.6-4.6L16 6l6 6-6 6-1.4-1.4z"
                    />
                  </svg>
                </div>

                <div class="server-info">
                  <div class="title-cluster">
                    <span class="card-title">{{ srv.name }}</span>
                    <span :class="['chip', 'chip-pill', `chip-${srv.state}`]">
                      <span :class="['status-dot', `dot-${srv.state}`]"></span>
                      {{ stateLabel(srv.state) }}
                    </span>
                    <span
                      :class="[
                        'chip',
                        'mono',
                        srv.transport === 'streamable-http' ? 'chip-cyan' : 'chip-violet',
                      ]"
                    >
                      {{ srv.transport }}
                    </span>
                    <span v-if="srv.toolCount > 0" class="chip chip-blue">
                      {{ srv.toolCount }} tools
                    </span>
                    <span v-if="srv.pid" class="chip mono">PID {{ srv.pid }}</span>
                  </div>

                  <div class="target-line mono">{{ srv.summaryTarget }}</div>

                  <div v-if="srv.lastError" class="error-callout mono">
                    {{ srv.lastError }}
                  </div>

                  <details v-if="srv.stderrTail.length > 0" class="stderr-drawer">
                    <summary>查看最近 stderr 日志 ({{ srv.stderrTail.length }} 行)</summary>
                    <pre class="code-surface">{{ srv.stderrTail.join("\n") }}</pre>
                  </details>
                </div>
              </div>

              <div class="server-actions">
                <button
                  type="button"
                  :class="['filter-chip', { selected: srv.useProxy }]"
                  title="为该服务注入本地代理 (HTTP_PROXY / HTTPS_PROXY / NO_PROXY)"
                  @click="handleToggleProxy(srv, !srv.useProxy)"
                >
                  <svg
                    v-if="srv.useProxy"
                    width="15"
                    height="15"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                  >
                    <path d="M9 16.17L4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z" />
                  </svg>
                  <span>Proxy</span>
                </button>

                <button
                  :disabled="!srv.enabled || busyServer === srv.name"
                  @click="handleConnectOrRestart(srv)"
                >
                  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M17.65 6.35A7.958 7.958 0 0012 4c-4.42 0-7.99 3.58-7.99 8s3.57 8 7.99 8c3.73 0 6.84-2.55 7.73-6h-2.08A5.99 5.99 0 0112 18c-3.31 0-6-2.69-6-6s2.69-6 6-6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z"
                    />
                  </svg>
                  <span>
                    {{
                      busyServer === srv.name
                        ? "连接中"
                        : srv.state === "connected"
                        ? "重连"
                        : "连接"
                    }}
                  </span>
                </button>

                <button
                  class="btn-tonal"
                  :disabled="!srv.enabled"
                  @click="openPlayground(srv)"
                >
                  <span>工具</span>
                </button>

                <button class="btn-icon" title="编辑配置" @click="openAddServerModal(srv)">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M3 17.25V21h3.75L17.81 9.94l-3.75-3.75L3 17.25zM20.71 7.04a.996.996 0 000-1.41l-2.34-2.34a.996.996 0 00-1.41 0l-1.83 1.83 3.75 3.75 1.83-1.83z"
                    />
                  </svg>
                </button>

                <button
                  class="btn-icon danger"
                  title="移除服务"
                  @click="handleDeleteServer(srv.name)"
                >
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M6 19c0 1.1.9 2 2 2h8c1.1 0 2-.9 2-2V7H6v12zM19 4h-3.5l-1-1h-5l-1 1H5v2h14V4z"
                    />
                  </svg>
                </button>

                <label class="m3-switch" style="margin-left: 4px">
                  <input
                    type="checkbox"
                    :checked="srv.enabled"
                    @change="
                      handleToggleServer(srv, ($event.target as HTMLInputElement).checked)
                    "
                  />
                  <span class="m3-switch-track"></span>
                  <span class="m3-switch-thumb"></span>
                </label>
              </div>
            </div>
          </div>
        </section>

        <!-- TAB 2: DEV SERVERS & PROCESS TREES -->
        <section v-if="activeTab === 'devservers'" class="pane">
          <header class="top-app-bar">
            <div>
              <h1 class="gradient-heading">DevServers & Process Trees</h1>
              <p class="supporting-text">
                跨会话常驻托管开发服务器，基于 Win32 Job Object 确保停止或退出时整棵孙子进程树零残留清端口
              </p>
            </div>
            <button
              class="btn-danger"
              :disabled="(snapshot?.devServers.length ?? 0) === 0"
              @click="handleStopAllDevServers"
            >
              <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                <path d="M6 6h12v12H6z" />
              </svg>
              <span>停止全部 ({{ snapshot?.devServers.length ?? 0 }})</span>
            </button>
          </header>

          <div v-if="(snapshot?.devServers.length ?? 0) === 0" class="m3-empty">
            <div class="icon-squircle hue-emerald" style="width: 52px; height: 52px; margin-bottom: 14px">
              <svg width="26" height="26" viewBox="0 0 24 24" fill="currentColor">
                <path
                  d="M20 4H4c-1.11 0-2 .9-2 2v12c0 1.1.89 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2zm0 14H4V8h16v10z"
                />
              </svg>
            </div>
            <div class="empty-title">暂无运行中的驻留开发服</div>
            <p class="empty-desc">
              当 Gemini 在对话中调用 <code>core-devserver / dev_start</code> 拉起 Vite、Webpack 或后端服务后，将在此实时显示监听地址、实时日志并支持一键清场。
            </p>
          </div>

          <div v-else class="stack-list">
            <div v-for="ds in snapshot?.devServers" :key="ds.id" class="m3-card server-item">
              <div class="server-lead">
                <div class="icon-squircle hue-emerald">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M20 4H4a2 2 0 00-2 2v12a2 2 0 002 2h16a2 2 0 002-2V6a2 2 0 00-2-2zm0 14H4V8h16v10z"
                    />
                  </svg>
                </div>
                <div class="server-info">
                  <div class="title-cluster">
                    <span class="card-title">{{ ds.id }}</span>
                    <span class="chip mono">{{ ds.commandLabel }}</span>
                    <span v-if="ds.pid" class="chip mono">PID {{ ds.pid }}</span>
                    <span v-if="ds.detectedUrl" class="chip chip-pill chip-connected mono">
                      <span class="status-dot dot-connected"></span>
                      {{ ds.detectedUrl }}
                    </span>
                    <span v-if="ds.errorCount > 0" class="chip chip-pill chip-error">
                      {{ ds.errorCount }} errors
                    </span>
                  </div>
                  <div class="target-line mono">{{ ds.projectDir }}</div>
                </div>
              </div>

              <div class="server-actions">
                <button class="btn-tonal" @click="inspectDevLogs(ds)">
                  <span>实时日志</span>
                </button>
                <button class="btn-danger" @click="handleStopDevServer(ds)">
                  <span>终止进程树</span>
                </button>
              </div>
            </div>
          </div>

          <div v-if="activeLogServerId" class="m3-card" style="margin-top: 16px">
            <div class="card-header" style="margin-bottom: 10px">
              <span class="card-title mono">Logs · {{ activeLogServerId }}</span>
              <button
                type="button"
                :class="['filter-chip', { selected: devOnlyErrors }]"
                @click="
                  devOnlyErrors = !devOnlyErrors;
                  sidecarApi
                    .getDevServerLogs(activeLogServerId!, devOnlyErrors)
                    .then((r) => (devLogLines = r));
                "
              >
                <span>仅看错误 (onlyErrors)</span>
              </button>
            </div>
            <pre class="code-surface">{{ devLogLines.join("\n") || "(暂无输出)" }}</pre>
          </div>
        </section>

        <!-- TAB 3: LIVE CALL INSPECTOR -->
        <section v-if="activeTab === 'inspector'" class="pane">
          <header class="top-app-bar">
            <div>
              <h1 class="gradient-heading">Live Call Inspector</h1>
              <p class="supporting-text">
                实时追踪 Gemini 沙箱 IPC 与 Playground 的每次工具调用、耗时及多模态/大文本自动落盘路径
              </p>
            </div>
            <button
              :disabled="(snapshot?.callLogs.length ?? 0) === 0"
              @click="handleClearLogs"
            >
              <span>清空记录</span>
            </button>
          </header>

          <div v-if="(snapshot?.callLogs.length ?? 0) === 0" class="m3-empty">
            <div class="icon-squircle hue-blue" style="width: 52px; height: 52px; margin-bottom: 14px">
              <svg width="26" height="26" viewBox="0 0 24 24" fill="currentColor">
                <path
                  d="M3.5 18.49l6-6.01 4 4L22 6.92l-1.41-1.41-7.09 7.97-4-4L2 16.99z"
                />
              </svg>
            </div>
            <div class="empty-title">等待调用流量</div>
            <p class="empty-desc">
              Gemini 通过 <code>gsc.ps1</code> 发起的调用或在 Playground 中的调试记录将在此实时滚屏显示。
            </p>
          </div>

          <div v-else class="stack-list">
            <div
              v-for="log in (snapshot?.callLogs as CallLogEntry[])"
              :key="log.id"
              class="m3-card"
            >
              <div class="card-header">
                <div class="title-cluster">
                  <span
                    :class="[
                      'chip',
                      'chip-pill',
                      log.ok ? 'chip-connected' : 'chip-error',
                    ]"
                  >
                    {{ log.ok ? "OK" : "ERROR" }}
                  </span>
                  <span class="card-title mono">{{ log.server }} / {{ log.tool }}</span>
                  <span class="chip chip-blue mono">{{ log.durationMs }} ms</span>
                  <span class="chip chip-violet">{{ log.source }}</span>
                </div>
                <span class="timestamp mono">{{ formatTime(log.timestamp) }}</span>
              </div>

              <div class="inspector-args mono">Args: {{ log.argsPreview }}</div>
              <pre class="code-surface compact">{{ log.responsePreview }}</pre>

              <div v-if="log.spilledFiles.length > 0" class="spill-chip mono">
                Saved artifacts: {{ log.spilledFiles.join(", ") }}
              </div>
            </div>
          </div>
        </section>

        <!-- TAB 4: PROXY, TOOLCHAINS & GEMINI BRIDGE -->
        <section v-if="activeTab === 'bridge' && settingsDraft" class="pane">
          <header class="top-app-bar">
            <div>
              <h1 class="gradient-heading">Proxy, Toolchains & Bridge</h1>
              <p class="supporting-text">
                管理沙箱 <code>gsc.ps1</code> 桥接器、SOCKS5h/HTTP 智能代理分流白名单与宿主机开发工具链路径
              </p>
            </div>
            <button class="btn-filled" @click="handleSaveSettings">
              <span>保存设置</span>
            </button>
          </header>

          <!-- Card 1: Gemini Sandbox Bridge -->
          <div class="m3-card setting-section">
            <div class="card-header">
              <div class="title-cluster">
                <div class="icon-squircle hue-violet">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M17 7h-4v2h4c1.65 0 3 1.35 3 3s-1.35 3-3 3h-4v2h4c2.76 0 5-2.24 5-5s-2.24-5-5-5zm-6 8H7c-1.65 0-3-1.35-3-3s1.35-3 3-3h4V7H7c-2.76 0-5 2.24-5 5s2.24 5 5 5h4v-2zm-3-4h8v2H8z"
                    />
                  </svg>
                </div>
                <div>
                  <div class="card-title">Gemini Desktop 沙箱桥接器</div>
                  <p class="card-body-text" style="margin: 2px 0 0">
                    自动向 <code>~/.gemini/users/*</code> 注入零弹窗客户端；在 GUI 增删 MCP 服务无需修改云端 Skill。
                  </p>
                </div>
              </div>
              <div class="bar-actions">
                <button @click="handleInjectBridge">重新注入 gsc.ps1</button>
                <button class="btn-tonal" @click="handleCopySkillPrompt">
                  复制 Skill 初始化指令
                </button>
              </div>
            </div>

            <div class="bridge-grid">
              <div
                v-for="b in snapshot?.bridges"
                :key="b.userId"
                class="bridge-pill mono"
              >
                <span
                  :class="[
                    'chip',
                    'chip-pill',
                    b.installed ? 'chip-connected' : 'chip-idle',
                  ]"
                >
                  {{ b.installed ? "Active" : "Pending" }}
                </span>
                <strong>{{ b.userId }}</strong>
                <span class="bridge-path">{{ b.scriptPath }}</span>
              </div>
            </div>
          </div>

          <!-- Card 2: Smart Proxy Engine -->
          <div class="m3-card setting-section">
            <div class="card-header" style="margin-bottom: 14px">
              <div class="title-cluster">
                <div class="icon-squircle hue-blue">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93z"
                    />
                  </svg>
                </div>
                <div>
                  <div class="card-title">智能本地代理与直连分流 (NO_PROXY 自动同步)</div>
                  <p class="card-body-text" style="margin: 2px 0 0">
                    用于内置 <code>core-net</code> 下载器及开启了「Proxy」的外部 MCP 服务，自动避开内网与国内直连域名。
                  </p>
                </div>
              </div>
              <label class="m3-switch">
                <input type="checkbox" v-model="settingsDraft.proxy.enabled" />
                <span class="m3-switch-track"></span>
                <span class="m3-switch-thumb"></span>
              </label>
            </div>

            <div class="form-grid-3">
              <div>
                <label class="m3-label">Proxy Host</label>
                <input v-model="settingsDraft.proxy.host" class="mono" />
              </div>
              <div>
                <label class="m3-label">Proxy Port (如 10808 / 7890)</label>
                <input type="number" v-model.number="settingsDraft.proxy.port" class="mono" />
              </div>
              <div>
                <label class="m3-label">协议协商模式</label>
                <select v-model="settingsDraft.proxy.scheme">
                  <option value="auto">Auto (SOCKS5h 优先，失败回退 HTTP)</option>
                  <option value="socks5h">SOCKS5h</option>
                  <option value="http">HTTP</option>
                </select>
              </div>
            </div>

            <div style="margin-top: 14px">
              <label class="m3-label">
                直连免代理域名规则 (逗号分隔，支持 <code>*.domain.com</code> 与 <code>192.168.*</code>)
              </label>
              <input v-model="bypassDomainsText" class="mono" />
            </div>

            <div class="prefs-row">
              <div style="width: 240px">
                <label class="m3-label">大文本自动落盘阈值 (Chars)</label>
                <input
                  type="number"
                  v-model.number="settingsDraft.spillThresholdChars"
                  class="mono"
                />
              </div>

              <label class="check-label">
                <input
                  type="checkbox"
                  class="m3-check"
                  v-model="settingsDraft.minimizeToTray"
                />
                <span>关闭主窗口时最小化常驻系统托盘</span>
              </label>

              <label class="check-label">
                <input
                  type="checkbox"
                  class="m3-check"
                  v-model="settingsDraft.autoInjectBridge"
                />
                <span>启动时自动检测并修复沙箱桥接脚本</span>
              </label>
            </div>
          </div>

          <!-- Card 3: Discovered Host Toolchains -->
          <div class="m3-card setting-section">
            <div class="card-header" style="margin-bottom: 12px">
              <div class="title-cluster">
                <div class="icon-squircle hue-emerald">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M22.7 19l-9.1-9.1c.9-2.3.4-5-1.5-6.9-2-2-5-2.4-7.4-1.3L9 6 6 9 1.6 4.7C.4 7.1.9 10.1 2.9 12.1c1.9 1.9 4.6 2.4 6.9 1.5l9.1 9.1c.4.4 1 .4 1.4 0l2.3-2.3c.5-.4.5-1.1.1-1.4z"
                    />
                  </svg>
                </div>
                <div>
                  <div class="card-title">宿主机工具链探测 (PATH & PATHEXT 绑定)</div>
                  <p class="card-body-text" style="margin: 2px 0 0">
                    自动识别 <code>fnm</code>、<code>nvm</code>、<code>pnpm</code>、<code>uvx</code>、<code>cargo</code> 与全局 <code>.cmd</code> 命令。
                  </p>
                </div>
              </div>
              <button @click="handleRescanToolchains">重新扫描</button>
            </div>

            <div class="toolchain-table mono">
              <div class="tc-cell">
                <span class="tc-key">node</span>
                <span class="tc-val">{{ snapshot?.discoveredToolchains.nodePath || "—" }}</span>
              </div>
              <div class="tc-cell">
                <span class="tc-key">pnpm</span>
                <span class="tc-val">{{ snapshot?.discoveredToolchains.pnpmPath || "—" }}</span>
              </div>
              <div class="tc-cell">
                <span class="tc-key">npx</span>
                <span class="tc-val">{{ snapshot?.discoveredToolchains.npxPath || "—" }}</span>
              </div>
              <div class="tc-cell">
                <span class="tc-key">git</span>
                <span class="tc-val">{{ snapshot?.discoveredToolchains.gitPath || "—" }}</span>
              </div>
              <div class="tc-cell">
                <span class="tc-key">cargo</span>
                <span class="tc-val">{{ snapshot?.discoveredToolchains.cargoPath || "—" }}</span>
              </div>
              <div class="tc-cell">
                <span class="tc-key">uvx</span>
                <span class="tc-val">{{ snapshot?.discoveredToolchains.uvxPath || "—" }}</span>
              </div>
            </div>
          </div>
        </section>
      </div>
    </main>

    <!-- M3 Snackbar -->
    <transition name="snackbar">
      <div v-if="toastMsg" class="m3-snackbar">
        <span>{{ toastMsg }}</span>
      </div>
    </transition>

    <!-- M3 DIALOG 1: IMPORT EXISTING MCP CONFIGS -->
    <div v-if="showImportModal" class="m3-scrim" @click.self="showImportModal = false">
      <div class="m3-dialog">
        <div class="dialog-header">
          <h2>导入现有 MCP 配置</h2>
          <button class="btn-icon" @click="showImportModal = false">✕</button>
        </div>

        <div class="dialog-body">
          <div
            v-for="src in importCandidates"
            :key="src.sourceName"
            class="import-card"
          >
            <div class="card-header">
              <span class="card-title" style="font-size: 14px">{{ src.sourceName }}</span>
              <span
                :class="[
                  'chip',
                  'chip-pill',
                  src.found ? 'chip-connected' : 'chip-disabled',
                ]"
              >
                {{ src.found ? `发现 ${src.servers.length} 个服务` : "未找到" }}
              </span>
            </div>
            <div class="target-line mono">{{ src.configPath }}</div>
            <div v-if="src.servers.length > 0" class="import-chip-grid">
              <label
                v-for="srv in src.servers"
                :key="srv.name"
                class="check-label mono"
              >
                <input
                  type="checkbox"
                  class="m3-check"
                  v-model="selectedImportKeys[`${src.sourceName}::${srv.name}`]"
                />
                <span>{{ srv.name }} ({{ srv.transport }})</span>
              </label>
            </div>
          </div>
        </div>

        <div class="dialog-footer">
          <label class="check-label">
            <input type="checkbox" class="m3-check" v-model="importOverwrite" />
            <span>覆盖同名已存在服务</span>
          </label>
          <div class="bar-actions">
            <button @click="showImportModal = false">取消</button>
            <button class="btn-filled" @click="confirmImport">导入所选服务</button>
          </div>
        </div>
      </div>
    </div>

    <!-- M3 DIALOG 2: ADD / EDIT MCP SERVER -->
    <div v-if="showServerModal" class="m3-scrim" @click.self="showServerModal = false">
      <div class="m3-dialog">
        <div class="dialog-header">
          <h2>{{ isEditingExisting ? "编辑 MCP 服务" : "添加外部 MCP 服务" }}</h2>
          <button class="btn-icon" @click="showServerModal = false">✕</button>
        </div>

        <div class="dialog-body">
          <div class="form-grid-2">
            <div>
              <label class="m3-label">服务名称 (Name)</label>
              <input v-model="editingServer.name" placeholder="github-mcp" />
            </div>
            <div>
              <label class="m3-label">传输协议 (Transport)</label>
              <select v-model="editingServer.transport">
                <option value="stdio">stdio (本地进程 node / npx / uvx)</option>
                <option value="streamable-http">streamable-http (远程 HTTP / SSE)</option>
              </select>
            </div>
          </div>

          <template v-if="editingServer.transport === 'stdio'">
            <div class="form-grid-2" style="margin-top: 12px">
              <div>
                <label class="m3-label">启动命令 (Command)</label>
                <input
                  v-model="editingServer.command"
                  placeholder="npx / node / uvx"
                  class="mono"
                />
              </div>
              <div>
                <label class="m3-label">工作目录 (CWD，可选)</label>
                <input
                  v-model="editingServer.cwd"
                  placeholder="D:/workspace"
                  class="mono"
                />
              </div>
            </div>
            <div style="margin-top: 12px">
              <label class="m3-label">启动参数 (空格分隔)</label>
              <input v-model="editingServer.argsText" class="mono" />
            </div>
            <div style="margin-top: 12px">
              <label class="m3-label">环境变量 (每行 KEY=VALUE，可选)</label>
              <textarea
                v-model="editingServer.envText"
                rows="3"
                placeholder="API_KEY=xxx"
              ></textarea>
            </div>
          </template>

          <template v-else>
            <div style="margin-top: 12px">
              <label class="m3-label">远程 MCP Endpoint URL</label>
              <input
                v-model="editingServer.url"
                placeholder="https://example.com/mcp"
                class="mono"
              />
            </div>
            <div style="margin-top: 12px">
              <label class="m3-label">自定义请求头 (每行 Header=Value，可选)</label>
              <textarea
                v-model="editingServer.headersText"
                rows="3"
                placeholder="Authorization=Bearer xxx"
              ></textarea>
            </div>
          </template>
        </div>

        <div class="dialog-footer">
          <label class="check-label">
            <input
              type="checkbox"
              class="m3-check"
              v-model="editingServer.useProxy"
            />
            <span>通过本机代理路由该服务流量</span>
          </label>
          <div class="bar-actions">
            <button @click="showServerModal = false">取消</button>
            <button class="btn-filled" @click="handleSaveServer">保存</button>
          </div>
        </div>
      </div>
    </div>

    <!-- M3 DIALOG 3: TOOL PLAYGROUND -->
    <div
      v-if="showPlayground && pgServer"
      class="m3-scrim"
      @click.self="showPlayground = false"
    >
      <div class="m3-dialog dialog-wide">
        <div class="dialog-header">
          <div>
            <h2>Tool Playground · {{ pgServer.name }}</h2>
            <p class="supporting-text">{{ pgServer.tools.length }} 个可用工具</p>
          </div>
          <button class="btn-icon" @click="showPlayground = false">✕</button>
        </div>

        <div class="pg-split">
          <div class="pg-sidebar">
            <button
              v-for="t in pgServer.tools"
              :key="t.name"
              :class="['pg-nav-item', { active: pgSelectedTool?.name === t.name }]"
              @click="selectPlaygroundTool(t)"
            >
              <span class="mono pg-tool-name">{{ t.name }}</span>
              <span class="pg-tool-sub">{{ t.description || "No description" }}</span>
            </button>
          </div>

          <div v-if="pgSelectedTool" class="pg-main">
            <p class="pg-desc">{{ pgSelectedTool.description }}</p>
            <label class="m3-label">Input Arguments (JSON)</label>
            <textarea v-model="pgArgsText" rows="7"></textarea>
            <div style="margin: 12px 0">
              <button
                class="btn-filled"
                :disabled="pgRunning"
                @click="runPlaygroundTool"
              >
                <span>{{ pgRunning ? "执行中..." : "执行调用" }}</span>
              </button>
            </div>
            <label class="m3-label">Output</label>
            <pre class="code-surface" style="max-height: 200px">{{
              pgOutput || "(点击「执行调用」查看实时返回结果)"
            }}</pre>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.m3-shell {
  display: flex;
  height: 100vh;
  width: 100vw;
  background: var(--surface-shell);
  transition: background-color 0.2s var(--md-easing);
}

/* M3 Navigation Drawer */
.m3-drawer {
  width: 254px;
  padding: 16px 12px;
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
}

.drawer-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 6px 18px 10px;
}

.drawer-brand {
  display: flex;
  align-items: center;
  gap: 11px;
}

.spark-logo {
  width: 36px;
  height: 36px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  filter: drop-shadow(0 3px 8px rgba(49, 134, 255, 0.24));
}

.spark-logo-img {
  width: 36px;
  height: 36px;
  display: block;
}

.brand-name {
  font-size: 15.5px;
  font-weight: 700;
  letter-spacing: -0.015em;
  color: var(--text-primary);
}

.brand-meta {
  font-size: 11.5px;
  color: var(--text-muted);
}

.theme-btn {
  background: var(--surface-canvas);
  border: 1px solid var(--border-card);
  color: var(--primary);
}

.drawer-section-title {
  font-size: 11px;
  font-weight: 700;
  color: var(--text-muted);
  padding: 4px 16px 8px;
  letter-spacing: 0.06em;
}

.drawer-nav {
  display: flex;
  flex-direction: column;
  gap: 4px;
  flex: 1;
}

.drawer-item {
  width: 100%;
  height: 46px;
  padding: 0 16px;
  border-radius: var(--md-shape-full);
  border: none;
  background: transparent;
  color: var(--text-secondary);
  justify-content: space-between;
  font-size: 13.5px;
  font-weight: 500;
}

.drawer-item:hover:not(:disabled) {
  background: var(--surface-subtle);
  border: none;
}

.drawer-item.active {
  background: var(--nav-active-bg);
  color: var(--nav-active-fg);
  font-weight: 600;
}

.item-lead {
  display: inline-flex;
  align-items: center;
  gap: 12px;
}

.drawer-badge {
  font-size: 11.5px;
  font-weight: 700;
  color: var(--text-secondary);
  background: var(--surface-canvas);
  padding: 1px 8px;
  border-radius: var(--md-shape-full);
}

.drawer-item.active .drawer-badge {
  background: var(--primary);
  color: #ffffff;
}

.drawer-badge.active-pill {
  background: var(--status-ok-bg);
  color: var(--status-ok-fg);
}

.drawer-status-card {
  background: var(--surface-canvas);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-lg);
  padding: 12px 14px;
  margin-top: 12px;
}

.status-card-row {
  display: flex;
  align-items: center;
  gap: 9px;
}

.status-card-title {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text-primary);
}

.status-card-sub {
  font-size: 11px;
  color: var(--text-muted);
  margin-top: 4px;
  padding-left: 17px;
}

/* Gemini Web Rounded Workspace Canvas with Aurora Wash */
.m3-workspace {
  flex: 1;
  margin: 10px 10px 10px 0;
  background-color: var(--surface-canvas);
  background-image: var(--aurora-wash);
  background-repeat: no-repeat;
  border-radius: var(--md-shape-xl);
  border: 1px solid var(--border-card);
  box-shadow: var(--shadow-canvas);
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.workspace-scroll {
  flex: 1;
  overflow-y: auto;
  padding: 28px 34px 36px;
}

.pane {
  max-width: 1060px;
  margin: 0 auto;
}

.top-app-bar {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 20px;
  margin-bottom: 24px;
}

.gradient-heading {
  font-size: 23px;
  font-weight: 700;
  letter-spacing: -0.02em;
  background: linear-gradient(90deg, #1a73e8 0%, #7c3aed 65%, #db2777 100%);
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
  display: inline-block;
}

[data-theme="dark"] .gradient-heading {
  background: linear-gradient(90deg, #7dd3fc 0%, #a78bfa 60%, #f472b6 100%);
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
}

.supporting-text {
  font-size: 13px;
  color: var(--text-secondary);
  margin-top: 4px;
}

.bar-actions {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-shrink: 0;
}

.group-header {
  display: flex;
  align-items: baseline;
  gap: 10px;
  margin-bottom: 12px;
}

.group-title {
  font-size: 13px;
  font-weight: 700;
  color: var(--primary);
}

.group-caption {
  font-size: 12px;
  color: var(--text-muted);
}

/* Multi-Hue Icon Squircles */
.icon-squircle {
  width: 38px;
  height: 38px;
  border-radius: 12px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.hue-coral {
  background: var(--hue-coral-bg);
  color: var(--hue-coral-fg);
}

.hue-emerald {
  background: var(--hue-emerald-bg);
  color: var(--hue-emerald-fg);
}

.hue-blue {
  background: var(--hue-blue-bg);
  color: var(--hue-blue-fg);
}

.hue-violet {
  background: var(--hue-violet-bg);
  color: var(--hue-violet-fg);
}

.hue-cyan {
  background: var(--hue-cyan-bg);
  color: var(--hue-cyan-fg);
}

/* M3 Surface Cards */
.m3-card {
  background: var(--surface-card);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-lg);
  padding: 16px 18px;
  transition: all 0.18s var(--md-easing);
}

.m3-card:hover {
  background: var(--surface-card-hover);
  box-shadow: var(--shadow-card-hover);
}

.m3-card.muted {
  opacity: 0.62;
}

.core-grid {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 14px;
}

.core-card {
  display: flex;
  flex-direction: column;
  justify-content: space-between;
}

.card-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
}

.title-cluster {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
}

.card-title {
  font-size: 14.5px;
  font-weight: 650;
  color: var(--text-primary);
}

.mini-status {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  color: var(--text-muted);
}

.card-body-text {
  font-size: 12.5px;
  color: var(--text-secondary);
  margin: 12px 0 14px;
  line-height: 1.5;
}

.card-footer {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.btn-text-compact {
  height: 30px;
  padding: 0 10px;
  border: none;
  background: transparent;
  color: var(--primary);
  font-weight: 600;
  font-size: 12.5px;
  gap: 3px;
}

.btn-text-compact:hover:not(:disabled) {
  background: var(--tonal-bg);
}

.stack-list {
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.server-item {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 18px;
}

.server-lead {
  display: flex;
  align-items: flex-start;
  gap: 13px;
  flex: 1;
  min-width: 0;
}

.server-info {
  flex: 1;
  min-width: 0;
}

.target-line {
  font-size: 12px;
  color: var(--text-muted);
  margin-top: 5px;
  word-break: break-all;
}

.server-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.filter-chip {
  height: 32px;
  padding: 0 12px;
  border-radius: var(--md-shape-xs);
  border: 1px solid var(--border-strong);
  background: var(--surface-canvas);
  color: var(--text-secondary);
  font-size: 12.5px;
  gap: 5px;
}

.filter-chip.selected {
  background: var(--tonal-bg);
  color: var(--tonal-fg);
  border-color: transparent;
  font-weight: 600;
}

.error-callout {
  margin-top: 10px;
  padding: 8px 12px;
  border-radius: var(--md-shape-md);
  background: var(--status-err-bg);
  color: var(--status-err-fg);
  font-size: 12px;
}

.stderr-drawer {
  margin-top: 8px;
  font-size: 12px;
  color: var(--text-secondary);
}

.stderr-drawer summary {
  cursor: pointer;
  padding: 2px 0;
}

.code-surface {
  margin-top: 6px;
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-md);
  padding: 12px 14px;
  font-size: 12px;
  line-height: 1.55;
  color: var(--text-primary);
  max-height: 260px;
  overflow: auto;
  white-space: pre-wrap;
  word-break: break-word;
}

.code-surface.compact {
  max-height: 140px;
}

.m3-empty {
  background: var(--surface-card);
  border: 1px dashed var(--border-strong);
  border-radius: var(--md-shape-xl);
  padding: 42px 28px;
  text-align: center;
  display: flex;
  flex-direction: column;
  align-items: center;
}

.empty-title {
  font-size: 15.5px;
  font-weight: 650;
  color: var(--text-primary);
}

.empty-desc {
  max-width: 520px;
  font-size: 13px;
  color: var(--text-secondary);
  margin: 6px 0 18px;
}

.timestamp {
  font-size: 12px;
  color: var(--text-muted);
}

.inspector-args {
  font-size: 12px;
  color: var(--primary);
  margin: 8px 0 4px;
}

.spill-chip {
  margin-top: 8px;
  font-size: 12px;
  color: var(--status-ok-fg);
}

.setting-section {
  margin-bottom: 14px;
}

.bridge-grid {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 14px;
}

.bridge-pill {
  display: flex;
  align-items: center;
  gap: 10px;
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  padding: 10px 14px;
  border-radius: var(--md-shape-md);
  font-size: 12.5px;
}

.bridge-path {
  color: var(--text-muted);
}

.form-grid-3 {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 12px;
}

.form-grid-2 {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 12px;
}

.m3-label {
  display: block;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
  margin-bottom: 6px;
}

.prefs-row {
  display: flex;
  align-items: flex-end;
  flex-wrap: wrap;
  gap: 22px;
  margin-top: 14px;
}

.check-label {
  display: inline-flex;
  align-items: center;
  gap: 9px;
  font-size: 13px;
  color: var(--text-primary);
  cursor: pointer;
  padding-bottom: 6px;
}

.toolchain-table {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 8px 14px;
}

.tc-cell {
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  padding: 8px 12px;
  border-radius: var(--md-shape-md);
  font-size: 12px;
  display: flex;
  gap: 10px;
  overflow: hidden;
}

.tc-key {
  color: var(--primary);
  font-weight: 700;
  min-width: 46px;
}

.tc-val {
  color: var(--text-secondary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.m3-snackbar {
  position: fixed;
  bottom: 24px;
  left: 50%;
  transform: translateX(-50%);
  background: var(--snackbar-bg);
  color: var(--snackbar-fg);
  padding: 10px 20px;
  border-radius: var(--md-shape-full);
  font-size: 13px;
  font-weight: 500;
  box-shadow: 0 8px 24px rgba(15, 23, 42, 0.25);
  z-index: 200;
}

.snackbar-enter-active,
.snackbar-leave-active {
  transition: all 0.2s var(--md-easing);
}

.snackbar-enter-from,
.snackbar-leave-to {
  opacity: 0;
  transform: translate(-50%, 12px);
}

.m3-scrim {
  position: fixed;
  inset: 0;
  background: rgba(15, 23, 42, 0.45);
  backdrop-filter: blur(4px);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 100;
}

.m3-dialog {
  width: 660px;
  max-width: 92vw;
  max-height: 86vh;
  display: flex;
  flex-direction: column;
  background: var(--surface-dialog);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-dialog);
  padding: 24px;
  box-shadow: var(--shadow-dialog);
}

.m3-dialog.dialog-wide {
  width: 900px;
}

.dialog-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  margin-bottom: 16px;
}

.dialog-header h2 {
  font-size: 19px;
  font-weight: 700;
}

.dialog-body {
  overflow-y: auto;
  flex: 1;
  padding-right: 4px;
}

.dialog-footer {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 20px;
  padding-top: 14px;
  border-top: 1px solid var(--border-card);
}

.import-card {
  background: var(--surface-card);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-lg);
  padding: 14px 16px;
  margin-bottom: 10px;
}

.import-chip-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 18px;
  margin-top: 10px;
}

.pg-split {
  display: grid;
  grid-template-columns: 260px 1fr;
  gap: 18px;
  min-height: 380px;
}

.pg-sidebar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 440px;
  overflow-y: auto;
  padding-right: 4px;
}

.pg-nav-item {
  height: auto;
  padding: 10px 14px;
  border-radius: var(--md-shape-md);
  border: 1px solid var(--border-card);
  background: var(--surface-card);
  flex-direction: column;
  align-items: flex-start;
  text-align: left;
  gap: 3px;
}

.pg-nav-item.active {
  background: var(--nav-active-bg);
  color: var(--nav-active-fg);
  border-color: transparent;
}

.pg-tool-name {
  font-size: 12.5px;
  font-weight: 650;
}

.pg-tool-sub {
  font-size: 11.5px;
  color: var(--text-muted);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.pg-nav-item.active .pg-tool-sub {
  color: var(--nav-active-fg);
  opacity: 0.85;
}

.pg-desc {
  font-size: 13px;
  color: var(--text-secondary);
  margin-bottom: 12px;
}
</style>
