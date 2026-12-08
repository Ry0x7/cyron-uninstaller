import { invoke } from "@tauri-apps/api/core";
import type {
  AnalyzerAction,
  AnalyzerActionPreview,
  AnalyzerActionReport,
  AppHistoryRecord,
  AppInventory,
  AppProcess,
  BatchUninstallPlan,
  BatchUninstallReport,
  BrokenEntryPlan,
  CacheInventory,
  CleanupLogEntry,
  DeveloperCleanupVerification,
  DeveloperStorageScan,
  CleanupPreview,
  CleanupReport,
  DuplicateOptions,
  DuplicateReport,
  HistoryEntry,
  InstalledApp,
  LeftoverCleanReport,
  LeftoverScanReport,
  Measured,
  ParsedUninstallCommand,
  ProcessTerminateResult,
  PurgeReport,
  QuarantineBatch,
  RegistryRestoreReport,
  RestoreReport,
  ScanOptions,
  ScanResult,
  UninstallExecutionResult,
  UninstallPlan,
  VolumeInfo,
  StartupRoute,
  StoreUninstallPlan,
  StoreUninstallResult,
  ExplorerIntegrationStatus,
  SearchExportFormat,
  SearchExportReport,
  SearchIndexPage,
  SearchIndexStatus,
  SearchQueryOptions,
  CleanableInspection,
  CleanupProviderDef,
  DirectoryPage,
  DirectoryQuery,
  IndexStats,
  SearchQuery,
  SearchResultPage,
  HunterTargetInfo,
  SystemSpecs,
  StartupItem,
  DeadEntryScanReport,
  DeadStartupPlan,
  DeadStartupRemovalReport,
  ForceDeletePlanPreview,
  ForceDeleteResult,
  KillProcessPlanPreview,
  LockingProcessInfo,
  PerformanceBaseline,
  LivePerformance,
  PerformanceSnapshot,
  PerformanceTraceStatus,
  EndTaskPlanPreview,
  EndTaskReport,
  HardwareProfile,
  ThermalSnapshot,
} from "./types";

export function isDesktop(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const BACKEND_OFFLINE =
  "Cyron's desktop backend is not connected. Start it with `npm run dev:desktop`.";

function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isDesktop()) return Promise.reject(new Error(BACKEND_OFFLINE));
  return invoke<T>(command, args);
}

export function errorMessage(error: unknown): string {
  const seen = new WeakSet<object>();
  const message = (value: unknown): string | null => {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (value instanceof Error && value.message.trim()) return value.message.trim();
    if (value && typeof value === "object" && "message" in value && !seen.has(value)) {
      seen.add(value);
      return message((value as { message: unknown }).message);
    }
    return null;
  };

  const extracted = message(error);
  if (extracted) return extracted;
  if (error && typeof error === "object") {
    try {
      const serialized = JSON.stringify(error);
      if (serialized && serialized !== "{}") return serialized;
    } catch {
      // Fall through for circular or otherwise non-serializable rejection data.
    }
    return "An unexpected error occurred.";
  }
  if (error === null || error === undefined) return "An unexpected error occurred.";
  return String(error);
}

export const api = {
  listInstalledApps: () => call<AppInventory>("list_installed_apps"),
  listRemovedApps: () => call<InstalledApp[]>("list_removed_apps"),
  listAppHistory: () => call<AppHistoryRecord[]>("list_app_history"),
  listVolumes: () => call<VolumeInfo[]>("list_volumes"),
  listCaches: (driveLetters?: string[]) => call<CacheInventory>("list_caches", driveLetters ? { driveLetters } : undefined),
  scanDeveloperStorage: (roots: string[], driveLetters?: string[]) =>
    call<DeveloperStorageScan>("scan_developer_storage", {
      roots,
      ...(driveLetters ? { driveLetters } : {}),
    }),
  previewDeveloperCleanup: (scanId: string, artifactIds: string[], exclusions: string[] = []) =>
    call<CleanupPreview>("preview_developer_cleanup", { scanId, artifactIds, exclusions }),
  verifyDeveloperCleanup: (scanId: string, artifactIds: string[]) =>
    call<DeveloperCleanupVerification>("verify_developer_cleanup", { scanId, artifactIds }),
  prepareAnalyzerAction: (paths: string[], operation: AnalyzerAction) =>
    call<AnalyzerActionPreview>("prepare_analyzer_action", { paths, operation }),
  executeAnalyzerAction: (planId: string) =>
    call<AnalyzerActionReport>("execute_analyzer_action", { planId }),
  cancelAnalyzerAction: (planId: string) => call<void>("cancel_analyzer_action", { planId }),
  startScan: (jobId: string, path: string, options: ScanOptions) =>
    call<ScanResult>("start_scan", { jobId, path, options }),
  cancelScan: (jobId: string) => call<void>("cancel_scan", { jobId }),
  measurePath: (path: string) => call<Measured>("measure_path", { path }),
  revealPath: (path: string) => call<void>("reveal_path", { path }),
  getHistory: () => call<HistoryEntry[]>("get_history"),
  clearHistory: () => call<void>("clear_history"),
  startDuplicateScan: (jobId: string, path: string, options: DuplicateOptions) =>
    call<DuplicateReport>("start_duplicate_scan", { jobId, path, options }),
  cancelDuplicateScan: (jobId: string) => call<void>("cancel_duplicate_scan", { jobId }),
  /** Exclusions are absolute folder paths; the backend refuses anything else. */
  previewCleanup: (targetIds: string[], exclusions: string[] = []) =>
    call<CleanupPreview>("preview_cleanup", { targetIds, exclusions }),
  previewRemnantCleanup: (appId: string, planId: string, candidateIds: string[], exclusions: string[], driveLetters: string[]) =>
    call<CleanupPreview>("preview_remnant_cleanup", { appId, planId, candidateIds, exclusions, driveLetters }),
  startCleanup: (planId: string, targetIds: string[]) =>
    call<CleanupReport>("start_cleanup", { planId, targetIds }),
  /** true means the backend is in read-only mode and refuses to execute. */
  getCleanupMode: () => call<boolean>("get_cleanup_mode"),
  setCleanupMode: (readOnly: boolean) => call<boolean>("set_cleanup_mode", { readOnly }),
  getAdministratorMode: () => call<boolean>("get_administrator_mode"),
  restartWithAdministratorMode: (elevated: boolean) =>
    call<boolean>("restart_with_administrator_mode", { elevated }),
  listQuarantine: () => call<QuarantineBatch[]>("list_quarantine"),
  restoreQuarantine: (runId: string) =>
    call<RestoreReport>("restore_quarantine", { runId }),
  purgeQuarantine: (runId: string) => call<PurgeReport>("purge_quarantine", { runId }),
  getCleanupLog: () => call<CleanupLogEntry[]>("get_cleanup_log"),
  discoverAppProcesses: (appId: string) =>
    call<AppProcess[]>("discover_app_processes", { appId }),
  terminateAppProcesses: (appId: string, pids: number[], force: boolean) =>
    call<ProcessTerminateResult[]>("terminate_app_processes", { appId, pids, force }),
  parseUninstallCommand: (rawCommand: string) =>
    call<ParsedUninstallCommand>("parse_uninstall_command", { rawCommand }),
  prepareUninstall: (appId: string, quiet = false) =>
    call<UninstallPlan>("prepare_uninstall", { appId, quiet }),
  executeUninstall: (appId: string, planId: string, timeoutSecs?: number) =>
    call<UninstallExecutionResult>("execute_uninstall", { appId, planId, timeoutSecs }),
  scanAppLeftovers: (appId: string) =>
    call<LeftoverScanReport>("scan_app_leftovers", { appId }),
  scanNamedRemnants: (
    appName: string,
    publisher: string | null,
    installLocation: string | null,
  ) =>
    call<LeftoverScanReport>("scan_named_remnants", { appName, publisher, installLocation }),
  cleanAppLeftovers: (appId: string, planId: string, candidateIds: string[]) =>
    call<LeftoverCleanReport>("clean_app_leftovers", { appId, planId, candidateIds }),
  snapshotAppIdentity: (appId: string) =>
    call<InstalledApp>("snapshot_app_identity", { appId }),
  prepareBrokenInventoryCleanup: (appId: string) =>
    call<BrokenEntryPlan>("prepare_broken_inventory_cleanup", { appId }),
  executeBrokenInventoryCleanup: (planId: string, confirmedKeyPath: string) =>
    call<LeftoverCleanReport>("execute_broken_inventory_cleanup", { planId, confirmedKeyPath }),
  prepareForcedRemovalCleanup: (appId: string) =>
    call<BrokenEntryPlan>("prepare_forced_removal_cleanup", { appId }),
  executeForcedRemovalCleanup: (planId: string, confirmedKeyPath: string) =>
    call<LeftoverCleanReport>("execute_forced_removal_cleanup", { planId, confirmedKeyPath }),
  prepareStoreUninstall: (appId: string) =>
    call<StoreUninstallPlan>("prepare_store_uninstall", { appId }),
  executeStoreUninstall: (planId: string) =>
    call<StoreUninstallResult>("execute_store_uninstall", { planId }),
  restoreRegistryBackup: (runId: string, overwriteConflict = false) =>
    call<RegistryRestoreReport>("restore_registry_backup", { runId, overwriteConflict }),
  prepareBatchUninstall: (appIds: string[], quiet = false) =>
    call<BatchUninstallPlan>("prepare_batch_uninstall", { appIds, quiet }),
  executeBatchUninstall: (planId: string) =>
    call<BatchUninstallReport>("execute_batch_uninstall", { planId }),
  cancelBatchUninstall: (planId: string) => call<void>("cancel_batch_uninstall", { planId }),
  getStartupRoute: () => call<StartupRoute | null>("get_startup_route"),
  getExplorerIntegrationStatus: () =>
    call<ExplorerIntegrationStatus>("get_explorer_integration_status"),
  setExplorerIntegration: (standard: boolean, advanced: boolean) =>
    call<void>("set_explorer_integration", { standard, advanced }),
  repairExplorerIntegration: () => call<void>("repair_explorer_integration"),
  findLockingProcesses: (targetPath: string) =>
    call<LockingProcessInfo[]>("find_locking_processes", { targetPath }),
  prepareForceDeletePlan: (targetPath: string) =>
    call<ForceDeletePlanPreview>("prepare_force_delete_plan", { targetPath }),
  executeForceDeletePlan: (planId: string, mode: "quarantine" | "permanent") =>
    call<ForceDeleteResult>("execute_force_delete_plan", { planId, mode }),
  terminateForceDeleteLockingProcess: (planId: string, pid: number, force: boolean) =>
    call<ProcessTerminateResult>("terminate_force_delete_locking_process", { planId, pid, force }),
  prepareKillProcessPlan: (exePath: string) =>
    call<KillProcessPlanPreview>("prepare_kill_process_plan", { exePath }),
  executeKillProcessPlan: (planId: string, pids: number[], force: boolean) =>
    call<ProcessTerminateResult[]>("execute_kill_process_plan", { planId, pids, force }),
  listCleanupProviders: () => call<CleanupProviderDef[]>("list_cleanup_providers"),
  inspectCleanableDirectory: (path: string) =>
    call<CleanableInspection>("inspect_cleanable_directory", { path }),
  queryDirectoryChildren: (query: DirectoryQuery) =>
    call<DirectoryPage>("query_directory_children", { query }),
  searchIndexedFiles: (query: SearchQuery) =>
    call<SearchResultPage>("search_indexed_files", { query }),
  searchIndexStatus: () => call<SearchIndexStatus>("search_index_status"),
  buildSearchIndex: () => call<SearchIndexStatus>("build_search_index"),
  cancelSearchIndexBuild: () => call<SearchIndexStatus>("cancel_search_index_build"),
  querySearchIndex: (options: SearchQueryOptions) =>
    call<SearchIndexPage>("query_search_index", { options }),
  exportSearchResults: (
    options: SearchQueryOptions,
    format: SearchExportFormat,
    destination: string,
    selected?: string[],
  ) =>
    call<SearchExportReport>("export_search_results", {
      options,
      format,
      destination,
      selected,
    }),
  getScanIndexStats: (jobId: string) =>
    call<IndexStats>("get_scan_index_stats", { jobId }),
  resolveCursorTarget: () => call<HunterTargetInfo | null>("resolve_cursor_target"),
  getSystemSpecs: () => call<SystemSpecs>("get_system_specs"),
  listStartupItems: () => call<StartupItem[]>("list_startup_items"),
  setStartupItemEnabled: (id: string, enabled: boolean) =>
    call<StartupItem>("set_startup_item_enabled", { id, enabled }),
  scanDeadEntries: () => call<DeadEntryScanReport>("scan_dead_entries"),
  prepareDeadStartupRemoval: (startupId: string) =>
    call<DeadStartupPlan>("prepare_dead_startup_removal", { startupId }),
  executeDeadStartupRemoval: (planId: string, confirmedLocation: string) =>
    call<DeadStartupRemovalReport>("execute_dead_startup_removal", { planId, confirmedLocation }),
  capturePerformanceSnapshot: (forceStartup = false) =>
    call<PerformanceSnapshot>("capture_performance_snapshot", { forceStartup }),
  sampleLivePerformance: (includeProcesses = false) =>
    call<LivePerformance>("sample_live_performance", { includeProcesses }),
  readHardwareProfile: () => call<HardwareProfile>("read_hardware_profile"),
  readThermalSensors: () => call<ThermalSnapshot>("read_thermal_sensors"),
  prepareEndTask: (pid: number) => call<EndTaskPlanPreview>("prepare_end_task", { pid }),
  executeEndTask: (planId: string, force: boolean) =>
    call<EndTaskReport>("execute_end_task", { planId, force }),
  listPerformanceBaselines: () => call<PerformanceBaseline[]>("list_performance_baselines"),
  recordPerformanceBaseline: (label: string) =>
    call<PerformanceBaseline>("record_performance_baseline", { label }),
  startPerformanceTrace: () => call<PerformanceTraceStatus>("start_performance_trace"),
  stopPerformanceTrace: () => call<PerformanceTraceStatus>("stop_performance_trace"),
  openPerformanceSettings: (page: string) =>
    call<void>("open_performance_settings", { page }),
  /** Opens Cyron's Ko-fi page in the default browser. The URL is fixed in the backend. */
  openSupportPage: () => call<void>("open_performance_settings", { page: "support" }),
  /** Opens the GitHub repository in the default browser. The URL is fixed in the backend. */
  openRepositoryPage: () => call<void>("open_performance_settings", { page: "repository" }),
};

let cacheRequest: Promise<CacheInventory> | null = null;
let appsRequest: Promise<AppInventory> | null = null;

/**
 * Application discovery walks multiple registry hives and package inventories.
 * Concurrent callers share a single request. Pass force=true to reload.
 */
export function loadInstalledApps(force = false): Promise<AppInventory> {
  if (force) appsRequest = null;
  if (!appsRequest) {
    let request: Promise<AppInventory>;
    request = api.listInstalledApps().catch((error: unknown) => {
      if (appsRequest === request) appsRequest = null;
      throw error;
    });
    appsRequest = request;
  }
  return appsRequest;
}

export function invalidateInstalledApps(): void {
  appsRequest = null;
}

/**
 * Cache discovery walks every known tool location, so concurrent pages share a
 * single request. Pass force to measure again after files changed.
 */
export function loadCaches(force = false): Promise<CacheInventory> {
  if (force) cacheRequest = null;
  if (!cacheRequest) {
    let request: Promise<CacheInventory>;
    request = api.listCaches().catch((error: unknown) => {
      // A failed older request must not clear a newer forced refresh.
      if (cacheRequest === request) cacheRequest = null;
      throw error;
    });
    cacheRequest = request;
  }
  return cacheRequest;
}

export function invalidateCaches(): void {
  cacheRequest = null;
}

/** A cleanup run changed cache folders on disk, so measured sizes are stale. */
export function cachesChanged(): void {
  cacheRequest = null;
}
