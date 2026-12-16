# Architecture

Cyron is a Tauri v2 app for Windows with a React frontend and a Rust backend. Scanning is read-only. Anything that changes the PC goes through a plan you review first. Safety rules are in [SECURITY.md](SECURITY.md). This page covers how the parts fit.

## Stack

| Part | Choice |
| --- | --- |
| Window | Tauri v2, one window, 1320×860, minimum 1000×680 |
| Frontend | React 19, TypeScript, Vite 7, no router |
| Backend | Rust, `windows-sys`, `winreg`, `sha2`; Tauri dialog, updater and process plugins |
| Storage | localStorage for preferences; JSON files and `quarantine/` in app data |
| Tests | Vitest, `cargo test`, WebdriverIO against the real window |

## Layout

```text
src/
  App.tsx            shell, sidebar, view switching
  components/        shared UI, list toolbar, context menu
  features/          one folder per area
  lib/               typed IPC (api.ts, types.ts), filters, treemap, settings
  styles/            tokens.css, app.css
src-tauri/src/       backend modules
src-tauri/tests/     security, stress and live integration tests
scripts/             build, verification and release tools
```

## Backend modules

| Module | Does |
| --- | --- |
| `apps.rs`, `store.rs` | Installed apps: registry, Store/MSIX, Steam, portable |
| `app_history.rs` | Installed and removed app records |
| `scan.rs`, `fs.rs`, `mft.rs`, `index.rs` | Disk scanning and the queryable scan index |
| `duplicates.rs` | Duplicate detection |
| `storage.rs`, `volumes.rs` | Categories, file age, drive capacity |
| `caches.rs`, `providers.rs` | Cache catalog and declarative providers |
| `devscan.rs` | Project build folders |
| `cleanup.rs` | Preview, quarantine, restore, purge, log |
| `analyzer_actions.rs` | Reviewed recycle and permanent delete |
| `uninstall.rs`, `leftovers.rs` | Uninstallers, leftovers, registry backup |
| `process.rs` | Process discovery and guarded termination |
| `health.rs` | Dead startup and uninstall entries |
| `explorer.rs` | Right-click verbs, force delete, file locks |
| `hunter.rs` | Find by window |
| `searchindex.rs` | File index and query engine |
| `perf.rs`, `perf_live.rs`, `hardware.rs` | Diagnostics, live sampling, hardware |
| `privileges.rs`, `system.rs` | Elevation and system facts |
| `history.rs` | Scan and cleanup history |
| `mcp.rs` | [MCP server](MCP.md) |
| `commands.rs`, `lib.rs` | Validated IPC, plan registries, state |

## Scanning

`auto` uses the NTFS MFT reader only for a drive root, and reading the MFT needs administrator rights. It reads the whole volume, so it is slower for a subfolder (System32: 3.91 s against 0.28 s walking). Otherwise Cyron walks directories with `GetFileInformationByHandleEx`, falling back to `std::fs`. Results say which method ran and why.

Scans skip reparse points, count hard links once (up to a million file IDs), and cap depth, tree nodes, extensions and errors to bound memory. Totals cover the whole walk. Cancelling returns partial results.

Duplicates are grouped by size, compared by the first and last 4 KiB, then confirmed with a full SHA-256. The default minimum size is 1 MiB, and reports hold 200 groups of 50 files.

## Cleanup

1. The preview takes catalog IDs. Project cleanup takes artifact IDs from a scan held for one hour. The frontend sends no paths.
2. `guard_path` refuses relative paths, drive and top-level folders, environment roots and anything containing a protected location.
3. The preview becomes a single-use plan that expires in 10 minutes.
4. Execution rescans, checks each file is a regular file inside its target, and moves it to `quarantine/<run-id>/`. Cross-drive moves use `MoveFileExW` with write-through and never overwrite.
5. The manifest is written as files move, so an interrupted run can be restored.

Restore never overwrites. Purge deletes only manifest items still inside the batch.

## Uninstall and Store apps

Uninstall commands come from the registry and run from a 10-minute, single-use plan. Cyron then checks the inventory: exit 0 with the product still registered is `remaining`; 1605 and 1614 count as removed only if a complete inventory agrees; 3010 and 1641 mean restart.

Store packages are listed through the Windows Runtime `PackageManager` (registry fallback) and removed for the current user only, never machine-wide or through a shell. Live Store removal is **unverified**.

## Search index

`searchindex.rs` walks fixed drives with up to four workers and keeps metadata in compact arrays, rebuilding paths on demand. The index is saved by atomic replace, loaded in the background and kept current by one `ReadDirectoryChangesW` watcher per drive. A rebuild happens off to the side, then swaps in. Queries are parsed and paged in Rust.

## Frontend

`App.tsx` keeps visited views mounted, so a running scan survives navigation. The sidebar has Home, Search, Applications, Storage & Cleanup, Performance and History & Recovery, with Settings in the footer. Visual rules are in [DESIGN.md](DESIGN.md).

`lib/api.ts` is the only IPC boundary. The treemap is plain TypeScript drawn on one canvas. Lists share `listView.ts`, `ListToolbar` and `ContextMenu`, and menu actions call the same handlers as row buttons, so they keep the same review steps.

## Releases and tests

`.github/workflows/ci.yml` runs typecheck, tests and build. `release.yml` packages releases, using `src-tauri/tauri.release.conf.json` for updater signatures and `scripts/generate-updater-manifest.mjs` for `latest.json`.

`tests/security.rs` covers protected paths, link swaps, shell rejection and termination limits. `npm run test:desktop` drives the compiled window. Scan timings are in [BENCHMARKS.md](BENCHMARKS.md).

Not built yet: MFT scanning above about 4.9 million records, and scheduled task or service leftovers.

## IPC commands

Payloads are camelCase, mirrored in `src/lib/types.ts`. Changes run from server-held plan IDs.

| Command | Arguments | Returns |
| --- | --- | --- |
| `list_installed_apps` | none | `AppInventory { apps, warnings }` |
| `list_removed_apps` | none | `InstalledApp[]` |
| `list_volumes` | none | `VolumeInfo[]` |
| `list_caches` | `driveLetters[]?` | `CacheInventory` |
| `scan_developer_storage` | `roots[]?`, `driveLetters[]?` | `DeveloperStorageScan` |
| `preview_developer_cleanup` | `scanId`, `artifactIds[]`, `exclusions[]?` | `CleanupPreview` |
| `verify_developer_cleanup` | `scanId`, `artifactIds[]` | `DeveloperCleanupVerification` |
| `prepare_analyzer_action` | `paths[]`, `operation` | `AnalyzerActionPreview` |
| `execute_analyzer_action` | `planId` | `AnalyzerActionReport` |
| `cancel_analyzer_action` | `planId` | none |
| `start_scan` | `jobId`, `path`, `options` | `ScanResult` |
| `cancel_scan` | `jobId` | none |
| `start_duplicate_scan` | `jobId`, `path`, `options` | `DuplicateReport` |
| `cancel_duplicate_scan` | `jobId` | none |
| `measure_path` | `path` | `Measured` |
| `reveal_path` | `path` | none |
| `get_history` | none | `HistoryEntry[]` |
| `clear_history` | none | none |
| `get_cleanup_mode` | none | `bool` |
| `set_cleanup_mode` | `readOnly` | `bool` |
| `get_administrator_mode` | none | `bool` |
| `restart_with_administrator_mode` | `elevated` | `bool` |
| `preview_cleanup` | `targetIds[]`, `exclusions[]?` | `CleanupPreview` |
| `preview_remnant_cleanup` | `appId`, `planId`, `candidateIds[]`, `exclusions[]`, `driveLetters[]` | `CleanupPreview` |
| `start_cleanup` | `planId`, `targetIds[]` | `CleanupReport` |
| `list_quarantine` | none | `QuarantineBatch[]` |
| `restore_quarantine` | `runId` | `RestoreReport` |
| `purge_quarantine` | `runId` | `PurgeReport` |
| `get_cleanup_log` | none | `CleanupLogEntry[]` |
| `prepare_uninstall` | `appId`, `quiet` | `UninstallPlan` |
| `prepare_batch_uninstall` | `appIds[]`, `quiet` | `BatchUninstallPlan` |
| `discover_app_processes` | `appId` | `AppProcess[]` |
| `terminate_app_processes` | `appId`, `pids[]`, `force` | `ProcessTerminateResult[]` |
| `parse_uninstall_command` | `rawCommand` | `ParsedUninstallCommand` |
| `execute_uninstall` | `appId`, `planId`, `timeoutSecs?` | `UninstallExecutionResult` |
| `list_app_history` | none | `AppHistoryRecord[]` |
| `prepare_store_uninstall` | `appId` | `StoreUninstallPlan` |
| `execute_store_uninstall` | `planId` | `StoreUninstallResult` |
| `scan_app_leftovers` | `appId` | `LeftoverScanReport` |
| `scan_named_remnants` | `appName`, `publisher?`, `installLocation?` | `LeftoverScanReport` |
| `clean_app_leftovers` | `appId`, `planId`, `candidateIds[]` | `LeftoverCleanReport` |
| `execute_batch_uninstall` | `planId` | `BatchUninstallReport` |
| `cancel_batch_uninstall` | `planId` | none |
| `get_startup_route` | none | `StartupRoute \| null` |
| `get_explorer_integration_status` | none | `ExplorerIntegrationStatus` |
| `set_explorer_integration` | `standard`, `advanced` | none |
| `repair_explorer_integration` | none | none |
| `list_cleanup_providers` | none | `CleanupProviderDef[]` |
| `inspect_cleanable_directory` | `path` | `CleanableInspection` |
| `query_directory_children` | `query` | `DirectoryPage` |
| `search_indexed_files` | `query` | `SearchResultPage` |
| `get_scan_index_stats` | `jobId` | `IndexStats` |
| `search_index_status` | none | `SearchIndexStatus` |
| `build_search_index` | none | `SearchIndexStatus` |
| `cancel_search_index_build` | none | `SearchIndexStatus` |
| `query_search_index` | `options` | `SearchIndexPage` |
| `export_search_results` | `options`, `format`, `destination`, `selected?` | `SearchExportReport` |
| `snapshot_app_identity` | `appId` | `InstalledApp` |
| `prepare_broken_inventory_cleanup` | `appId` | `BrokenEntryPlan` |
| `execute_broken_inventory_cleanup` | `planId`, `confirmedKeyPath` | `LeftoverCleanReport` |
| `prepare_forced_removal_cleanup` | `appId` | `BrokenEntryPlan` |
| `execute_forced_removal_cleanup` | `planId`, `confirmedKeyPath` | `LeftoverCleanReport` |
| `restore_registry_backup` | `runId`, `overwriteConflict?` | `RegistryRestoreReport` |
| `resolve_cursor_target` | none | `HunterTargetInfo \| null` |
| `get_system_specs` | none | `SystemSpecs` |
| `list_startup_items` | none | `StartupItem[]` |
| `set_startup_item_enabled` | `id`, `enabled` | `StartupItem` |
| `scan_dead_entries` | none | `DeadEntryScanReport` |
| `prepare_dead_startup_removal` | `startupId` | `DeadStartupPlan` |
| `execute_dead_startup_removal` | `planId`, `confirmedLocation` | `DeadStartupRemovalReport` |
| `capture_performance_snapshot` | `forceStartup?` | `PerformanceSnapshot` |
| `sample_live_performance` | `includeProcesses?` | `LivePerformance` |
| `read_hardware_profile` | none | `HardwareProfile` |
| `read_thermal_sensors` | none | `ThermalSnapshot` |
| `prepare_end_task` | `pid` | `EndTaskPlanPreview` |
| `execute_end_task` | `planId`, `force` | `EndTaskReport` |
| `list_performance_baselines` | none | `PerformanceBaseline[]` |
| `record_performance_baseline` | `label` | `PerformanceBaseline` |
| `start_performance_trace` | none | `PerformanceTraceStatus` |
| `stop_performance_trace` | none | `PerformanceTraceStatus` |
| `open_performance_settings` | `page` | none |
| `prepare_force_delete_plan` | `targetPath` | `ForceDeletePlanPreview` |
| `execute_force_delete_plan` | `planId`, `mode` | `ForceDeleteResult` |
| `terminate_force_delete_locking_process` | `planId`, `pid`, `force` | `ProcessTerminateResult` |
| `prepare_kill_process_plan` | `exePath` | `KillProcessPlanPreview` |
| `execute_kill_process_plan` | `planId`, `pids[]`, `force` | `ProcessTerminateResult[]` |
| `find_locking_processes` | `targetPath` | `LockingProcessInfo[]` |
