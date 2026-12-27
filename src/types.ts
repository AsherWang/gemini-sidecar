export type McpTransport = "stdio" | "streamable-http" | "builtin";

export interface ProxySettings {
  enabled: boolean;
  host: string;
  port: number;
  scheme: "auto" | "socks5h" | "http";
  bypassDomains: string[];
}

export interface ToolchainPaths {
  nodePath: string | null;
  npmPath: string | null;
  pnpmPath: string | null;
  npxPath: string | null;
  gitPath: string | null;
  uvxPath: string | null;
  pythonPath: string | null;
  cargoPath: string | null;
  extraPathDirs: string[];
}

export interface BuiltinModulesConfig {
  coreGit: boolean;
  coreDevserver: boolean;
  coreNet: boolean;
  coreWindow: boolean;
}

export interface SidecarSettings {
  launchAtLogin: boolean;
  minimizeToTray: boolean;
  autoInjectBridge: boolean;
  spillThresholdChars: number;
  proxy: ProxySettings;
  toolchains: ToolchainPaths;
  builtins: BuiltinModulesConfig;
}

export interface McpServerSpec {
  name: string;
  transport: McpTransport;
  enabled: boolean;
  command: string | null;
  args: string[];
  cwd: string | null;
  env: Record<string, string>;
  url: string | null;
  headers: Record<string, string>;
  useProxy: boolean;
  sourceTag: string | null;
}

export interface McpToolSchema {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
}

export interface ServerRuntimeStatus {
  name: string;
  transport: McpTransport;
  enabled: boolean;
  builtin: boolean;
  state: "connected" | "idle" | "error" | "disabled";
  toolCount: number;
  pid: number | null;
  serverVersion: string | null;
  lastError: string | null;
  stderrTail: string[];
  useProxy: boolean;
  summaryTarget: string;
  spec: McpServerSpec | null;
  tools: McpToolSchema[];
}

export interface DevServerInfo {
  id: string;
  projectDir: string;
  commandLabel: string;
  pid: number | null;
  running: boolean;
  detectedUrl: string | null;
  startedAt: string;
  errorCount: number;
  recentLogs: string[];
}

export interface CallLogEntry {
  id: string;
  timestamp: string;
  source: string;
  server: string;
  tool: string;
  durationMs: number;
  ok: boolean;
  argsPreview: string;
  responsePreview: string;
  spilledFiles: string[];
}

export interface BridgeTargetStatus {
  userId: string;
  sandboxHome: string;
  scriptPath: string;
  installed: boolean;
  requestsDir: string;
}

export interface ImportCandidate {
  sourceName: string;
  configPath: string;
  found: boolean;
  servers: McpServerSpec[];
}

export interface GDriveAuthStatus {
  configured: boolean;
  authorized: boolean;
  userEmail: string | null;
  clientIdPreview: string | null;
}

export interface DashboardSnapshot {
  dataDir: string;
  settings: SidecarSettings;
  discoveredToolchains: ToolchainPaths;
  servers: ServerRuntimeStatus[];
  devServers: DevServerInfo[];
  callLogs: CallLogEntry[];
  bridges: BridgeTargetStatus[];
  gdrive: GDriveAuthStatus;
}

export interface AppUpdateStatus {
  currentVersion: string;
  hasUpdate: boolean;
  latestVersion: string | null;
  notes: string | null;
  pubDate: string | null;
  canSilentInstall: boolean;
  releaseUrl: string;
  statusMessage: string | null;
}
