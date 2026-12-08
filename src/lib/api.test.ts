import { beforeEach, describe, expect, it, vi } from "vitest";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import {
  api,
  BACKEND_OFFLINE,
  errorMessage,
  invalidateCaches,
  invalidateInstalledApps,
  isDesktop,
  loadCaches,
  loadInstalledApps,
} from "./api";
import { SCAN_EVENT, type AppInventory, type CacheInventory } from "./types";

function setDesktop(enabled: boolean) {
  if (enabled) {
    Object.defineProperty(globalThis, "window", {
      configurable: true,
      value: { __TAURI_INTERNALS__: {} },
    });
  } else {
    Reflect.deleteProperty(globalThis, "window");
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const inventory = (scannedAt: number): CacheInventory => ({
  targets: [],
  totalSize: 0,
  totalSafe: 0,
  totalCaution: 0,
  totalProtected: 0,
  scannedAt,
  warnings: [],
});

beforeEach(() => {
  invoke.mockReset();
  setDesktop(true);
  invalidateCaches();
  invalidateInstalledApps();
});

describe("Tauri IPC contract", () => {
  it("uses the Rust command names and camelCase payloads", async () => {
    const options = { includeHidden: true, exclusions: [], collectTree: true, maxDepth: 8 };
    const calls = [
      { run: () => api.listInstalledApps(), command: "list_installed_apps", args: undefined },
      { run: () => api.listVolumes(), command: "list_volumes", args: undefined },
      { run: () => api.listCaches(), command: "list_caches", args: undefined },
      { run: () => api.startScan("job-1", "C:\\scan", options), command: "start_scan", args: { jobId: "job-1", path: "C:\\scan", options } },
      { run: () => api.cancelScan("job-1"), command: "cancel_scan", args: { jobId: "job-1" } },
      { run: () => api.measurePath("C:\\scan"), command: "measure_path", args: { path: "C:\\scan" } },
      { run: () => api.revealPath("C:\\scan"), command: "reveal_path", args: { path: "C:\\scan" } },
      { run: () => api.getHistory(), command: "get_history", args: undefined },
      { run: () => api.clearHistory(), command: "clear_history", args: undefined },
    ];

    for (const { run, command, args } of calls) {
      invoke.mockClear();
      invoke.mockResolvedValue(undefined);
      await run();
      expect(invoke).toHaveBeenCalledExactlyOnceWith(command, args);
    }
    expect(SCAN_EVENT).toBe("cyron-scan-progress");
  });

  it("uses the native search index command names and payloads", async () => {
    const options = {
      query: "report ext:pdf",
      matchCase: false,
      wholeWord: false,
      matchPath: false,
      regex: false,
      filter: "all" as const,
      sort: "name" as const,
      descending: false,
      offset: 0,
      limit: 100,
    };
    const calls = [
      { run: () => api.searchIndexStatus(), command: "search_index_status", args: undefined },
      { run: () => api.buildSearchIndex(), command: "build_search_index", args: undefined },
      {
        run: () => api.cancelSearchIndexBuild(),
        command: "cancel_search_index_build",
        args: undefined,
      },
      {
        run: () => api.querySearchIndex(options),
        command: "query_search_index",
        args: { options },
      },
      {
        run: () =>
          api.exportSearchResults(options, "csv", "C:\\Users\\me\\results.csv", [
            "C:\\Users\\me\\report.pdf",
          ]),
        command: "export_search_results",
        args: {
          options,
          format: "csv",
          destination: "C:\\Users\\me\\results.csv",
          selected: ["C:\\Users\\me\\report.pdf"],
        },
      },
    ];

    for (const { run, command, args } of calls) {
      invoke.mockClear();
      invoke.mockResolvedValue(undefined);
      await run();
      expect(invoke).toHaveBeenCalledExactlyOnceWith(command, args);
    }
  });

  it("uses the cleanup command names and payloads", async () => {
    const calls = [
      { run: () => api.previewCleanup(["user-temp", "npm-cache"]), command: "preview_cleanup", args: { targetIds: ["user-temp", "npm-cache"], exclusions: [] } },
      { run: () => api.startCleanup("plan-1", ["user-temp"]), command: "start_cleanup", args: { planId: "plan-1", targetIds: ["user-temp"] } },
      { run: () => api.getCleanupMode(), command: "get_cleanup_mode", args: undefined },
      { run: () => api.setCleanupMode(true), command: "set_cleanup_mode", args: { readOnly: true } },
      { run: () => api.listQuarantine(), command: "list_quarantine", args: undefined },
      { run: () => api.restoreQuarantine("run-1"), command: "restore_quarantine", args: { runId: "run-1" } },
      { run: () => api.purgeQuarantine("run-1"), command: "purge_quarantine", args: { runId: "run-1" } },
      { run: () => api.getCleanupLog(), command: "get_cleanup_log", args: undefined },
    ];

    for (const { run, command, args } of calls) {
      invoke.mockClear();
      invoke.mockResolvedValue(undefined);
      await run();
      expect(invoke).toHaveBeenCalledExactlyOnceWith(command, args);
    }
  });

  it("uses the Phase 3 developer project command names and payloads", async () => {
    const calls = [
      {
        run: () => api.scanDeveloperStorage(["C:\\code"], ["C"]),
        command: "scan_developer_storage",
        args: { roots: ["C:\\code"], driveLetters: ["C"] },
      },
      {
        run: () => api.scanDeveloperStorage([], undefined),
        command: "scan_developer_storage",
        args: { roots: [] },
      },
      {
        run: () => api.previewDeveloperCleanup("devscan-1", ["artifact-1"], ["C:\\keep"]),
        command: "preview_developer_cleanup",
        args: { scanId: "devscan-1", artifactIds: ["artifact-1"], exclusions: ["C:\\keep"] },
      },
      {
        run: () => api.verifyDeveloperCleanup("devscan-1", ["artifact-1"]),
        command: "verify_developer_cleanup",
        args: { scanId: "devscan-1", artifactIds: ["artifact-1"] },
      },
    ];

    for (const { run, command, args } of calls) {
      invoke.mockClear();
      invoke.mockResolvedValue(undefined);
      await run();
      expect(invoke).toHaveBeenCalledExactlyOnceWith(command, args);
    }
  });

  it("uses the Phase 4 uninstall and leftover commands and payloads", async () => {
    const calls = [
      { run: () => api.discoverAppProcesses("app-1"), command: "discover_app_processes", args: { appId: "app-1" } },
      { run: () => api.terminateAppProcesses("app-1", [1234, 5678], false), command: "terminate_app_processes", args: { appId: "app-1", pids: [1234, 5678], force: false } },
      { run: () => api.parseUninstallCommand("C:\\Program Files\\App\\uninstall.exe /S"), command: "parse_uninstall_command", args: { rawCommand: "C:\\Program Files\\App\\uninstall.exe /S" } },
      { run: () => api.prepareUninstall("app-1", false), command: "prepare_uninstall", args: { appId: "app-1", quiet: false } },
      { run: () => api.executeUninstall("app-1", "plan-1", 60), command: "execute_uninstall", args: { appId: "app-1", planId: "plan-1", timeoutSecs: 60 } },
      { run: () => api.scanAppLeftovers("app-1"), command: "scan_app_leftovers", args: { appId: "app-1" } },
      { run: () => api.cleanAppLeftovers("app-1", "plan-1", ["c1"]), command: "clean_app_leftovers", args: { appId: "app-1", planId: "plan-1", candidateIds: ["c1"] } },
      { run: () => api.snapshotAppIdentity("app-1"), command: "snapshot_app_identity", args: { appId: "app-1" } },
      { run: () => api.prepareStoreUninstall("store|Microsoft.Test_abc"), command: "prepare_store_uninstall", args: { appId: "store|Microsoft.Test_abc" } },
      { run: () => api.executeStoreUninstall("store-plan-1"), command: "execute_store_uninstall", args: { planId: "store-plan-1" } },
      { run: () => api.prepareForcedRemovalCleanup("app-1"), command: "prepare_forced_removal_cleanup", args: { appId: "app-1" } },
      { run: () => api.executeForcedRemovalCleanup("plan-1", "HKCU\\test"), command: "execute_forced_removal_cleanup", args: { planId: "plan-1", confirmedKeyPath: "HKCU\\test" } },
      { run: () => api.prepareBrokenInventoryCleanup("app-1"), command: "prepare_broken_inventory_cleanup", args: { appId: "app-1" } },
      { run: () => api.executeBrokenInventoryCleanup("plan-1", "HKCU\\test"), command: "execute_broken_inventory_cleanup", args: { planId: "plan-1", confirmedKeyPath: "HKCU\\test" } },
      { run: () => api.restoreRegistryBackup("run-1"), command: "restore_registry_backup", args: { runId: "run-1", overwriteConflict: false } },
      { run: () => api.prepareBatchUninstall(["app-1", "app-2"], false), command: "prepare_batch_uninstall", args: { appIds: ["app-1", "app-2"], quiet: false } },
      { run: () => api.executeBatchUninstall("batch-plan-1"), command: "execute_batch_uninstall", args: { planId: "batch-plan-1" } },
      { run: () => api.getStartupRoute(), command: "get_startup_route", args: undefined },
      { run: () => api.getExplorerIntegrationStatus(), command: "get_explorer_integration_status", args: undefined },
      { run: () => api.setExplorerIntegration(true, false), command: "set_explorer_integration", args: { standard: true, advanced: false } },
      { run: () => api.repairExplorerIntegration(), command: "repair_explorer_integration", args: undefined },
      { run: () => api.findLockingProcesses("C:\\test.txt"), command: "find_locking_processes", args: { targetPath: "C:\\test.txt" } },
      { run: () => api.prepareForceDeletePlan("C:\\test.txt"), command: "prepare_force_delete_plan", args: { targetPath: "C:\\test.txt" } },
      { run: () => api.executeForceDeletePlan("plan-1", "quarantine"), command: "execute_force_delete_plan", args: { planId: "plan-1", mode: "quarantine" } },
      { run: () => api.terminateForceDeleteLockingProcess("plan-1", 1234, false), command: "terminate_force_delete_locking_process", args: { planId: "plan-1", pid: 1234, force: false } },
      { run: () => api.prepareKillProcessPlan("C:\\app.exe"), command: "prepare_kill_process_plan", args: { exePath: "C:\\app.exe" } },
      { run: () => api.executeKillProcessPlan("plan-1", [1234], true), command: "execute_kill_process_plan", args: { planId: "plan-1", pids: [1234], force: true } },
      { run: () => api.listCleanupProviders(), command: "list_cleanup_providers", args: undefined },
      { run: () => api.inspectCleanableDirectory("C:\\cache"), command: "inspect_cleanable_directory", args: { path: "C:\\cache" } },
      {
        run: () => api.queryDirectoryChildren({ jobId: "job-1", dirPath: "C:\\scan", page: 1, pageSize: 50 }),
        command: "query_directory_children",
        args: { query: { jobId: "job-1", dirPath: "C:\\scan", page: 1, pageSize: 50 } },
      },
      {
        run: () => api.searchIndexedFiles({ jobId: "job-1", query: "test", limit: 20, offset: 0 }),
        command: "search_indexed_files",
        args: { query: { jobId: "job-1", query: "test", limit: 20, offset: 0 } },
      },
      {
        run: () => api.getScanIndexStats("job-1"),
        command: "get_scan_index_stats",
        args: { jobId: "job-1" },
      },
      { run: () => api.resolveCursorTarget(), command: "resolve_cursor_target", args: undefined },
      { run: () => api.getSystemSpecs(), command: "get_system_specs", args: undefined },
      { run: () => api.listStartupItems(), command: "list_startup_items", args: undefined },
      { run: () => api.setStartupItemEnabled("startup-1", false), command: "set_startup_item_enabled", args: { id: "startup-1", enabled: false } },
      { run: () => api.scanDeadEntries(), command: "scan_dead_entries", args: undefined },
      { run: () => api.prepareDeadStartupRemoval("startup-1"), command: "prepare_dead_startup_removal", args: { startupId: "startup-1" } },
      {
        run: () => api.executeDeadStartupRemoval("dead-plan-1", "HKCU Run"),
        command: "execute_dead_startup_removal",
        args: { planId: "dead-plan-1", confirmedLocation: "HKCU Run" },
      },
      { run: () => api.readHardwareProfile(), command: "read_hardware_profile", args: undefined },
      { run: () => api.readThermalSensors(), command: "read_thermal_sensors", args: undefined },
      { run: () => api.prepareEndTask(4242), command: "prepare_end_task", args: { pid: 4242 } },
      { run: () => api.executeEndTask("end-task-1", true), command: "execute_end_task", args: { planId: "end-task-1", force: true } },
      { run: () => api.capturePerformanceSnapshot(), command: "capture_performance_snapshot", args: { forceStartup: false } },
      { run: () => api.capturePerformanceSnapshot(true), command: "capture_performance_snapshot", args: { forceStartup: true } },
      { run: () => api.listPerformanceBaselines(), command: "list_performance_baselines", args: undefined },
      { run: () => api.recordPerformanceBaseline("Before cleanup"), command: "record_performance_baseline", args: { label: "Before cleanup" } },
      { run: () => api.startPerformanceTrace(), command: "start_performance_trace", args: undefined },
      { run: () => api.stopPerformanceTrace(), command: "stop_performance_trace", args: undefined },
      { run: () => api.openPerformanceSettings("task-manager"), command: "open_performance_settings", args: { page: "task-manager" } },
      { run: () => api.openSupportPage(), command: "open_performance_settings", args: { page: "support" } },
      { run: () => api.openRepositoryPage(), command: "open_performance_settings", args: { page: "repository" } },
    ];

    for (const { run, command, args } of calls) {
      invoke.mockClear();
      invoke.mockResolvedValue(undefined);
      await run();
      expect(invoke).toHaveBeenCalledExactlyOnceWith(command, args);
    }
  });

  it("sends Settings exclusions with a preview so the backend can enforce them", async () => {
    invoke.mockResolvedValue(undefined);
    await api.previewCleanup(["user-temp"], ["C:\\keep"]);
    expect(invoke).toHaveBeenCalledExactlyOnceWith("preview_cleanup", {
      targetIds: ["user-temp"],
      exclusions: ["C:\\keep"],
    });
  });

  it("surfaces the backend refusal message for a cleanup execution", async () => {
    invoke.mockRejectedValue("Read-only mode is on. Enable cleaning in Settings first.");
    await expect(api.startCleanup("plan-1", ["user-temp"])).rejects.toMatch(/read-only/i);
  });

  it("rejects calls outside Tauri with the actionable offline message", async () => {
    setDesktop(false);
    expect(isDesktop()).toBe(false);
    await expect(api.listVolumes()).rejects.toThrow(BACKEND_OFFLINE);
    expect(invoke).not.toHaveBeenCalled();
  });
});

describe("cache request sharing", () => {
  it("shares concurrent requests and reuses the settled result", async () => {
    const request = deferred<CacheInventory>();
    invoke.mockReturnValue(request.promise);
    const first = loadCaches();
    const second = loadCaches();
    expect(invoke).toHaveBeenCalledTimes(1);
    request.resolve(inventory(10));
    await expect(first).resolves.toEqual(inventory(10));
    await expect(second).resolves.toEqual(inventory(10));
    await expect(loadCaches()).resolves.toEqual(inventory(10));
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("forces a fresh request without allowing an older rejection to evict it", async () => {
    const older = deferred<CacheInventory>();
    const fresh = deferred<CacheInventory>();
    invoke.mockReturnValueOnce(older.promise).mockReturnValueOnce(fresh.promise);
    const oldCall = loadCaches();
    const freshCall = loadCaches(true);
    expect(invoke).toHaveBeenCalledTimes(2);
    older.reject(new Error("old failure"));
    await expect(oldCall).rejects.toThrow("old failure");
    fresh.resolve(inventory(20));
    await expect(freshCall).resolves.toEqual(inventory(20));
    await expect(loadCaches()).resolves.toEqual(inventory(20));
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("retries after failure and invalidation leaves existing callers intact", async () => {
    const failed = deferred<CacheInventory>();
    const pending = deferred<CacheInventory>();
    const fresh = deferred<CacheInventory>();
    invoke.mockReturnValueOnce(failed.promise).mockReturnValueOnce(pending.promise).mockReturnValueOnce(fresh.promise);

    const first = loadCaches();
    failed.reject({ message: "measurement unavailable" });
    await expect(first).rejects.toEqual({ message: "measurement unavailable" });
    const waiting = loadCaches();
    invalidateCaches();
    const afterInvalidation = loadCaches();
    expect(invoke).toHaveBeenCalledTimes(3);
    pending.resolve(inventory(30));
    await expect(waiting).resolves.toEqual(inventory(30));
    fresh.resolve(inventory(40));
    await expect(afterInvalidation).resolves.toEqual(inventory(40));
  });
});

describe("installed apps request sharing and invalidation", () => {
  const sampleApps = (count: number): AppInventory => ({
    apps: Array.from({ length: count }, (_, i) => ({
      id: `app-${i}`,
      name: `App ${i}`,
      publisher: "Publisher",
      version: "1.0",
      installDate: "2026-01-01",
      estimatedSize: 1024,
      installLocation: `C:\\App-${i}`,
      uninstallString: `C:\\App-${i}\\uninst.exe`,
      quietUninstallString: null,
      modifyPath: null,
      isProtected: false,
      isSystemComponent: false,
      source: "win32" as const,
      scope: "machine" as const,
      hive: "machine-64" as const,
      registryKey: `HKLM\\Software\\App-${i}`,
      uninstallSupport: "standard" as const,
    })),
    warnings: [],
  });

  it("shares concurrent requests and reuses the cached inventory", async () => {
    const request = deferred<AppInventory>();
    invoke.mockReturnValue(request.promise);
    const first = loadInstalledApps();
    const second = loadInstalledApps();
    expect(invoke).toHaveBeenCalledTimes(1);
    request.resolve(sampleApps(3));
    await expect(first).resolves.toEqual(sampleApps(3));
    await expect(second).resolves.toEqual(sampleApps(3));
    await expect(loadInstalledApps()).resolves.toEqual(sampleApps(3));
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("forces a fresh request when force=true or invalidateInstalledApps is called", async () => {
    const older = deferred<AppInventory>();
    const fresh = deferred<AppInventory>();
    invoke.mockReturnValueOnce(older.promise).mockReturnValueOnce(fresh.promise);
    const oldCall = loadInstalledApps();
    older.resolve(sampleApps(2));
    await expect(oldCall).resolves.toEqual(sampleApps(2));

    invalidateInstalledApps();
    const freshCall = loadInstalledApps();
    expect(invoke).toHaveBeenCalledTimes(2);
    fresh.resolve(sampleApps(5));
    await expect(freshCall).resolves.toEqual(sampleApps(5));
  });
});

describe("errorMessage", () => {
  it("normalizes strings, Errors, and structured rejection objects", () => {
    expect(errorMessage("  denied  ")).toBe("denied");
    expect(errorMessage(new Error("disk unavailable"))).toBe("disk unavailable");
    expect(errorMessage({ message: "permission denied" })).toBe("permission denied");
    expect(errorMessage({ code: 17, reason: "busy" })).toBe('{"code":17,"reason":"busy"}');
    expect(errorMessage({ message: { message: "nested" } })).toBe("nested");
    expect(errorMessage(null)).toBe("An unexpected error occurred.");
    expect(errorMessage({})).toBe("An unexpected error occurred.");
  });
});
