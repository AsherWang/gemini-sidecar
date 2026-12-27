import { invoke } from "@tauri-apps/api/core";
import type {
  AppUpdateStatus,
  BridgeTargetStatus,
  DashboardSnapshot,
  GDriveAuthStatus,
  DevServerInfo,
  ImportCandidate,
  McpServerSpec,
  ServerRuntimeStatus,
  SidecarSettings,
  ToolchainPaths,
} from "./types";

const isTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const sidecarApi = {
  async getSnapshot(): Promise<DashboardSnapshot> {
    if (!isTauri()) {
      return createBrowserPreviewMock();
    }
    return invoke<DashboardSnapshot>("get_dashboard_snapshot");
  },

  async updateSettings(settings: SidecarSettings): Promise<SidecarSettings> {
    return invoke<SidecarSettings>("update_settings", { settings });
  },

  async rescanToolchains(): Promise<ToolchainPaths> {
    return invoke<ToolchainPaths>("rescan_toolchains");
  },

  async upsertServer(spec: McpServerSpec): Promise<ServerRuntimeStatus[]> {
    return invoke<ServerRuntimeStatus[]>("upsert_server", { spec });
  },

  async toggleServer(name: string, enabled: boolean): Promise<ServerRuntimeStatus[]> {
    return invoke<ServerRuntimeStatus[]>("toggle_server", { name, enabled });
  },

  async toggleServerProxy(name: string, useProxy: boolean): Promise<ServerRuntimeStatus[]> {
    return invoke<ServerRuntimeStatus[]>("toggle_server_proxy", { name, useProxy });
  },

  async deleteServer(name: string): Promise<ServerRuntimeStatus[]> {
    return invoke<ServerRuntimeStatus[]>("delete_server", { name });
  },

  async connectOrRestartServer(name: string): Promise<ServerRuntimeStatus> {
    return invoke<ServerRuntimeStatus>("connect_or_restart_server", { name });
  },

  async scanImportableConfigs(): Promise<ImportCandidate[]> {
    return invoke<ImportCandidate[]>("scan_importable_configs");
  },

  async importExternalServers(
    specs: McpServerSpec[],
    overwrite: boolean
  ): Promise<ServerRuntimeStatus[]> {
    return invoke<ServerRuntimeStatus[]>("import_external_servers", {
      specs,
      overwrite,
    });
  },

  async playgroundCallTool(
    server: string,
    tool: string,
    argumentsObj: Record<string, unknown>
  ): Promise<string> {
    return invoke<string>("playground_call_tool", {
      server,
      tool,
      arguments: argumentsObj,
    });
  },

  async startDevServer(
    projectDir: string,
    script: string,
    customId?: string
  ): Promise<DevServerInfo> {
    return invoke<DevServerInfo>("start_dev_server", {
      projectDir,
      script,
      customId: customId || null,
    });
  },

  async stopDevServer(id: string): Promise<boolean> {
    return invoke<boolean>("stop_dev_server", { id });
  },

  async getDevServerLogs(id: string, onlyErrors: boolean): Promise<string[]> {
    return invoke<string[]>("get_dev_server_logs", { id, onlyErrors });
  },

  async clearCallLogs(): Promise<void> {
    return invoke<void>("clear_call_logs");
  },

  async injectSandboxBridges(): Promise<BridgeTargetStatus[]> {
    return invoke<BridgeTargetStatus[]>("inject_sandbox_bridges");
  },

  async getSkillBootstrapPrompt(): Promise<string> {
    return invoke<string>("get_skill_bootstrap_prompt");
  },

  async checkAppUpdate(): Promise<AppUpdateStatus> {
    if (!isTauri()) {
      return {
        currentVersion: "0.1.5",
        hasUpdate: false,
        latestVersion: null,
        notes: null,
        pubDate: null,
        canSilentInstall: false,
        releaseUrl: "",
        statusMessage: "当前已是最新版本",
      };
    }
    return invoke<AppUpdateStatus>("check_app_update");
  },

  async installAppUpdate(): Promise<void> {
    return invoke<void>("install_app_update");
  },

  async openReleasePage(): Promise<void> {
    return invoke<void>("open_release_page");
  },

  async configureGDriveClient(
    rawInput: string,
    clientSecret?: string
  ): Promise<GDriveAuthStatus> {
    return invoke<GDriveAuthStatus>("configure_gdrive_client", {
      rawInput,
      clientSecret: clientSecret || null,
    });
  },

  async authorizeGDrive(): Promise<GDriveAuthStatus> {
    return invoke<GDriveAuthStatus>("authorize_gdrive");
  },

  async disconnectGDrive(): Promise<GDriveAuthStatus> {
    return invoke<GDriveAuthStatus>("disconnect_gdrive");
  },

  async openGCloudConsole(
    page: "home" | "drive_api" | "consent" | "clients"
  ): Promise<void> {
    return invoke<void>("open_gcloud_console", { page });
  },

  async openExternalUrl(url: string): Promise<void> {
    return invoke<void>("open_external_url", { url });
  },
};

function createBrowserPreviewMock(): DashboardSnapshot {
  return {
    dataDir: "C:\\Users\\user\\AppData\\Local\\GeminiSidecar",
    settings: {
      launchAtLogin: false,
      minimizeToTray: true,
      autoInjectBridge: true,
      spillThresholdChars: 32000,
      proxy: {
        enabled: true,
        host: "127.0.0.1",
        port: 10808,
        scheme: "auto",
        bypassDomains: ["localhost", "127.*", "10.*", "192.168.*"],
      },
      toolchains: {
        nodePath: null,
        npmPath: null,
        pnpmPath: null,
        npxPath: null,
        gitPath: null,
        uvxPath: null,
        pythonPath: null,
        cargoPath: null,
        extraPathDirs: [],
      },
      builtins: { coreGit: true, coreDevserver: true, coreNet: true, coreWindow: true },
    },
    discoveredToolchains: {
      nodePath: "C:\\Program Files\\nodejs\\node.exe",
      npmPath: "C:\\Program Files\\nodejs\\npm.cmd",
      pnpmPath: "C:\\Users\\user\\AppData\\Local\\pnpm\\pnpm.cmd",
      npxPath: "C:\\Program Files\\nodejs\\npx.cmd",
      gitPath: "C:\\Program Files\\Git\\cmd\\git.exe",
      uvxPath: null,
      pythonPath: null,
      cargoPath: "C:\\Users\\user\\.cargo\\bin\\cargo.exe",
      extraPathDirs: [],
    },
    servers: [],
    devServers: [],
    callLogs: [],
    bridges: [],
    gdrive: {
      configured: false,
      authorized: false,
      userEmail: null,
      clientIdPreview: null,
    },
  };
}
