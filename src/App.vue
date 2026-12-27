<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { sidecarApi } from "./api";
import type {
  AppUpdateStatus,
  CallLogEntry,
  DashboardSnapshot,
  DevServerInfo,
  ImportCandidate,
  McpServerSpec,
  McpToolSchema,
  ServerRuntimeStatus,
  SidecarSettings,
} from "./types";

type TabId = "servers" | "devservers" | "inspector" | "bridge" | "guide";
type ThemeMode = "light" | "dark";

const activeTab = ref<TabId>("servers");
const themeMode = ref<ThemeMode>(
  (localStorage.getItem("gsc-theme") as ThemeMode) || "light"
);
const toastMsg = ref<string | null>(null);
const busyServer = ref<string | null>(null);
const expandedLogs = ref<Record<string, boolean>>({});
const copiedSkill = ref(false);

const snapshot = ref<DashboardSnapshot | null>(null);

function applyTheme(mode: ThemeMode) {
  document.documentElement.setAttribute("data-theme", mode);
  localStorage.setItem("gsc-theme", mode);
}

watch(themeMode, (val) => applyTheme(val), { immediate: true });

function toggleTheme() {
  themeMode.value = themeMode.value === "light" ? "dark" : "light";
}

function toggleLogDetail(id: string) {
  expandedLogs.value[id] = !expandedLogs.value[id];
}

// Local proxy editable draft (collapsed to single row by default; expand via Edit button)
const proxyExpanded = ref(false);
const proxyDraftInitialized = ref(false);
const savingSettingKey = ref<string | null>(null);
const proxyDraft = reactive({
  host: "127.0.0.1",
  port: 10808,
  scheme: "auto" as "auto" | "socks5h" | "http",
  bypassText: "",
});

function parseBypassDomains(raw: string): string[] {
  return raw
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

function syncProxyDraft(settings: SidecarSettings) {
  proxyDraft.host = settings.proxy.host;
  proxyDraft.port = settings.proxy.port;
  proxyDraft.scheme = settings.proxy.scheme;
  proxyDraft.bypassText = settings.proxy.bypassDomains.join(", ");
  proxyDraftInitialized.value = true;
}

const isProxyDirty = computed<boolean>(() => {
  const saved = snapshot.value?.settings.proxy;
  if (!saved || !proxyDraftInitialized.value) return false;
  const draftHost = proxyDraft.host.trim();
  const draftPort = Number(proxyDraft.port);
  const draftBypass = parseBypassDomains(proxyDraft.bypassText).join(",");
  const savedBypass = saved.bypassDomains
    .map((s) => s.trim())
    .filter(Boolean)
    .join(",");
  return (
    draftHost !== saved.host.trim() ||
    draftPort !== saved.port ||
    proxyDraft.scheme !== saved.scheme ||
    draftBypass !== savedBypass
  );
});

// External config import modal
const showImportModal = ref(false);
const importCandidates = ref<ImportCandidate[]>([]);
const selectedImportKeys = ref<Record<string, boolean>>({});
const importOverwrite = ref(false);

// Add / Edit server modal
const showServerModal = ref(false);
const isEditingExisting = ref(false);
const showJsonPasteBox = ref(false);
const mcpJsonSnippet = ref("");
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

// Tool Info / Reference modal (read-only)
const showPlayground = ref(false);
const pgServer = ref<ServerRuntimeStatus | null>(null);
const pgSelectedTool = ref<McpToolSchema | null>(null);

// DevServer log drawer
const activeLogServerId = ref<string | null>(null);
const devOnlyErrors = ref(false);
const devLogLines = ref<string[]>([]);

// Auto-updater state
const LAST_UPDATE_CHECK_KEY = "gsc-last-update-check";
const currentAppVersion = ref("0.2.1");
const updateStatus = ref<AppUpdateStatus | null>(null);
const checkingUpdate = ref(false);
const installingUpdate = ref(false);
const updateProgress = ref<number>(0);
const lastUpdateCheckedAt = ref<number | null>((() => {
  const raw = Number(localStorage.getItem(LAST_UPDATE_CHECK_KEY));
  return Number.isFinite(raw) && raw > 0 ? raw : null;
})());

// Google Drive private staging modal state
const showGDriveModal = ref(false);
const showGDriveHelpModal = ref(false);
const gdriveJsonInput = ref("");
const gdriveClientSecretInput = ref("");
const gdriveAuthorizing = ref(false);

const isWindowVisible = ref(true);
let pollTimer: number | null = null;
let pushRefreshTimer: number | null = null;
const unlistenFns: UnlistenFn[] = [];

function showToast(msg: string) {
  toastMsg.value = msg;
  window.setTimeout(() => {
    if (toastMsg.value === msg) toastMsg.value = null;
  }, 2800);
}

async function refreshSnapshot(syncSettings = false) {
  try {
    const data = await sidecarApi.getSnapshot();
    snapshot.value = data;
    if (syncSettings || !proxyDraftInitialized.value || !isProxyDirty.value) {
      syncProxyDraft(data.settings);
    }
    if (activeLogServerId.value) {
      const exists = data.devServers.some((d) => d.id === activeLogServerId.value);
      if (exists) {
        devLogLines.value = await sidecarApi.getDevServerLogs(
          activeLogServerId.value,
          devOnlyErrors.value
        );
      } else {
        activeLogServerId.value = null;
      }
    }
  } catch (err) {
    console.error("Failed to fetch snapshot:", err);
  }
}

function stopPolling() {
  if (pollTimer !== null) {
    window.clearInterval(pollTimer);
    pollTimer = null;
  }
}

function startPolling() {
  stopPolling();
  if (!isWindowVisible.value || document.hidden) return;
  pollTimer = window.setInterval(() => {
    if (isWindowVisible.value && !document.hidden) {
      refreshSnapshot(false);
    }
  }, 4000);
}

function schedulePushRefresh() {
  if (!isWindowVisible.value || document.hidden) return;
  if (pushRefreshTimer !== null) return;
  pushRefreshTimer = window.setTimeout(() => {
    pushRefreshTimer = null;
    if (isWindowVisible.value && !document.hidden) {
      refreshSnapshot(false);
    }
  }, 220);
}

const UPDATE_RECHECK_INTERVAL_MS = 12 * 60 * 60 * 1000;
let lastUpdateCheckMs = 0;

function maybeSilentCheckUpdate() {
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
  if (Date.now() - lastUpdateCheckMs >= UPDATE_RECHECK_INTERVAL_MS) {
    handleCheckUpdate(true);
  }
}

function handleDomVisibilityChange() {
  if (document.hidden) {
    stopPolling();
  } else if (isWindowVisible.value) {
    refreshSnapshot(false);
    startPolling();
    maybeSilentCheckUpdate();
  }
}

onMounted(async () => {
  applyTheme(themeMode.value);
  document.addEventListener("visibilitychange", handleDomVisibilityChange);

  if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
    getVersion()
      .then((v) => {
        if (v) currentAppVersion.value = v;
      })
      .catch(() => {});
    try {
      isWindowVisible.value = await getCurrentWindow().isVisible();
    } catch {
      isWindowVisible.value = true;
    }
    unlistenFns.push(
      await listen<number>("sidecar-update-progress", (ev) => {
        updateProgress.value = ev.payload;
      }),
      await listen("sidecar-tray-check-update", () => {
        isWindowVisible.value = true;
        activeTab.value = "bridge";
        startPolling();
        handleCheckUpdate(false);
      }),
      await listen<boolean>("sidecar-window-visibility", (ev) => {
        isWindowVisible.value = Boolean(ev.payload);
        if (isWindowVisible.value) {
          refreshSnapshot(false);
          startPolling();
          maybeSilentCheckUpdate();
        } else {
          stopPolling();
        }
      }),
      await listen("sidecar-state-changed", () => {
        schedulePushRefresh();
      })
    );
    window.setTimeout(() => handleCheckUpdate(true), 3500);
  }

  await refreshSnapshot(true);
  startPolling();
});

onUnmounted(() => {
  document.removeEventListener("visibilitychange", handleDomVisibilityChange);
  stopPolling();
  if (pushRefreshTimer !== null) window.clearTimeout(pushRefreshTimer);
  for (const fn of unlistenFns) fn();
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

const toolchainItems = computed(() => {
  const tc = snapshot.value?.discoveredToolchains;
  return [
    { key: "node", path: tc?.nodePath },
    { key: "pnpm", path: tc?.pnpmPath },
    { key: "npx", path: tc?.npxPath },
    { key: "git", path: tc?.gitPath },
    { key: "cargo", path: tc?.cargoPath },
    { key: "uvx", path: tc?.uvxPath },
  ];
});

function coreShortTitle(name: string): string {
  if (name === "core-git") return "Git";
  if (name === "core-devserver") return "DevServer";
  if (name === "core-net") return "Net";
  if (name === "core-window") return "Window";
  return name;
}

function coreHueClass(name: string): string {
  if (name === "core-git") return "hue-coral";
  if (name === "core-devserver") return "hue-emerald";
  if (name === "core-window") return "hue-violet";
  return "hue-blue";
}

function stateLabel(state: ServerRuntimeStatus["state"]): string {
  switch (state) {
    case "connected":
      return "在线";
    case "idle":
      return "待命";
    case "error":
      return "异常";
    default:
      return "停用";
  }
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
    showToast(`${srv.name} 代理已${useProxy ? "开启" : "关闭"}`);
  } catch (e) {
    showToast(`代理切换失败: ${String(e)}`);
  }
}

async function handleConnectOrRestart(srv: ServerRuntimeStatus) {
  busyServer.value = srv.name;
  try {
    const updated = await sidecarApi.connectOrRestartServer(srv.name);
    await refreshSnapshot(false);
    showToast(`${updated.name} 已就绪 (${updated.toolCount})`);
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
    showToast(`已移除 ${name}`);
  } catch (e) {
    showToast(`删除失败: ${String(e)}`);
  }
}

function formatArgsForInput(args: string[]): string {
  return args.map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(" ");
}

function fillFormFromSpec(sp: McpServerSpec) {
  if (!isEditingExisting.value && sp.name) {
    editingServer.name = sp.name;
  }
  editingServer.transport = sp.transport === "streamable-http" ? "streamable-http" : "stdio";
  editingServer.command = sp.command || "";
  editingServer.argsText = formatArgsForInput(sp.args);
  editingServer.cwd = sp.cwd || "";
  editingServer.envText = Object.entries(sp.env)
    .map(([k, v]) => `${k}=${v}`)
    .join("\n");
  editingServer.url = sp.url || "";
  editingServer.headersText = Object.entries(sp.headers)
    .map(([k, v]) => `${k}=${v}`)
    .join("\n");
}

function openAddServerModal(existing?: ServerRuntimeStatus) {
  showJsonPasteBox.value = false;
  mcpJsonSnippet.value = "";
  if (existing && existing.spec) {
    isEditingExisting.value = true;
    editingServer.name = existing.spec.name;
    editingServer.useProxy = existing.spec.useProxy;
    fillFormFromSpec(existing.spec);
  } else {
    isEditingExisting.value = false;
    editingServer.name = "";
    editingServer.transport = "stdio";
    editingServer.command = "npx";
    editingServer.argsText = "";
    editingServer.cwd = "";
    editingServer.envText = "";
    editingServer.url = "";
    editingServer.headersText = "";
    editingServer.useProxy = false;
  }
  showServerModal.value = true;
}

function parsePastedMcpServers(rawText: string): McpServerSpec[] {
  let trimmed = rawText.replace(/^\uFEFF/, "").trim();
  if (!trimmed) throw new Error("请先粘贴 MCP JSON 配置");
  if (!trimmed.startsWith("{")) {
    trimmed = `{${trimmed.replace(/,\s*$/, "")}}`;
  }
  const cleaned = trimmed.replace(/,\s*([}\]])/g, "$1");
  const root = JSON.parse(cleaned) as Record<string, unknown>;
  if (!root || typeof root !== "object" || Array.isArray(root)) {
    throw new Error("无效的 MCP JSON 对象");
  }

  const toRecord = (val: unknown): Record<string, string> => {
    if (!val || typeof val !== "object" || Array.isArray(val)) return {};
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(val as Record<string, unknown>)) {
      if (v !== undefined && v !== null) out[k] = String(v);
    }
    return out;
  };

  const buildSpec = (entryName: string, obj: Record<string, unknown>): McpServerSpec | null => {
    const rawUrl =
      typeof obj.url === "string"
        ? obj.url.trim()
        : typeof obj.serverUrl === "string"
        ? obj.serverUrl.trim()
        : "";
    const rawCmd = typeof obj.command === "string" ? obj.command.trim() : "";
    const args = Array.isArray(obj.args) ? obj.args.map((x) => String(x)) : [];
    const cwd = typeof obj.cwd === "string" && obj.cwd.trim() ? obj.cwd.trim() : null;
    const disabled = Boolean(obj.disabled);

    let inferredName = entryName.trim();
    if (!inferredName) {
      const pkgArg = args.find((a) => !a.startsWith("-") && a.length > 1);
      inferredName = pkgArg
        ? pkgArg.split("/").pop()!.replace(/^server-/, "") || "mcp-server"
        : "mcp-server";
    }

    if (rawUrl) {
      return {
        name: inferredName,
        transport: "streamable-http",
        enabled: !disabled,
        command: null,
        args: [],
        cwd: null,
        env: {},
        url: rawUrl,
        headers: toRecord(obj.headers),
        useProxy: editingServer.useProxy,
        sourceTag: "json-paste",
      };
    }
    if (rawCmd) {
      return {
        name: inferredName,
        transport: "stdio",
        enabled: !disabled,
        command: rawCmd,
        args,
        cwd,
        env: toRecord(obj.env),
        url: null,
        headers: {},
        useProxy: editingServer.useProxy,
        sourceTag: "json-paste",
      };
    }
    return null;
  };

  const container =
    (root.mcpServers && typeof root.mcpServers === "object" && !Array.isArray(root.mcpServers)
      ? (root.mcpServers as Record<string, unknown>)
      : null) ||
    (root.servers && typeof root.servers === "object" && !Array.isArray(root.servers)
      ? (root.servers as Record<string, unknown>)
      : null);

  const specs: McpServerSpec[] = [];
  if (container) {
    for (const [name, val] of Object.entries(container)) {
      if (val && typeof val === "object" && !Array.isArray(val)) {
        const sp = buildSpec(name, val as Record<string, unknown>);
        if (sp) specs.push(sp);
      }
    }
  } else if (
    typeof root.command === "string" ||
    typeof root.url === "string" ||
    typeof root.serverUrl === "string"
  ) {
    const explicitName = typeof root.name === "string" ? root.name : editingServer.name;
    const sp = buildSpec(explicitName, root);
    if (sp) specs.push(sp);
  } else {
    for (const [name, val] of Object.entries(root)) {
      if (val && typeof val === "object" && !Array.isArray(val)) {
        const sp = buildSpec(name, val as Record<string, unknown>);
        if (sp) specs.push(sp);
      }
    }
  }

  if (specs.length === 0) {
    throw new Error("未识别到包含 command 或 url 的 MCP 配置");
  }
  return specs;
}

async function handleApplyJsonSnippet(rawOverride?: string) {
  try {
    const specs = parsePastedMcpServers(rawOverride ?? mcpJsonSnippet.value);
    if (specs.length > 1 && !isEditingExisting.value) {
      const list = await sidecarApi.importExternalServers(specs, true);
      if (snapshot.value) snapshot.value.servers = list;
      showServerModal.value = false;
      showToast(`已批量导入 ${specs.length} 项服务`);
      return;
    }
    fillFormFromSpec(specs[0]);
    showJsonPasteBox.value = false;
    mcpJsonSnippet.value = "";
    showToast(`已自动填入 ${editingServer.name}`);
  } catch (e) {
    showToast(e instanceof Error ? e.message : `JSON 解析失败: ${String(e)}`);
  }
}

async function handleQuickClipboardPaste() {
  if (showJsonPasteBox.value) {
    showJsonPasteBox.value = false;
    return;
  }
  try {
    const clip = await navigator.clipboard.readText();
    if (clip && (clip.includes("command") || clip.includes("url") || clip.includes("serverUrl"))) {
      const specs = parsePastedMcpServers(clip);
      if (specs.length === 1 || isEditingExisting.value) {
        fillFormFromSpec(specs[0]);
        showToast(`已从剪贴板填入 ${editingServer.name}`);
        return;
      }
      mcpJsonSnippet.value = clip.trim();
    }
  } catch {
    // Fallback to manual textarea paste if clipboard permission is unavailable
  }
  showJsonPasteBox.value = true;
}

function parseKeyValueLines(raw: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const idx = trimmed.indexOf("=");
    if (idx > 0) {
      out[trimmed.slice(0, idx).trim()] = trimmed.slice(idx + 1).trim();
    }
  }
  return out;
}

function splitCommandArgs(raw: string): string[] {
  const matches = raw.match(/(?:[^\s"]+|"[^"]*")+/g) ?? [];
  return matches.map((s) => s.replace(/^"(.*)"$/, "$1"));
}

async function handleSaveServer() {
  if (!editingServer.name.trim()) {
    showToast("请输入服务名称");
    return;
  }
  const spec: McpServerSpec = {
    name: editingServer.name.trim(),
    transport: editingServer.transport,
    enabled: true,
    command: editingServer.transport === "stdio" ? editingServer.command.trim() : null,
    args: editingServer.transport === "stdio" ? splitCommandArgs(editingServer.argsText) : [],
    cwd:
      editingServer.transport === "stdio" && editingServer.cwd.trim()
        ? editingServer.cwd.trim()
        : null,
    env: editingServer.transport === "stdio" ? parseKeyValueLines(editingServer.envText) : {},
    url: editingServer.transport === "streamable-http" ? editingServer.url.trim() : null,
    headers:
      editingServer.transport === "streamable-http"
        ? parseKeyValueLines(editingServer.headersText)
        : {},
    useProxy: editingServer.useProxy,
    sourceTag: "manual",
  };

  try {
    const list = await sidecarApi.upsertServer(spec);
    if (snapshot.value) snapshot.value.servers = list;
    showServerModal.value = false;
    showToast(`已保存 ${spec.name}`);
  } catch (e) {
    showToast(`保存失败: ${String(e)}`);
  }
}

async function openImportModal() {
  try {
    const found = await sidecarApi.scanImportableConfigs();
    importCandidates.value = found;
    const nextSel: Record<string, boolean> = {};
    for (const c of found) {
      for (const s of c.servers) {
        nextSel[`${c.sourceName}::${s.name}`] = true;
      }
    }
    selectedImportKeys.value = nextSel;
    showImportModal.value = true;
  } catch (e) {
    showToast(`扫描失败: ${String(e)}`);
  }
}

async function confirmImport() {
  const chosen: McpServerSpec[] = [];
  for (const c of importCandidates.value) {
    for (const s of c.servers) {
      if (selectedImportKeys.value[`${c.sourceName}::${s.name}`]) {
        chosen.push(s);
      }
    }
  }
  if (chosen.length === 0) {
    showToast("请勾选要导入的服务");
    return;
  }
  try {
    const list = await sidecarApi.importExternalServers(chosen, importOverwrite.value);
    if (snapshot.value) snapshot.value.servers = list;
    showImportModal.value = false;
    showToast(`已导入 ${chosen.length} 项服务`);
  } catch (e) {
    showToast(`导入失败: ${String(e)}`);
  }
}

interface ToolParamMeta {
  name: string;
  type: string;
  required: boolean;
  description: string;
}

const selectedToolParams = computed<ToolParamMeta[]>(() => {
  const schema = pgSelectedTool.value?.inputSchema as
    | {
        properties?: Record<
          string,
          { type?: string | string[]; description?: string; items?: { type?: string } }
        >;
        required?: string[];
      }
    | undefined;
  if (!schema || typeof schema !== "object" || !schema.properties) return [];
  const reqSet = new Set(Array.isArray(schema.required) ? schema.required : []);
  return Object.entries(schema.properties).map(([name, prop]) => {
    let typeLabel = Array.isArray(prop?.type) ? prop.type.join(" | ") : prop?.type || "any";
    if (typeLabel === "array" && prop?.items?.type) {
      typeLabel = `${prop.items.type}[]`;
    }
    return {
      name,
      type: typeLabel,
      required: reqSet.has(name),
      description: prop?.description || "",
    };
  });
});

async function openPlayground(srv: ServerRuntimeStatus) {
  let target = srv;
  if (!srv.builtin && srv.state !== "connected") {
    busyServer.value = srv.name;
    try {
      target = await sidecarApi.connectOrRestartServer(srv.name);
      await refreshSnapshot(false);
    } catch (e) {
      showToast(`连接失败: ${String(e)}`);
      busyServer.value = null;
      return;
    }
    busyServer.value = null;
  }
  pgServer.value = target;
  pgSelectedTool.value = target.tools[0] ?? null;
  showPlayground.value = true;
}

function selectPlaygroundTool(t: McpToolSchema) {
  pgSelectedTool.value = t;
}

async function handleStopDevServer(ds: DevServerInfo) {
  try {
    await sidecarApi.stopDevServer(ds.id);
    if (activeLogServerId.value === ds.id) activeLogServerId.value = null;
    await refreshSnapshot(false);
    showToast(`已终止 ${ds.id}`);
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
    await refreshSnapshot(false);
    showToast(`已清理 ${list.length} 个驻留进程`);
  } catch (e) {
    showToast(`停止失败: ${String(e)}`);
  }
}

async function inspectDevLogs(ds: DevServerInfo) {
  if (activeLogServerId.value === ds.id) {
    activeLogServerId.value = null;
    return;
  }
  activeLogServerId.value = ds.id;
  devLogLines.value = await sidecarApi.getDevServerLogs(ds.id, devOnlyErrors.value);
}

async function handleOpenDevUrl(url: string) {
  try {
    await sidecarApi.openExternalUrl(url);
  } catch (e) {
    showToast(`打开失败: ${String(e)}`);
  }
}

async function handleClearLogs() {
  await sidecarApi.clearCallLogs();
  expandedLogs.value = {};
  await refreshSnapshot(false);
}

async function handleToggleGeneralSetting(
  key: "launchAtLogin" | "minimizeToTray",
  enabled: boolean,
  label: string
) {
  if (!snapshot.value) return;
  const next: SidecarSettings = JSON.parse(JSON.stringify(snapshot.value.settings));
  next[key] = enabled;
  savingSettingKey.value = key;
  try {
    const saved = await sidecarApi.updateSettings(next);
    snapshot.value.settings = saved;
    showToast(`${label}已${saved[key] ? "开启" : "关闭"}`);
  } catch (e) {
    await refreshSnapshot(false);
    showToast(`设置失败: ${String(e)}`);
  } finally {
    savingSettingKey.value = null;
  }
}

async function handleToggleProxyEnabled(enabled: boolean) {
  if (!snapshot.value) return;
  const next: SidecarSettings = JSON.parse(JSON.stringify(snapshot.value.settings));
  next.proxy.enabled = enabled;
  savingSettingKey.value = "proxyEnabled";
  try {
    const saved = await sidecarApi.updateSettings(next);
    snapshot.value.settings = saved;
    showToast(`本地代理已${saved.proxy.enabled ? "开启" : "关闭"}`);
  } catch (e) {
    await refreshSnapshot(false);
    showToast(`切换失败: ${String(e)}`);
  } finally {
    savingSettingKey.value = null;
  }
}

function toggleProxyEditor() {
  if (proxyExpanded.value) {
    if (snapshot.value) syncProxyDraft(snapshot.value.settings);
    proxyExpanded.value = false;
  } else {
    if (snapshot.value) syncProxyDraft(snapshot.value.settings);
    proxyExpanded.value = true;
  }
}

async function handleSaveProxyConfig() {
  if (!snapshot.value) return;
  const cleanHost = proxyDraft.host.trim();
  const cleanPort = Number(proxyDraft.port);
  if (!cleanHost) {
    showToast("请输入代理地址");
    return;
  }
  if (!Number.isInteger(cleanPort) || cleanPort < 1 || cleanPort > 65535) {
    showToast("端口号需在 1 ~ 65535 之间");
    return;
  }
  const next: SidecarSettings = JSON.parse(JSON.stringify(snapshot.value.settings));
  next.proxy.host = cleanHost;
  next.proxy.port = cleanPort;
  next.proxy.scheme = proxyDraft.scheme;
  next.proxy.bypassDomains = parseBypassDomains(proxyDraft.bypassText);
  savingSettingKey.value = "proxySave";
  try {
    const saved = await sidecarApi.updateSettings(next);
    snapshot.value.settings = saved;
    syncProxyDraft(saved);
    proxyExpanded.value = false;
    showToast("代理配置已保存");
  } catch (e) {
    showToast(`保存失败: ${String(e)}`);
  } finally {
    savingSettingKey.value = null;
  }
}

async function handleRescanToolchains() {
  try {
    const found = await sidecarApi.rescanToolchains();
    if (snapshot.value) snapshot.value.discoveredToolchains = found;
    showToast("工具链已刷新");
  } catch (e) {
    showToast(`扫描失败: ${String(e)}`);
  }
}

async function handleInjectBridge() {
  try {
    const res = await sidecarApi.injectSandboxBridges();
    if (snapshot.value) snapshot.value.bridges = res;
    showToast(`已更新 ${res.length} 个沙箱桥接`);
  } catch (e) {
    showToast(`注入失败: ${String(e)}`);
  }
}

async function handleCopySkillPrompt() {
  try {
    const prompt = await sidecarApi.getSkillBootstrapPrompt();
    await navigator.clipboard.writeText(prompt);
    copiedSkill.value = true;
    window.setTimeout(() => {
      copiedSkill.value = false;
    }, 2200);
    showToast("已复制 Skill 指令，直接发给 Gemini 即可");
  } catch (e) {
    showToast(`复制失败: ${String(e)}`);
  }
}

function formatCheckTimestamp(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

async function handleCheckUpdate(silent = false) {
  if (checkingUpdate.value || installingUpdate.value) return;
  checkingUpdate.value = true;
  lastUpdateCheckMs = Date.now();
  try {
    const res = await sidecarApi.checkAppUpdate();
    updateStatus.value = res;
    if (!silent) {
      if (res.hasUpdate) {
        showToast(`发现新版本 v${res.latestVersion}`);
      } else {
        showToast(res.statusMessage || "当前已是最新版本");
      }
    }
  } catch (e) {
    if (!silent) showToast(String(e));
  } finally {
    const doneAt = Date.now();
    lastUpdateCheckMs = doneAt;
    lastUpdateCheckedAt.value = doneAt;
    localStorage.setItem(LAST_UPDATE_CHECK_KEY, String(doneAt));
    checkingUpdate.value = false;
  }
}

async function handleInstallOrOpenUpdate() {
  if (!updateStatus.value?.hasUpdate) return;
  if (!updateStatus.value.canSilentInstall) {
    await sidecarApi.openReleasePage();
    return;
  }
  installingUpdate.value = true;
  updateProgress.value = 0;
  try {
    await sidecarApi.installAppUpdate();
  } catch (e) {
    installingUpdate.value = false;
    showToast(`${String(e)}，已打开下载页`);
    await sidecarApi.openReleasePage();
  }
}

function openGDriveModal() {
  gdriveJsonInput.value = "";
  gdriveClientSecretInput.value = "";
  showGDriveModal.value = true;
}

async function handleSaveAndAuthorizeGDrive() {
  if (gdriveAuthorizing.value) return;
  try {
    if (gdriveJsonInput.value.trim()) {
      await sidecarApi.configureGDriveClient(
        gdriveJsonInput.value,
        gdriveClientSecretInput.value || undefined
      );
    } else if (!snapshot.value?.gdrive.configured) {
      showToast("请先粘贴 OAuth JSON 或填写 Client ID");
      return;
    }
    gdriveAuthorizing.value = true;
    showToast("请在弹出的浏览器页面完成 Google Drive 授权...");
    const status = await sidecarApi.authorizeGDrive();
    if (snapshot.value) snapshot.value.gdrive = status;
    showGDriveModal.value = false;
    showToast(
      status.userEmail ? `已绑定 ${status.userEmail}` : "Google Drive 授权成功"
    );
  } catch (e) {
    showToast(String(e));
  } finally {
    gdriveAuthorizing.value = false;
  }
}

async function handleDisconnectGDrive() {
  try {
    const status = await sidecarApi.disconnectGDrive();
    if (snapshot.value) snapshot.value.gdrive = status;
    showToast("已断开 Google Drive 绑定");
  } catch (e) {
    showToast(`断开失败: ${String(e)}`);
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
    <!-- Slim Navigation Drawer -->
    <aside class="m3-drawer">
      <div class="drawer-top">
        <div class="drawer-brand">
          <div class="spark-logo" aria-hidden="true">
            <img src="/icon.svg" alt="" width="32" height="32" class="spark-logo-img" />
          </div>
          <span class="brand-name">Sidecar</span>
        </div>

        <button
          class="btn-icon theme-btn"
          :title="themeMode === 'light' ? '切换至深色主题' : '切换至明亮主题'"
          @click="toggleTheme"
        >
          <svg
            v-if="themeMode === 'light'"
            width="17"
            height="17"
            viewBox="0 0 24 24"
            fill="currentColor"
          >
            <path
              d="M12 3a9 9 0 109 9c0-.46-.04-.92-.1-1.36a5.389 5.389 0 01-4.4 2.26 5.403 5.403 0 01-3.14-9.8c-.44-.06-.9-.1-1.36-.1z"
            />
          </svg>
          <svg v-else width="17" height="17" viewBox="0 0 24 24" fill="currentColor">
            <path
              d="M6.76 4.84l-1.8-1.79-1.41 1.41 1.79 1.79 1.42-1.41zM4 10.5H1v2h3v-2zm9-9.95h-2V3.5h2V.55zm7.45 3.91l-1.41-1.41-1.79 1.79 1.41 1.41 1.79-1.79zm-3.21 13.7l1.79 1.8 1.41-1.41-1.8-1.79-1.4 1.4zM20 10.5v2h3v-2h-3zm-8-5c-3.31 0-6 2.69-6 6s2.69 6 6 6 6-2.69 6-6-2.69-6-6-6zm-1 16.95h2V19.5h-2v2.95zm-7.45-3.91l1.41 1.41 1.79-1.8-1.41-1.41-1.79 1.8z"
            />
          </svg>
        </button>
      </div>

      <nav class="drawer-nav">
        <button
          :class="['drawer-item', { active: activeTab === 'servers' }]"
          @click="activeTab = 'servers'"
        >
          <span class="item-lead">
            <svg width="19" height="19" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M20.5 11H19V7c0-1.1-.9-2-2-2h-4V3.5C13 2.12 11.88 1 10.5 1S8 2.12 8 3.5V5H4c-1.1 0-1.99.9-1.99 2v3.8H3.5c1.49 0 2.7 1.21 2.7 2.7s-1.21 2.7-2.7 2.7H2V20c0 1.1.9 2 2 2h3.8v-1.5c0-1.49 1.21-2.7 2.7-2.7 1.49 0 2.7 1.21 2.7 2.7V22H17c1.1 0 2-.9 2-2v-4h1.5c1.38 0 2.5-1.12 2.5-2.5S21.88 11 20.5 11z"
              />
            </svg>
            <span>MCP 服务</span>
          </span>
          <span class="drawer-badge">{{ connectedCount }}</span>
        </button>

        <button
          :class="['drawer-item', { active: activeTab === 'devservers' }]"
          @click="activeTab = 'devservers'"
        >
          <span class="item-lead">
            <svg width="19" height="19" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M20 4H4c-1.11 0-2 .9-2 2v12c0 1.1.89 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2zm0 14H4V8h16v10zm-10-1h6v-2h-6v2zm-3.5-3.5L9.09 11 6.5 8.41 5.09 9.82 7.67 12.4 5.09 15l1.41 1.41 2.59-2.59z"
              />
            </svg>
            <span>驻留进程</span>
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
            <svg width="19" height="19" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M3.5 18.49l6-6.01 4 4L22 6.92l-1.41-1.41-7.09 7.97-4-4L2 16.99z"
              />
            </svg>
            <span>调用记录</span>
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
            <svg width="19" height="19" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 00.12-.61l-1.92-3.32a.488.488 0 00-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.484.484 0 00-.48-.41h-3.84c-.24 0-.43.17-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96c-.22-.08-.47 0-.59.22L2.74 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 00-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61l-2.01-1.58zM12 15.6c-1.98 0-3.6-1.62-3.6-3.6s1.62-3.6 3.6-3.6 3.6 1.62 3.6 3.6-1.62 3.6-3.6 3.6z"
              />
            </svg>
            <span>偏好设置</span>
          </span>
          <span v-if="updateStatus?.hasUpdate" class="drawer-badge active-pill">NEW</span>
        </button>

        <button
          :class="['drawer-item', { active: activeTab === 'guide' }]"
          @click="activeTab = 'guide'"
        >
          <span class="item-lead">
            <svg width="19" height="19" viewBox="0 0 24 24" fill="currentColor">
              <path
                d="M19 9l1.25-2.75L23 5l-2.75-1.25L19 1l-1.25 2.75L15 5l2.75 1.25L19 9zm-7.5.5L9 4 6.5 9.5 1 12l5.5 2.5L9 20l2.5-5.5L17 12l-5.5-2.5zM19 15l-1.25 2.75L15 19l2.75 1.25L19 23l1.25-2.75L23 19l-2.75-1.25L19 15z"
              />
            </svg>
            <span>如何开始</span>
          </span>
        </button>
      </nav>
    </aside>

    <!-- Workspace Canvas -->
    <main class="m3-workspace">
      <div class="workspace-scroll">
        <!-- TAB 1: MCP SERVERS -->
        <section v-if="activeTab === 'servers'" class="pane">
          <header class="top-app-bar">
            <h1 class="gradient-heading">MCP 服务</h1>
            <div class="bar-actions">
              <button class="btn-tonal" @click="openImportModal">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M19 9h-4V3H9v6H5l7 7 7-7zM5 18v2h14v-2H5z" />
                </svg>
                <span>导入</span>
              </button>
              <button class="btn-filled" @click="openAddServerModal()">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2z" />
                </svg>
                <span>添加</span>
              </button>
            </div>
          </header>

          <!-- Built-in Core: Compact Single-Row Tiles -->
          <div class="section-label">内置引擎</div>
          <div class="core-grid">
            <div
              v-for="b in builtinServers"
              :key="b.name"
              :class="['m3-card', 'core-tile', { muted: !b.enabled }]"
              :title="b.summaryTarget"
            >
              <div class="tile-left" @click="b.enabled && openPlayground(b)">
                <div :class="['icon-squircle', 'sm', coreHueClass(b.name)]">
                  <svg
                    v-if="b.name === 'core-git'"
                    width="16"
                    height="16"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                  >
                    <path
                      d="M17 12c-1.1 0-2 .9-2 2 0 .74.4 1.38 1 1.72V17c0 1.1-.9 2-2 2h-4v-4.28c.6-.35 1-.98 1-1.72 0-1.1-.9-2-2-2V7.72c.6-.35 1-.98 1-1.72 0-1.1-.9-2-2-2s-2 .9-2 2c0 .74.4 1.38 1 1.72v8.56c-.6.35-1 .98-1 1.72 0 1.1.9 2 2 2s2-.9 2-2c0-.38-.11-.73-.29-1.03L10 21h4c2.21 0 4-1.79 4-4v-1.28c.6-.35 1-.98 1-1.72 0-1.1-.9-2-2-2z"
                    />
                  </svg>
                  <svg
                    v-else-if="b.name === 'core-devserver'"
                    width="16"
                    height="16"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                  >
                    <path
                      d="M20 4H4a2 2 0 00-2 2v12a2 2 0 002 2h16a2 2 0 002-2V6a2 2 0 00-2-2zm0 14H4V8h16v10zm-10-1h6v-2h-6v2zm-3.5-3.5L9.09 11 6.5 8.41 5.09 9.82 7.67 12.4 5.09 15l1.41 1.41 2.59-2.59z"
                    />
                  </svg>
                  <svg
                    v-else-if="b.name === 'core-window'"
                    width="16"
                    height="16"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                  >
                    <path
                      d="M19 4H5a2 2 0 00-2 2v12a2 2 0 002 2h14a2 2 0 002-2V6a2 2 0 00-2-2zm0 14H5V8h14v10zm-7-8a3 3 0 100 6 3 3 0 000-6z"
                    />
                  </svg>
                  <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M19.35 10.04A7.49 7.49 0 0012 4C9.11 4 6.6 5.64 5.35 8.04A5.994 5.994 0 000 14c0 3.31 2.69 6 6 6h13c2.76 0 5-2.24 5-5 0-2.64-2.05-4.78-4.65-4.96zM17 13l-5 5-5-5h3V9h4v4h3z"
                    />
                  </svg>
                </div>
                <div class="tile-meta">
                  <div class="tile-title">{{ coreShortTitle(b.name) }}</div>
                </div>
              </div>

              <div class="tile-right">
                <button
                  class="btn-icon sm"
                  :disabled="!b.enabled"
                  title="查看工具方法"
                  @click="openPlayground(b)"
                >
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M11 7h2v2h-2zm0 4h2v6h-2zm1-9C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.41 0-8-3.59-8-8s3.59-8 8-8 8 3.59 8 8-3.59 8-8 8z"
                    />
                  </svg>
                </button>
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
            </div>
          </div>

          <!-- External MCP Servers -->
          <div class="section-label" style="margin-top: 22px">
            外部服务
            <span v-if="externalServers.length > 0" class="count-inline">
              {{ externalServers.length }}
            </span>
          </div>

          <div v-if="externalServers.length === 0" class="m3-empty">
            <div class="icon-squircle hue-violet empty-icon">
              <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor">
                <path
                  d="M20.5 11H19V7c0-1.1-.9-2-2-2h-4V3.5C13 2.12 11.88 1 10.5 1S8 2.12 8 3.5V5H4c-1.1 0-1.99.9-1.99 2v3.8H3.5c1.49 0 2.7 1.21 2.7 2.7s-1.21 2.7-2.7 2.7H2V20c0 1.1.9 2 2 2h3.8v-1.5c0-1.49 1.21-2.7 2.7-2.7 1.49 0 2.7 1.21 2.7 2.7V22H17c1.1 0 2-.9 2-2v-4h1.5c1.38 0 2.5-1.12 2.5-2.5S21.88 11 20.5 11z"
                />
              </svg>
            </div>
            <div class="empty-title">暂无外部服务</div>
            <button class="btn-tonal" style="margin-top: 12px" @click="openImportModal">
              扫描本机配置
            </button>
          </div>

          <div v-else class="stack-list">
            <div
              v-for="srv in externalServers"
              :key="srv.name"
              :class="['m3-card', 'server-row', { muted: !srv.enabled }]"
            >
              <div class="server-main">
                <div class="server-lead">
                  <div
                    :class="[
                      'icon-squircle',
                      'sm',
                      srv.transport === 'streamable-http' ? 'hue-cyan' : 'hue-violet',
                    ]"
                  >
                    <svg
                      v-if="srv.transport === 'streamable-http'"
                      width="16"
                      height="16"
                      viewBox="0 0 24 24"
                      fill="currentColor"
                    >
                      <path
                        d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39z"
                      />
                    </svg>
                    <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                      <path
                        d="M9.4 16.6L4.8 12l4.6-4.6L8 6l-6 6 6 6 1.4-1.4zm5.2 0l4.6-4.6-4.6-4.6L16 6l6 6-6 6-1.4-1.4z"
                      />
                    </svg>
                  </div>

                  <div class="server-info">
                    <div class="title-cluster">
                      <span
                        :class="['status-dot', `dot-${srv.state}`]"
                        :title="stateLabel(srv.state) + (srv.pid ? ` · PID ${srv.pid}` : '')"
                      ></span>
                      <span class="card-title">{{ srv.name }}</span>
                      <span class="meta-tag mono">
                        {{ srv.transport === "streamable-http" ? "HTTP" : "stdio" }}
                      </span>
                      <span v-if="srv.toolCount > 0" class="meta-tag">
                        {{ srv.toolCount }} tools
                      </span>
                    </div>
                  </div>
                </div>

                <div class="server-actions">
                  <button
                    type="button"
                    :class="['proxy-chip', { active: srv.useProxy }]"
                    title="通过本地代理路由该服务"
                    @click="handleToggleProxy(srv, !srv.useProxy)"
                  >
                    <span>代理</span>
                  </button>

                  <button
                    class="btn-icon sm"
                    :disabled="!srv.enabled || busyServer === srv.name"
                    :title="srv.state === 'connected' ? '重新连接' : '立即连接'"
                    @click="handleConnectOrRestart(srv)"
                  >
                    <svg
                      :class="{ spin: busyServer === srv.name }"
                      width="16"
                      height="16"
                      viewBox="0 0 24 24"
                      fill="currentColor"
                    >
                      <path
                        d="M17.65 6.35A7.958 7.958 0 0012 4c-4.42 0-7.99 3.58-7.99 8s3.57 8 7.99 8c3.73 0 6.84-2.55 7.73-6h-2.08A5.99 5.99 0 0112 18c-3.31 0-6-2.69-6-6s2.69-6 6-6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z"
                      />
                    </svg>
                  </button>

                  <button
                    class="btn-icon sm"
                    :disabled="!srv.enabled"
                    title="查看工具方法"
                    @click="openPlayground(srv)"
                  >
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                      <path
                        d="M11 7h2v2h-2zm0 4h2v6h-2zm1-9C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.41 0-8-3.59-8-8s3.59-8 8-8 8 3.59 8 8-3.59 8-8 8z"
                      />
                    </svg>
                  </button>

                  <button class="btn-icon sm" title="编辑" @click="openAddServerModal(srv)">
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                      <path
                        d="M3 17.25V21h3.75L17.81 9.94l-3.75-3.75L3 17.25zM20.71 7.04a.996.996 0 000-1.41l-2.34-2.34a.996.996 0 00-1.41 0l-1.83 1.83 3.75 3.75 1.83-1.83z"
                      />
                    </svg>
                  </button>

                  <button
                    class="btn-icon sm danger"
                    title="移除"
                    @click="handleDeleteServer(srv.name)"
                  >
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                      <path
                        d="M6 19c0 1.1.9 2 2 2h8c1.1 0 2-.9 2-2V7H6v12zM19 4h-3.5l-1-1h-5l-1 1H5v2h14V4z"
                      />
                    </svg>
                  </button>

                  <label class="m3-switch" style="margin-left: 2px">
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

              <div v-if="srv.lastError" class="error-callout mono">
                {{ srv.lastError }}
              </div>

              <details v-if="srv.stderrTail.length > 0" class="stderr-drawer">
                <summary>stderr ({{ srv.stderrTail.length }})</summary>
                <pre class="code-surface">{{ srv.stderrTail.join("\n") }}</pre>
              </details>
            </div>
          </div>
        </section>

        <!-- TAB 2: DEV SERVERS -->
        <section v-if="activeTab === 'devservers'" class="pane">
          <header class="top-app-bar">
            <h1 class="gradient-heading">驻留进程</h1>
            <button
              v-if="(snapshot?.devServers.length ?? 0) > 0"
              class="btn-danger"
              @click="handleStopAllDevServers"
            >
              <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor">
                <path d="M6 6h12v12H6z" />
              </svg>
              <span>全部停止</span>
            </button>
          </header>

          <div v-if="(snapshot?.devServers.length ?? 0) === 0" class="m3-empty">
            <div class="icon-squircle hue-emerald empty-icon">
              <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor">
                <path
                  d="M20 4H4c-1.11 0-2 .9-2 2v12c0 1.1.89 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2zm0 14H4V8h16v10z"
                />
              </svg>
            </div>
            <div class="empty-title">当前无驻留进程</div>
            <div class="empty-hint">由 Gemini 在对话中按需启动与回收</div>
          </div>

          <div v-else class="stack-list">
            <div v-for="ds in snapshot?.devServers" :key="ds.id" class="m3-card server-row">
              <div class="server-main">
                <div class="server-lead">
                  <div class="icon-squircle sm hue-emerald">
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                      <path
                        d="M20 4H4a2 2 0 00-2 2v12a2 2 0 002 2h16a2 2 0 002-2V6a2 2 0 00-2-2zm0 14H4V8h16v10z"
                      />
                    </svg>
                  </div>
                  <div class="server-info">
                    <div class="title-cluster">
                      <span class="status-dot dot-connected"></span>
                      <span class="card-title">{{ ds.id }}</span>
                      <span class="meta-tag mono">{{ ds.commandLabel }}</span>
                      <button
                        v-if="ds.detectedUrl"
                        type="button"
                        class="chip chip-pill chip-connected chip-link mono"
                        title="在默认浏览器中打开"
                        @click="handleOpenDevUrl(ds.detectedUrl)"
                      >
                        <span>{{ ds.detectedUrl }}</span>
                        <span aria-hidden="true">↗</span>
                      </button>
                      <span v-if="ds.errorCount > 0" class="chip chip-pill chip-error">
                        {{ ds.errorCount }} err
                      </span>
                    </div>
                    <div class="target-ellipsis mono" :title="ds.projectDir">
                      {{ ds.projectDir }}
                    </div>
                  </div>
                </div>

                <div class="server-actions">
                  <button
                    :class="['proxy-chip', { active: activeLogServerId === ds.id }]"
                    @click="inspectDevLogs(ds)"
                  >
                    日志
                  </button>
                  <button
                    class="btn-icon sm danger"
                    title="终止整棵进程树"
                    @click="handleStopDevServer(ds)"
                  >
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                      <path d="M6 6h12v12H6z" />
                    </svg>
                  </button>
                </div>
              </div>
            </div>
          </div>

          <div v-if="activeLogServerId" class="m3-card" style="margin-top: 14px">
            <div class="card-header" style="margin-bottom: 8px">
              <span class="card-title mono">{{ activeLogServerId }}</span>
              <button
                type="button"
                :class="['proxy-chip', { active: devOnlyErrors }]"
                @click="
                  devOnlyErrors = !devOnlyErrors;
                  sidecarApi
                    .getDevServerLogs(activeLogServerId!, devOnlyErrors)
                    .then((r) => (devLogLines = r));
                "
              >
                仅错误
              </button>
            </div>
            <pre class="code-surface">{{ devLogLines.join("\n") || "(无输出)" }}</pre>
          </div>
        </section>

        <!-- TAB 3: CALL LOGS (Compact Single-Line Collapsible Feed) -->
        <section v-if="activeTab === 'inspector'" class="pane">
          <header class="top-app-bar">
            <h1 class="gradient-heading">调用记录</h1>
            <button
              v-if="(snapshot?.callLogs.length ?? 0) > 0"
              @click="handleClearLogs"
            >
              清空
            </button>
          </header>

          <div v-if="(snapshot?.callLogs.length ?? 0) === 0" class="m3-empty">
            <div class="icon-squircle hue-blue empty-icon">
              <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor">
                <path
                  d="M3.5 18.49l6-6.01 4 4L22 6.92l-1.41-1.41-7.09 7.97-4-4L2 16.99z"
                />
              </svg>
            </div>
            <div class="empty-title">暂无调用记录</div>
          </div>

          <div v-else class="log-feed">
            <div
              v-for="log in (snapshot?.callLogs as CallLogEntry[])"
              :key="log.id"
              class="log-item"
            >
              <button class="log-summary" @click="toggleLogDetail(log.id)">
                <span class="log-left">
                  <span
                    :class="['status-dot', log.ok ? 'dot-connected' : 'dot-error']"
                  ></span>
                  <span class="log-target mono">{{ log.server }} / {{ log.tool }}</span>
                  <span v-if="log.spilledFiles.length > 0" class="meta-tag">
                    附件 {{ log.spilledFiles.length }}
                  </span>
                </span>
                <span class="log-right mono">
                  <span class="log-dur">{{ log.durationMs }}ms</span>
                  <span class="log-time">{{ formatTime(log.timestamp) }}</span>
                  <svg
                    :class="['chevron', { open: expandedLogs[log.id] }]"
                    width="16"
                    height="16"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                  >
                    <path d="M7.41 8.59L12 13.17l4.59-4.58L18 10l-6 6-6-6 1.41-1.41z" />
                  </svg>
                </span>
              </button>

              <div v-if="expandedLogs[log.id]" class="log-detail">
                <div class="inspector-args mono">{{ log.argsPreview }}</div>
                <pre class="code-surface compact">{{ log.responsePreview }}</pre>
                <div v-if="log.spilledFiles.length > 0" class="spill-chip mono">
                  {{ log.spilledFiles.join(", ") }}
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- TAB 4: PREFERENCES -->
        <section v-if="activeTab === 'bridge' && snapshot" class="pane">
          <header class="top-app-bar">
            <h1 class="gradient-heading">偏好设置</h1>
          </header>

          <!-- Card 1: General Lifecycle Switches (Instant Save) -->
          <div class="m3-card setting-section">
            <div class="card-header" style="margin-bottom: 10px">
              <div class="title-cluster">
                <div class="icon-squircle sm hue-emerald">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M13 3h-2v10h2V3zm4.83 2.17l-1.42 1.42A6.92 6.92 0 0119 12c0 3.87-3.13 7-7 7s-7-3.13-7-7c0-2.05.88-3.9 2.29-5.18l-1.42-1.42A8.962 8.962 0 003 12c0 4.97 4.03 9 9 9s9-4.03 9-9c0-2.74-1.23-5.18-3.17-6.83z"
                    />
                  </svg>
                </div>
                <span class="card-title">常规启动</span>
              </div>
            </div>

            <div class="general-switch-grid">
              <div class="general-switch-tile">
                <span class="general-switch-label">开机静默自启</span>
                <label class="m3-switch">
                  <input
                    type="checkbox"
                    :checked="snapshot.settings.launchAtLogin"
                    :disabled="savingSettingKey === 'launchAtLogin'"
                    @change="
                      handleToggleGeneralSetting(
                        'launchAtLogin',
                        ($event.target as HTMLInputElement).checked,
                        '开机静默自启'
                      )
                    "
                  />
                  <span class="m3-switch-track"></span>
                  <span class="m3-switch-thumb"></span>
                </label>
              </div>

              <div class="general-switch-tile">
                <span class="general-switch-label">关闭驻留托盘</span>
                <label class="m3-switch">
                  <input
                    type="checkbox"
                    :checked="snapshot.settings.minimizeToTray"
                    :disabled="savingSettingKey === 'minimizeToTray'"
                    @change="
                      handleToggleGeneralSetting(
                        'minimizeToTray',
                        ($event.target as HTMLInputElement).checked,
                        '关闭驻留托盘'
                      )
                    "
                  />
                  <span class="m3-switch-track"></span>
                  <span class="m3-switch-thumb"></span>
                </label>
              </div>
            </div>
          </div>

          <!-- Card 2: Sandbox Bridge (Single-Row Compact) -->
          <div class="m3-card setting-section">
            <div class="card-header">
              <div class="title-cluster">
                <div class="icon-squircle sm hue-violet">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M17 7h-4v2h4c1.65 0 3 1.35 3 3s-1.35 3-3 3h-4v2h4c2.76 0 5-2.24 5-5s-2.24-5-5-5zm-6 8H7c-1.65 0-3-1.35-3-3s1.35-3 3-3h4V7H7c-2.76 0-5 2.24-5 5s2.24 5 5 5h4v-2zm-3-4h8v2H8z"
                    />
                  </svg>
                </div>
                <span class="card-title">沙箱桥接</span>
                <span
                  v-for="b in snapshot.bridges"
                  :key="b.userId"
                  class="chip chip-pill mono"
                  :class="b.installed ? 'chip-connected' : 'chip-idle'"
                  :title="b.scriptPath"
                >
                  <span
                    :class="['status-dot', b.installed ? 'dot-connected' : 'dot-idle']"
                  ></span>
                  {{ b.userId }}
                </span>
              </div>
              <div class="bar-actions">
                <button @click="handleInjectBridge">刷新桥接</button>
              </div>
            </div>
          </div>

          <!-- Card 3: Google Drive Private Staging (Single-Row Compact) -->
          <div class="m3-card setting-section">
            <div class="card-header">
              <div class="title-cluster">
                <div class="icon-squircle sm hue-coral">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M19.35 10.04A7.49 7.49 0 0012 4C9.11 4 6.6 5.64 5.35 8.04A5.994 5.994 0 000 14c0 3.31 2.69 6 6 6h13c2.76 0 5-2.24 5-5 0-2.64-2.05-4.78-4.65-4.96zM17 13l-5 5-5-5h3V9h4v4h3z"
                    />
                  </svg>
                </div>
                <span class="card-title">云盘中转</span>
                <button
                  type="button"
                  class="help-icon-btn"
                  title="查看用途与分步配置说明"
                  @click="showGDriveHelpModal = true"
                >
                  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M11 18h2v-2h-2v2zm1-16C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.41 0-8-3.59-8-8s3.59-8 8-8 8 3.59 8 8-3.59 8-8 8zm0-14c-2.21 0-4 1.79-4 4h2c0-1.1.9-2 2-2s2 .9 2 2c0 2-3 1.75-3 5h2c0-2.25 3-2.5 3-5 0-2.21-1.79-4-4-4z"
                    />
                  </svg>
                </button>
                <span
                  v-if="snapshot.gdrive.authorized"
                  class="chip chip-pill chip-connected mono"
                >
                  <span class="status-dot dot-connected"></span>
                  {{ snapshot.gdrive.userEmail || "已授权" }}
                </span>
                <span v-else class="meta-tag">
                  {{ snapshot.gdrive.configured ? "待浏览器授权" : "未绑定" }}
                </span>
              </div>
              <div class="bar-actions">
                <button
                  v-if="snapshot.gdrive.authorized"
                  @click="openGDriveModal"
                >
                  换绑
                </button>
                <button
                  v-if="snapshot.gdrive.authorized || snapshot.gdrive.configured"
                  @click="handleDisconnectGDrive"
                >
                  解绑
                </button>
                <button
                  v-if="!snapshot.gdrive.authorized"
                  class="btn-tonal"
                  @click="openGDriveModal"
                >
                  {{ snapshot.gdrive.configured ? "去授权" : "绑定账号" }}
                </button>
              </div>
            </div>
          </div>

          <!-- Card 4: Local Proxy (Collapsed Single-Row by Default + Expandable via Edit Button) -->
          <div class="m3-card setting-section">
            <div
              class="card-header"
              :style="proxyExpanded ? 'margin-bottom: 14px' : ''"
            >
              <div class="title-cluster">
                <div class="icon-squircle sm hue-blue">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93z"
                    />
                  </svg>
                </div>
                <span class="card-title">本地代理</span>
                <span class="meta-tag mono">
                  {{ snapshot.settings.proxy.host }}:{{ snapshot.settings.proxy.port }}
                </span>
              </div>

              <div class="bar-actions">
                <button
                  v-if="proxyExpanded && isProxyDirty"
                  type="button"
                  class="btn-filled"
                  :disabled="savingSettingKey === 'proxySave'"
                  @click="handleSaveProxyConfig"
                >
                  <span>{{ savingSettingKey === "proxySave" ? "保存中..." : "保存" }}</span>
                </button>
                <button type="button" @click="toggleProxyEditor">
                  <span>{{ proxyExpanded ? (isProxyDirty ? "取消" : "收起") : "编辑" }}</span>
                </button>
                <label class="m3-switch" style="margin-left: 2px">
                  <input
                    type="checkbox"
                    :checked="snapshot.settings.proxy.enabled"
                    :disabled="savingSettingKey === 'proxyEnabled'"
                    @change="
                      handleToggleProxyEnabled(
                        ($event.target as HTMLInputElement).checked
                      )
                    "
                  />
                  <span class="m3-switch-track"></span>
                  <span class="m3-switch-thumb"></span>
                </label>
              </div>
            </div>

            <div v-if="proxyExpanded" class="proxy-fields">
              <div class="form-grid-3">
                <div>
                  <label class="m3-label">地址</label>
                  <input
                    v-model="proxyDraft.host"
                    class="mono"
                    @keydown.enter="isProxyDirty && handleSaveProxyConfig()"
                  />
                </div>
                <div>
                  <label class="m3-label">端口</label>
                  <input
                    type="number"
                    v-model.number="proxyDraft.port"
                    class="mono"
                    @keydown.enter="isProxyDirty && handleSaveProxyConfig()"
                  />
                </div>
                <div>
                  <label class="m3-label">协议</label>
                  <select v-model="proxyDraft.scheme">
                    <option value="auto">自动协商</option>
                    <option value="socks5h">SOCKS5h</option>
                    <option value="http">HTTP</option>
                  </select>
                </div>
              </div>

              <div style="margin-top: 12px">
                <label class="m3-label">直连白名单</label>
                <input
                  v-model="proxyDraft.bypassText"
                  placeholder="localhost, 127.0.0.1, *.local, 192.168.*"
                  class="mono"
                  @keydown.enter="isProxyDirty && handleSaveProxyConfig()"
                />
              </div>
            </div>
          </div>

          <!-- Card 3: Host Toolchains (Single-Row Status Pills with Tooltip Paths) -->
          <div class="m3-card setting-section">
            <div class="card-header">
              <div class="title-cluster">
                <div class="icon-squircle sm hue-emerald">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M22.7 19l-9.1-9.1c.9-2.3.4-5-1.5-6.9-2-2-5-2.4-7.4-1.3L9 6 6 9 1.6 4.7C.4 7.1.9 10.1 2.9 12.1c1.9 1.9 4.6 2.4 6.9 1.5l9.1 9.1c.4.4 1 .4 1.4 0l2.3-2.3c.5-.4.5-1.1.1-1.4z"
                    />
                  </svg>
                </div>
                <span class="card-title">本机环境</span>
                <div class="tc-pills">
                  <span
                    v-for="tc in toolchainItems"
                    :key="tc.key"
                    :class="['tc-pill', 'mono', { ok: !!tc.path }]"
                    :title="tc.path || '未检测到'"
                  >
                    <span
                      :class="['status-dot', tc.path ? 'dot-connected' : 'dot-disabled']"
                    ></span>
                    {{ tc.key }}
                  </span>
                </div>
              </div>

              <button class="btn-icon sm" title="重新扫描环境" @click="handleRescanToolchains">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                  <path
                    d="M17.65 6.35A7.958 7.958 0 0012 4c-4.42 0-7.99 3.58-7.99 8s3.57 8 7.99 8c3.73 0 6.84-2.55 7.73-6h-2.08A5.99 5.99 0 0112 18c-3.31 0-6-2.69-6-6s2.69-6 6-6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z"
                  />
                </svg>
              </button>
            </div>
          </div>

          <!-- Card 4: Version & GitHub Release Auto-Update (Single-Row Compact) -->
          <div class="m3-card setting-section">
            <div class="card-header">
              <div class="title-cluster">
                <div class="icon-squircle sm hue-cyan">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                    <path
                      d="M12 16.5l4-4h-3v-9h-2v9H8l4 4zm9-13h-6v1.99h6v14.03H3V5.49h6V3.5H3c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h18c1.1 0 2-.9 2-2v-14c0-1.1-.9-2-2-2z"
                    />
                  </svg>
                </div>
                <span class="card-title">版本更新</span>
                <span class="meta-tag mono">
                  v{{ updateStatus?.currentVersion || currentAppVersion }}
                </span>
                <span
                  v-if="updateStatus?.hasUpdate"
                  class="chip chip-pill chip-connected mono"
                  :title="updateStatus.notes || ''"
                >
                  <span class="status-dot dot-connected"></span>
                  新版本 v{{ updateStatus.latestVersion }}
                </span>
                <span
                  v-else-if="updateStatus?.statusMessage"
                  class="meta-tag"
                >
                  {{ updateStatus.statusMessage }}
                </span>
                <span
                  v-if="lastUpdateCheckedAt"
                  class="update-checked-at"
                >
                  上次检查 {{ formatCheckTimestamp(lastUpdateCheckedAt) }}
                </span>
              </div>

              <div class="bar-actions">
                <button
                  v-if="updateStatus?.hasUpdate"
                  class="btn-filled"
                  :disabled="installingUpdate"
                  @click="handleInstallOrOpenUpdate"
                >
                  <span>
                    {{
                      installingUpdate
                        ? updateProgress > 0
                          ? `下载中 ${updateProgress}%`
                          : "准备升级..."
                        : updateStatus.canSilentInstall
                        ? `升级至 v${updateStatus.latestVersion}`
                        : "前往下载"
                    }}
                  </span>
                </button>
                <button
                  :disabled="checkingUpdate || installingUpdate"
                  @click="handleCheckUpdate(false)"
                >
                  <span>{{ checkingUpdate ? "检查中..." : "检查更新" }}</span>
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- TAB 5: GETTING STARTED -->
        <section v-if="activeTab === 'guide'" class="pane">
          <header class="top-app-bar">
            <h1 class="gradient-heading">如何开始</h1>
          </header>

          <div class="m3-card guide-card">
            <div class="guide-step">
              <div class="icon-squircle sm hue-blue guide-num">1</div>
              <div class="guide-body">
                <div class="guide-title">复制专属 Skill 指令</div>
                <div class="guide-desc">
                  点击右侧按钮复制初始化指令（桥接脚本已在启动时自动就绪）。
                </div>
              </div>
              <button class="btn-filled" @click="handleCopySkillPrompt">
                <svg
                  v-if="!copiedSkill"
                  width="16"
                  height="16"
                  viewBox="0 0 24 24"
                  fill="currentColor"
                >
                  <path
                    d="M16 1H4c-1.1 0-2 .9-2 2v14h2V3h12V1zm3 4H8c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h11c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2zm0 16H8V7h11v14z"
                  />
                </svg>
                <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M9 16.17L4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z" />
                </svg>
                <span>{{ copiedSkill ? "已复制" : "复制 Skill" }}</span>
              </button>
            </div>

            <div class="guide-divider"></div>

            <div class="guide-step">
              <div class="icon-squircle sm hue-violet guide-num">2</div>
              <div class="guide-body">
                <div class="guide-title">发送给 Gemini 桌面端</div>
                <div class="guide-desc">
                  打开 Windows Gemini 应用新建对话，粘贴并发送刚才复制的内容，让 Gemini 保存该技能（仅首次需执行一次）。
                </div>
              </div>
            </div>

            <div class="guide-divider"></div>

            <div class="guide-step">
              <div class="icon-squircle sm hue-emerald guide-num">3</div>
              <div class="guide-body">
                <div class="guide-title">保持常驻，无感调用</div>
                <div class="guide-desc">
                  后续只要 Sidecar 在托盘运行，你在 Gemini 对话中执行 Git、开发服或外部 MCP 工具都会自动静默完成；在此增删 MCP 服务实时生效，无需再次复制 Skill。
                </div>
              </div>
            </div>
          </div>
        </section>
      </div>
    </main>

    <!-- Snackbar -->
    <transition name="snackbar">
      <div v-if="toastMsg" class="m3-snackbar">
        <span>{{ toastMsg }}</span>
      </div>
    </transition>

    <!-- DIALOG 1: IMPORT -->
    <div v-if="showImportModal" class="m3-scrim" @click.self="showImportModal = false">
      <div class="m3-dialog">
        <div class="dialog-header">
          <h2>导入本机配置</h2>
          <button class="btn-icon sm" @click="showImportModal = false">✕</button>
        </div>

        <div class="dialog-body">
          <div
            v-for="src in importCandidates"
            :key="src.sourceName"
            class="import-card"
          >
            <div class="card-header">
              <span class="card-title" style="font-size: 13.5px">{{ src.sourceName }}</span>
              <span
                :class="[
                  'chip',
                  'chip-pill',
                  src.found ? 'chip-connected' : 'chip-disabled',
                ]"
              >
                {{ src.found ? `${src.servers.length} 项` : "未找到" }}
              </span>
            </div>
            <div class="target-ellipsis mono" :title="src.configPath">
              {{ src.configPath }}
            </div>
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
                <span>{{ srv.name }}</span>
              </label>
            </div>
          </div>
        </div>

        <div class="dialog-footer">
          <label class="check-label" style="padding-bottom: 0">
            <input type="checkbox" class="m3-check" v-model="importOverwrite" />
            <span>覆盖同名</span>
          </label>
          <div class="bar-actions">
            <button @click="showImportModal = false">取消</button>
            <button class="btn-filled" @click="confirmImport">导入</button>
          </div>
        </div>
      </div>
    </div>

    <!-- DIALOG 2: ADD / EDIT SERVER -->
    <div v-if="showServerModal" class="m3-scrim" @click.self="showServerModal = false">
      <div class="m3-dialog">
        <div class="dialog-header">
          <h2>{{ isEditingExisting ? "编辑服务" : "添加服务" }}</h2>
          <div class="bar-actions">
            <button
              type="button"
              class="btn-tonal btn-xs"
              title="一键读取剪贴板或粘贴 mcpServers JSON 配置"
              @click="handleQuickClipboardPaste"
            >
              <span>{{ showJsonPasteBox ? "收起 JSON" : "粘贴 JSON" }}</span>
            </button>
            <button class="btn-icon sm" @click="showServerModal = false">✕</button>
          </div>
        </div>

        <div class="dialog-body">
          <div v-if="showJsonPasteBox" class="json-paste-panel">
            <textarea
              v-model="mcpJsonSnippet"
              rows="4"
              class="mono"
              placeholder='粘贴 { "mcpServers": { "name": { "command": "npx", "args": [...] } } }'
            ></textarea>
            <div class="json-paste-actions">
              <span class="meta-tag">支持单条回填或多条批量导入</span>
              <button
                type="button"
                class="btn-tonal btn-xs"
                @click="handleApplyJsonSnippet()"
              >
                解析填入
              </button>
            </div>
          </div>
          <div class="form-grid-2">
            <div>
              <label class="m3-label">名称</label>
              <input v-model="editingServer.name" placeholder="github-mcp" />
            </div>
            <div>
              <label class="m3-label">协议</label>
              <select v-model="editingServer.transport">
                <option value="stdio">stdio (本地进程)</option>
                <option value="streamable-http">HTTP (远程端点)</option>
              </select>
            </div>
          </div>

          <template v-if="editingServer.transport === 'stdio'">
            <div class="form-grid-2" style="margin-top: 12px">
              <div>
                <label class="m3-label">命令</label>
                <input
                  v-model="editingServer.command"
                  placeholder="npx / node / uvx"
                  class="mono"
                />
              </div>
              <div>
                <label class="m3-label">工作目录 (可选)</label>
                <input
                  v-model="editingServer.cwd"
                  placeholder="D:/workspace"
                  class="mono"
                />
              </div>
            </div>
            <div style="margin-top: 12px">
              <label class="m3-label">参数</label>
              <input v-model="editingServer.argsText" class="mono" />
            </div>
            <div style="margin-top: 12px">
              <label class="m3-label">环境变量 (KEY=VALUE)</label>
              <textarea
                v-model="editingServer.envText"
                rows="3"
                placeholder="API_KEY=xxx"
              ></textarea>
            </div>
          </template>

          <template v-else>
            <div style="margin-top: 12px">
              <label class="m3-label">Endpoint URL</label>
              <input
                v-model="editingServer.url"
                placeholder="https://example.com/mcp"
                class="mono"
              />
            </div>
            <div style="margin-top: 12px">
              <label class="m3-label">Headers (Key=Value)</label>
              <textarea
                v-model="editingServer.headersText"
                rows="3"
                placeholder="Authorization=Bearer xxx"
              ></textarea>
            </div>
          </template>
        </div>

        <div class="dialog-footer">
          <label class="check-label" style="padding-bottom: 0">
            <input
              type="checkbox"
              class="m3-check"
              v-model="editingServer.useProxy"
            />
            <span>启用代理</span>
          </label>
          <div class="bar-actions">
            <button @click="showServerModal = false">取消</button>
            <button class="btn-filled" @click="handleSaveServer">保存</button>
          </div>
        </div>
      </div>
    </div>

    <!-- DIALOG 3: READ-ONLY TOOL REFERENCE -->
    <div
      v-if="showPlayground && pgServer"
      class="m3-scrim"
      @click.self="showPlayground = false"
    >
      <div class="m3-dialog dialog-wide">
        <div class="dialog-header">
          <div class="title-cluster">
            <h2>{{ pgServer.name }}</h2>
            <span class="meta-tag">{{ pgServer.tools.length }} 个工具方法</span>
          </div>
          <button class="btn-icon sm" @click="showPlayground = false">✕</button>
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
            </button>
          </div>

          <div v-if="pgSelectedTool" class="pg-main">
            <div class="tool-ref-name mono">{{ pgSelectedTool.name }}</div>
            <p class="pg-desc">
              {{ pgSelectedTool.description || "暂无方法说明" }}
            </p>

            <div class="section-label" style="margin-top: 6px">参数定义</div>
            <div v-if="selectedToolParams.length === 0" class="param-empty">
              无需传入参数
            </div>
            <div v-else class="param-list">
              <div v-for="p in selectedToolParams" :key="p.name" class="param-row">
                <div class="param-head">
                  <span class="param-name mono">{{ p.name }}</span>
                  <span class="meta-tag mono">{{ p.type }}</span>
                  <span v-if="p.required" class="req-badge">必填</span>
                </div>
                <div v-if="p.description" class="param-desc">{{ p.description }}</div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- DIALOG 4: GOOGLE DRIVE PRIVATE STAGING OAUTH -->
    <div
      v-if="showGDriveModal"
      class="m3-scrim"
      @click.self="!gdriveAuthorizing && (showGDriveModal = false)"
    >
      <div class="m3-dialog">
        <div class="dialog-header">
          <h2>绑定 Google Drive 私有中转</h2>
          <button
            class="btn-icon sm"
            :disabled="gdriveAuthorizing"
            @click="showGDriveModal = false"
          >
            ✕
          </button>
        </div>

        <div class="dialog-body">
          <div class="label-row-between">
            <label class="m3-label" style="margin-bottom: 0">
              粘贴下载的 OAuth JSON 内容（或仅填 Client ID）
            </label>
            <button
              type="button"
              class="link-btn"
              @click="
                showGDriveModal = false;
                showGDriveHelpModal = true;
              "
            >
              查看分步获取指南
            </button>
          </div>
          <textarea
            v-model="gdriveJsonInput"
            rows="5"
            class="mono"
            :placeholder="
              snapshot?.gdrive.configured
                ? `已配置 (${snapshot.gdrive.clientIdPreview})，留空可直接重新授权`
                : '粘贴 client_secret_*.json 完整内容，或直接填写 Client ID'
            "
          ></textarea>

          <div
            v-if="gdriveJsonInput.trim() && !gdriveJsonInput.trim().startsWith('{')"
            style="margin-top: 10px"
          >
            <label class="m3-label">Client Secret</label>
            <input v-model="gdriveClientSecretInput" type="password" class="mono" />
          </div>
        </div>

        <div class="dialog-footer">
          <span class="meta-tag">直连优先，不通时自动回退本地代理</span>
          <div class="bar-actions">
            <button :disabled="gdriveAuthorizing" @click="showGDriveModal = false">取消</button>
            <button
              class="btn-filled"
              :disabled="gdriveAuthorizing"
              @click="handleSaveAndAuthorizeGDrive"
            >
              <span>{{ gdriveAuthorizing ? "等待浏览器授权..." : "浏览器授权" }}</span>
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- DIALOG 5: GOOGLE DRIVE STAGING PURPOSE & STEP-BY-STEP GUIDE -->
    <div
      v-if="showGDriveHelpModal"
      class="m3-scrim"
      @click.self="showGDriveHelpModal = false"
    >
      <div class="m3-dialog dialog-guide">
        <div class="dialog-header">
          <h2>关于「云盘中转」与配置指南</h2>
          <button class="btn-icon sm" @click="showGDriveHelpModal = false">✕</button>
        </div>

        <div class="dialog-body">
          <div class="help-purpose-box">
            <div class="help-purpose-title">这是用来做什么的？（按需配置）</div>
            <p>
              打通本地环境与云端沙箱之间的<strong>双向私有二进制中转</strong>：① 将 Gemini 云端生成的<strong>图片物料、ZIP、Office/PDF</strong>免超时直拉回本地项目目录；② 将本机<strong>桌面或游戏窗口截图</strong>静默回传供云端多模态看图自检。
            </p>
            <p style="margin-top: 6px">
              全程仅读写您个人云盘的<strong>私有 <code>_gemini_staging</code> 临时目录</strong>（严禁开放任何公开外链，零泄密风险），自动直连探测或回退本地代理，拉取即焚并自动清理超过 24 小时的过期截图。若无需云端出图落盘或本地截图自动看图，可跳过不配。
            </p>
          </div>

          <div class="section-label" style="margin-top: 16px">一次性配置步骤（免费，无需绑卡）</div>

          <div class="help-steps">
            <div class="help-step-card">
              <div class="icon-squircle sm hue-blue guide-num">1</div>
              <div class="guide-body">
                <div class="guide-title">新建项目并启用 Google Drive API</div>
                <div class="guide-desc">
                  登录与你云盘一致的 Google 账号；若顶部尚无项目，先点左上角新建一个项目，然后点击蓝色 <b>Enable（启用）</b> 开启 Google Drive API。
                </div>
              </div>
              <button @click="sidecarApi.openGCloudConsole('drive_api')">打开页面 ↗</button>
            </div>

            <div class="help-step-card">
              <div class="icon-squircle sm hue-violet guide-num">2</div>
              <div class="guide-body">
                <div class="guide-title">配置同意屏幕并切为 In production（免 7 天失效）</div>
                <div class="guide-desc">
                  选择 <b>External（外部）</b> 填入应用名称（如 Sidecar）和本人邮箱保存；随后在 <b>Audience（目标对象）</b> 页点击 <b>Publish App（发布应用）</b> 切至正式状态。顶部出现的黄色 <code>requires verification</code> 审核提示<b>直接忽略</b>，个人自用无需提交官方审核。
                </div>
              </div>
              <button @click="sidecarApi.openGCloudConsole('consent')">打开页面 ↗</button>
            </div>

            <div class="help-step-card">
              <div class="icon-squircle sm hue-emerald guide-num">3</div>
              <div class="guide-body">
                <div class="guide-title">创建桌面端凭据并下载 JSON</div>
                <div class="guide-desc">
                  进入 <b>Clients / 凭据</b> → 点击顶部 <b>+ Create Client</b> → 应用类型选 <b>Desktop app（桌面应用）</b>，底部 <code>Use this client for an AI-powered agent</code> <b>保持不勾选</b>，创建后点击 <b>Download JSON</b>。
                </div>
              </div>
              <button @click="sidecarApi.openGCloudConsole('clients')">打开页面 ↗</button>
            </div>

            <div class="help-step-card">
              <div class="icon-squircle sm hue-coral guide-num">4</div>
              <div class="guide-body">
                <div class="guide-title">粘贴 JSON 并完成一次浏览器授权</div>
                <div class="guide-desc">
                  用记事本打开刚下载的 JSON 全选复制，点「绑定账号」粘贴并点「浏览器授权」。网页提示“Google 尚未验证此应用”时，点左下角 <b>高级 (Advanced) → 继续前往 (unsafe)</b> 勾选云盘权限放行一次即长期有效。
                </div>
              </div>
            </div>
          </div>
        </div>

        <div class="dialog-footer">
          <span class="meta-tag">凭证与 Token 仅保存在本机 AppData 目录</span>
          <div class="bar-actions">
            <button @click="showGDriveHelpModal = false">关闭</button>
            <button
              v-if="!snapshot?.gdrive.authorized"
              class="btn-filled"
              @click="
                showGDriveHelpModal = false;
                openGDriveModal();
              "
            >
              去粘贴 JSON 绑定
            </button>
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

/* Slim Navigation Drawer */
.m3-drawer {
  width: 196px;
  padding: 12px 9px;
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
}

.drawer-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 6px 16px 8px;
}

.drawer-brand {
  display: flex;
  align-items: center;
  gap: 10px;
}

.spark-logo {
  width: 32px;
  height: 32px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  filter: drop-shadow(0 2px 6px rgba(49, 134, 255, 0.22));
}

.spark-logo-img {
  width: 32px;
  height: 32px;
  display: block;
}

.brand-name {
  font-size: 16px;
  font-weight: 700;
  letter-spacing: -0.02em;
  color: var(--text-primary);
}

.theme-btn {
  width: 32px;
  height: 32px;
  background: var(--surface-canvas);
  border: 1px solid var(--border-card);
  color: var(--primary);
}

.drawer-nav {
  display: flex;
  flex-direction: column;
  gap: 4px;
  flex: 1;
}

.drawer-item {
  width: 100%;
  height: 42px;
  padding: 0 14px;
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
  gap: 11px;
}

.drawer-badge {
  font-size: 11px;
  font-weight: 700;
  color: var(--text-secondary);
  background: var(--surface-canvas);
  padding: 1px 7px;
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



/* Inset Workspace Canvas */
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
  padding: 20px 24px 26px;
}

.pane {
  max-width: 980px;
  margin: 0 auto;
}

.top-app-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 16px;
  margin-bottom: 20px;
}

.gradient-heading {
  font-size: 21px;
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

.bar-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.section-label {
  font-size: 12px;
  font-weight: 650;
  color: var(--text-muted);
  margin-bottom: 10px;
  display: flex;
  align-items: center;
  gap: 6px;
}

.count-inline {
  background: var(--surface-subtle);
  color: var(--text-secondary);
  padding: 0 7px;
  border-radius: var(--md-shape-full);
  font-size: 11px;
}

/* Squircles */
.icon-squircle {
  width: 38px;
  height: 38px;
  border-radius: 11px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.icon-squircle.sm {
  width: 34px;
  height: 34px;
  border-radius: 10px;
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

/* Cards */
.m3-card {
  background: var(--surface-card);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-lg);
  padding: 13px 16px;
  transition: all 0.16s var(--md-easing);
}

.m3-card:hover {
  background: var(--surface-card-hover);
  box-shadow: var(--shadow-card-hover);
}

.m3-card.muted {
  opacity: 0.55;
}

/* Compact Built-in Core Tiles */
.core-grid {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 10px;
}

.core-tile {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 14px;
}

.tile-left {
  display: flex;
  align-items: center;
  gap: 11px;
  cursor: pointer;
  min-width: 0;
}

.tile-meta {
  min-width: 0;
}

.tile-title {
  font-size: 14px;
  font-weight: 650;
  color: var(--text-primary);
  line-height: 1.2;
  white-space: nowrap;
}

.tile-right {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

/* External Server & DevServer Rows */
.stack-list {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.server-row {
  padding: 12px 16px;
}

.server-main {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 14px;
}

.server-lead {
  display: flex;
  align-items: center;
  gap: 12px;
  flex: 1;
  min-width: 0;
}

.server-info {
  flex: 1;
  min-width: 0;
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
  gap: 8px;
}

.card-title {
  font-size: 14px;
  font-weight: 650;
  color: var(--text-primary);
}

.meta-tag {
  font-size: 11px;
  color: var(--text-muted);
  background: var(--surface-subtle);
  padding: 1px 7px;
  border-radius: 6px;
}

.update-checked-at {
  font-size: 11.5px;
  color: var(--text-muted);
  opacity: 0.86;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.target-ellipsis {
  font-size: 11.5px;
  color: var(--text-muted);
  margin-top: 3px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.server-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

.btn-icon.sm {
  width: 30px;
  height: 30px;
}

.proxy-chip {
  height: 28px;
  padding: 0 10px;
  border-radius: var(--md-shape-full);
  border: 1px solid var(--border-strong);
  background: transparent;
  color: var(--text-muted);
  font-size: 11.5px;
  margin-right: 2px;
}

.proxy-chip.active {
  background: var(--tonal-bg);
  color: var(--tonal-fg);
  border-color: transparent;
  font-weight: 600;
}

@keyframes spin360 {
  to {
    transform: rotate(360deg);
  }
}

.spin {
  animation: spin360 0.8s linear infinite;
}

.error-callout {
  margin-top: 8px;
  padding: 6px 10px;
  border-radius: var(--md-shape-md);
  background: var(--status-err-bg);
  color: var(--status-err-fg);
  font-size: 11.5px;
}

.stderr-drawer {
  margin-top: 6px;
  font-size: 11.5px;
  color: var(--text-muted);
}

.stderr-drawer summary {
  cursor: pointer;
}

.code-surface {
  margin-top: 6px;
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-md);
  padding: 10px 12px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--text-primary);
  max-height: 240px;
  overflow: auto;
  white-space: pre-wrap;
  word-break: break-word;
}

.code-surface.compact {
  max-height: 150px;
}

/* Minimal Empty States */
.m3-empty {
  background: var(--surface-card);
  border: 1px dashed var(--border-strong);
  border-radius: var(--md-shape-xl);
  padding: 38px 24px;
  text-align: center;
  display: flex;
  flex-direction: column;
  align-items: center;
}

.empty-icon {
  width: 46px;
  height: 46px;
  border-radius: 14px;
  margin-bottom: 10px;
}

.empty-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--text-secondary);
}

.empty-hint {
  font-size: 12px;
  color: var(--text-muted);
  margin-top: 4px;
}

/* Compact Collapsible Call Log Feed */
.log-feed {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.log-item {
  background: var(--surface-card);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-md);
  overflow: hidden;
}

.log-summary {
  width: 100%;
  height: 40px;
  padding: 0 14px;
  border: none;
  border-radius: 0;
  background: transparent;
  justify-content: space-between;
}

.log-summary:hover {
  background: var(--surface-subtle);
}

.log-left {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.log-target {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text-primary);
}

.log-right {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  font-size: 11.5px;
  color: var(--text-muted);
}

.log-dur {
  color: var(--primary);
  font-weight: 600;
}

.chevron {
  transition: transform 0.16s var(--md-easing);
  opacity: 0.65;
}

.chevron.open {
  transform: rotate(180deg);
}

.log-detail {
  padding: 0 14px 12px;
  border-top: 1px solid var(--border-card);
}

.inspector-args {
  font-size: 11.5px;
  color: var(--text-secondary);
  margin-top: 8px;
}

.spill-chip {
  margin-top: 6px;
  font-size: 11.5px;
  color: var(--status-ok-fg);
}

/* Settings Cards */
.setting-section {
  margin-bottom: 12px;
}

.general-switch-grid {
  display: grid;
  grid-template-columns: 1fr;
  gap: 8px;
}

.general-switch-tile {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 9px 13px;
  border-radius: var(--md-shape-md);
  background: var(--surface-code);
  border: 1px solid var(--border-card);
}

.general-switch-label {
  font-size: 13px;
  font-weight: 550;
  color: var(--text-primary);
}

.form-grid-3 {
  display: grid;
  grid-template-columns: 1.2fr 0.8fr 1fr;
  gap: 10px;
}

.form-grid-2 {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 10px;
}

.m3-label {
  display: block;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--text-muted);
  margin-bottom: 5px;
}

.check-label {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text-secondary);
  cursor: pointer;
}

.inline-field {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

.m3-label-inline {
  font-size: 12px;
  color: var(--text-muted);
}

.small-num {
  width: 88px;
  height: 30px;
  padding: 0 8px;
}

.tc-pills {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-left: 6px;
}

.tc-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 9px;
  border-radius: var(--md-shape-full);
  background: var(--surface-subtle);
  color: var(--text-muted);
  font-size: 11.5px;
}

.tc-pill.ok {
  color: var(--text-primary);
}

/* Snackbar */
.m3-snackbar {
  position: fixed;
  bottom: 22px;
  left: 50%;
  transform: translateX(-50%);
  background: var(--snackbar-bg);
  color: var(--snackbar-fg);
  padding: 8px 18px;
  border-radius: var(--md-shape-full);
  font-size: 12.5px;
  font-weight: 500;
  box-shadow: 0 8px 24px rgba(15, 23, 42, 0.22);
  z-index: 200;
}

.snackbar-enter-active,
.snackbar-leave-active {
  transition: all 0.18s var(--md-easing);
}

.snackbar-enter-from,
.snackbar-leave-to {
  opacity: 0;
  transform: translate(-50%, 10px);
}

/* Dialogs */
.m3-scrim {
  position: fixed;
  inset: 0;
  background: rgba(15, 23, 42, 0.42);
  backdrop-filter: blur(4px);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 100;
}

.m3-dialog {
  width: 580px;
  max-width: 92vw;
  max-height: 84vh;
  display: flex;
  flex-direction: column;
  background: var(--surface-dialog);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-dialog);
  padding: 20px 22px;
  box-shadow: var(--shadow-dialog);
}

.dialog-wide {
  width: 740px;
}

.dialog-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 14px;
}

.dialog-header h2 {
  font-size: 16.5px;
  font-weight: 700;
}

.dialog-body {
  overflow-y: auto;
  padding-right: 4px;
  flex: 1;
}

.dialog-footer {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 16px;
  padding-top: 12px;
  border-top: 1px solid var(--border-card);
}

.import-card {
  border: 1px solid var(--border-card);
  background: var(--surface-code);
  border-radius: var(--md-shape-lg);
  padding: 12px 14px;
  margin-bottom: 8px;
}

.import-chip-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  margin-top: 8px;
}

.pg-split {
  display: grid;
  grid-template-columns: 200px 1fr;
  gap: 14px;
  min-height: 320px;
}

.pg-sidebar {
  border-right: 1px solid var(--border-card);
  padding-right: 10px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.pg-nav-item {
  display: flex;
  align-items: center;
  text-align: left;
  height: 34px;
  padding: 0 10px;
  border: none;
  border-radius: var(--md-shape-md);
  background: transparent;
  width: 100%;
}

.pg-nav-item:hover {
  background: var(--surface-subtle);
}

.pg-nav-item.active {
  background: var(--nav-active-bg);
  color: var(--nav-active-fg);
}

.pg-tool-name {
  font-weight: 600;
  font-size: 12px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.pg-main {
  display: flex;
  flex-direction: column;
  overflow-y: auto;
  padding-right: 4px;
}

.tool-ref-name {
  font-size: 14.5px;
  font-weight: 700;
  color: var(--primary);
  margin-bottom: 6px;
}

.pg-desc {
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--text-secondary);
  margin-bottom: 12px;
}

.param-empty {
  font-size: 12px;
  color: var(--text-muted);
  background: var(--surface-subtle);
  padding: 10px 12px;
  border-radius: var(--md-shape-md);
}

.param-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.param-row {
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-md);
  padding: 9px 12px;
}

.param-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.param-name {
  font-size: 12.5px;
  font-weight: 650;
  color: var(--text-primary);
}

.req-badge {
  font-size: 10.5px;
  font-weight: 600;
  color: var(--hue-coral-fg);
  background: var(--hue-coral-bg);
  padding: 0 6px;
  border-radius: var(--md-shape-full);
}

.param-desc {
  font-size: 12px;
  color: var(--text-secondary);
  margin-top: 4px;
  line-height: 1.45;
}

.guide-card {
  padding: 20px 22px;
}

.guide-step {
  display: flex;
  align-items: center;
  gap: 14px;
}

.guide-num {
  font-size: 13.5px;
  font-weight: 750;
}

.guide-body {
  flex: 1;
  min-width: 0;
}

.guide-title {
  font-size: 14px;
  font-weight: 650;
  color: var(--text-primary);
}

.guide-desc {
  font-size: 12.5px;
  color: var(--text-secondary);
  margin-top: 3px;
  line-height: 1.5;
}

.guide-divider {
  height: 1px;
  background: var(--border-card);
  margin: 16px 0;
}

.help-icon-btn {
  width: 22px;
  height: 22px;
  padding: 0;
  border: none;
  border-radius: var(--md-shape-full);
  background: transparent;
  color: var(--text-muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.help-icon-btn:hover {
  background: var(--surface-subtle);
  color: var(--primary);
}

.label-row-between {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 6px;
}

.link-btn {
  height: auto;
  padding: 2px 6px;
  border: none;
  background: transparent;
  color: var(--primary);
  font-size: 12px;
  font-weight: 600;
}

.link-btn:hover {
  background: var(--tonal-bg);
}

.dialog-guide {
  width: 680px;
}

.help-purpose-box {
  background: var(--tonal-bg);
  color: var(--text-primary);
  border-radius: var(--md-shape-lg);
  padding: 13px 16px;
  font-size: 12.5px;
  line-height: 1.58;
}

.help-purpose-title {
  font-size: 13.5px;
  font-weight: 700;
  color: var(--tonal-fg);
  margin-bottom: 5px;
}

.help-steps {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.help-step-card {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-lg);
  padding: 12px 14px;
}

.chip-link {
  border: none;
  height: 24px;
  padding: 0 10px;
  cursor: pointer;
}

.chip-link:hover:not(:disabled) {
  background: var(--status-ok-bg);
  filter: brightness(0.95);
}

.btn-xs {
  height: 28px;
  padding: 0 11px;
  font-size: 12px;
}

.json-paste-panel {
  background: var(--surface-code);
  border: 1px solid var(--border-card);
  border-radius: var(--md-shape-md);
  padding: 10px 12px;
  margin-bottom: 12px;
}

.json-paste-actions {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 8px;
}
</style>
