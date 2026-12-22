# AGENTS.md — Cyron Uninstaller

Canonical architectural invariants, safety rules, and developer commands for AI coding agents and human contributors.

## What this is

Cyron is a Windows desktop application (Tauri v2 + Rust backend, React 19 + TypeScript frontend) combining deep uninstallation (Revo-style), visual disk exploration (WinDirStat/WizTree-style), and review-first developer/AI cache cleaning (BleachBit-style) with transparent risk communication, crash-consistent quarantine, and zero telemetry.

## Stack & Platform

- **Backend:** Tauri v2, Rust (`windows-sys`, `winreg`, `tauri-plugin-dialog`, `sha2`). Windows 10/11 x64 only. Win32 APIs are called unconditionally; there is no cross-platform layer.
- **Frontend:** React 19, TypeScript, Vite 7. No router, no external chart library. Hand-built design tokens (`src/styles/tokens.css`, `src/styles/app.css`) and primitives (`src/components/ui.tsx`).
- **List views:** Sort, filter and right-click menus come from `src/lib/listView.ts`, `src/components/ListToolbar.tsx` and `src/components/ContextMenu.tsx`. Bulk controls use `src/components/BulkSelection.tsx` and pass visible, eligible rows to existing review flows. Keep protected rows out of mutations and hidden rows out of plans.
- **Toolchain:** MSVC is mandatory. Use `node scripts/msvc-env.mjs` for all Cargo and Tauri commands to avoid Git's coreutils `link.exe` shadowing the MSVC linker.

## Architectural Invariants (Non-Negotiable)

1. **IPC Surface:** 87 commands in `src-tauri/src/commands.rs`, registered in `lib.rs`. Payloads use `#[serde(rename_all = "camelCase")]`; `src/lib/types.ts` mirrors the contract. Change both together. Never accept free-form execution commands from the frontend.
2. **Scanner is Strictly Read-Only:** Directory walk (`fs.rs`, `scan.rs`), direct NTFS MFT reader (`mft.rs`), duplicate finder (`duplicates.rs`), storage categorization (`storage.rs`), developer project scanning (`devscan.rs`), and the native search index (`searchindex.rs`) never modify the indexed filesystem. Reparse points (junctions, symlinks) are never followed. The search index persists only its own regenerable metadata cache (`search-index.bin`) under the application data directory; it opens indexed files for metadata only and never executes a result path. The explicit Search export is the sole exception to read-only search: it writes the generated CSV/TXT to the absolute destination the user chose in the native save dialog and never touches the indexed files.
3. **Review-First Destructive Operations:** All modifications (cache cleaning, uninstallation, process termination, leftover removal, broken registry entry removal) require server-held, single-use expiring confirmation plans (`CleanupPlan`, `UninstallPlan`, `BatchUninstallPlan`, `LeftoverPlan`, `BrokenEntryPlan`).
4. **Quarantine Over Deletion:** Cleaner and leftover files are moved into `%APPDATA%\dev.cyron.uninstaller\quarantine\<run-id>\` using Win32 renames. Every move is preceded by a durable write-ahead recovery journal (`recovery_journal.jsonl`) with `sync_all`. Their only permanent removal is manifest-scoped `purge_quarantine`. **Narrow Analyzer exception:** explicit user-selected files/folders may be recycled or permanently deleted through separate, server-held, expiring, single-use Analyzer plans. Scanning remains strictly read-only; recycle failure never authorizes permanent file deletion. Permanent deletion has no Cyron restore. Leftovers that needed an administrator go to `%ProgramData%\Cyron Uninstaller\Recently removed\<run-id>\` instead, a folder only administrators can change.
5. **Atomic No-Overwrite Restores:** Restoring quarantined files uses `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`. Existing files at destination are never overwritten.
6. **Process Termination Safety:** Targets are matched only by executable image path within the application install directory. Critical Windows processes (`csrss.exe`, `explorer.exe`, `services.exe`, etc.) are unconditionally protected. PID creation times (`GetProcessTimes`) are re-validated immediately before termination to prevent PID recycling races.
7. **Leftovers & Multi-Type Registry Backup:** Registry subkey deletion requires an automated, recursive `.reg` export supporting all 6 value types (`REG_SZ`, `REG_DWORD`, `REG_QWORD`, `REG_BINARY`, `REG_EXPAND_SZ`, `REG_MULTI_SZ`). System roots and shared vendor keys (`Software\Microsoft`, `Software\Google`, etc.) are protected. **Leftover cleanup has one engine, `leftover_cleanup.rs`:** every file is opened by handle from the drive root without following links, checked by `leftover_guard.rs`, and moved by that handle, so owner and permissions survive undo. Services, scheduled tasks and startup entries count only when they run something from the removed program's own folder. Undo data (`undo.json`) is written before a key, service or task goes. Nothing is ever queued for the next restart. Every item ends as removed, waiting with a reason, or kept.
8. **App Discovery:** Win32 (HKLM/HKCU 64/32-bit), Microsoft Store (`AppModel\Repository\Packages`, read-only inventory), Steam (`libraryfolders.vdf`), and portable heuristics (`%LOCALAPPDATA%\Programs`). Store apps display guidance to Windows Settings / `winget`.
9. **Shell Integration (`explorer.rs`):** Per-user shell verbs registered under `HKCU\Software\Classes` without elevation. CLI startup routes (`--analyze`, `--duplicates`, `--storage`, etc.) route to views; they never execute destructive actions directly.
10. **Zero Telemetry, User-Initiated Updates:** Cyron sends no telemetry, analytics, diagnostics or account data. The only application network path is the explicit **Settings → About → Software updates** action: `tauri-plugin-updater` fetches the signed GitHub Releases `latest.json` and, after a native confirmation, the signed NSIS setup. No background update polling exists. The sidebar **Support Cyron** entry and the About links hand a fixed Ko-fi or GitHub URL to the default browser through `open_performance_settings`; Cyron itself makes no request for them. Tauri's dependency graph may link HTTP crates transitively; that is not an application network call outside this path.
11. **Performance Diagnostics Are Read-Only:** `perf.rs` samples CPU, memory, physical-disk counters, processes and startup/task inventory with bounded Windows APIs. It never clears standby memory, disables services, deletes Prefetch, changes the page file, disables Defender or updates, or applies registry/driver tweaks. Reversible startup toggling goes through the existing `StartupApproved` path and a native confirmation; advanced WPR tracing is optional, local, and requires the user to relaunch elevated. `hardware.rs` reads CPUID identity and instruction flags, the BIOS registry, raw SMBIOS memory records, the ACPI/storage temperature properties and Windows' Processor Information counters for per-core current clocks (rated frequency × % Processor Performance) without installing a driver, requesting elevation or writing anything; a sensor or clock the machine does not expose is reported as unavailable, never inferred. `perf_live.rs` backs the Task Manager-style Monitor and Processes tabs through `sample_live_performance`: one persistent PDH query (CPU per core, physical disk, network interface, GPU engine/adapter memory) plus diffed per-process counters. The sampler only reads counters and never ends, suspends or reprioritises processes. The Processes table's **End task** action is a separate review-first path: `prepare_end_task` stores a single-use 120-second approval bound to the PID's creation time and executable path, and `execute_end_task` consumes it, re-verifies both, refuses Windows critical processes and Cyron itself, attempts graceful `WM_CLOSE` first, and calls `TerminateProcess` only when the confirmation explicitly chose force.
12. **Administrator Mode:** Settings → Safety is the only way to run the whole app as administrator. The other elevation request is the one-shot leftovers helper (`cyron.exe --leftovers-helper`, `leftover_helper.rs`): it is started only for items the person just reviewed and Windows refused, is bound to a hash of that request, repeats every check itself, does that one job and exits. Putting back or purging such a batch asks the same way. The restart command accepts only the requested mode and relaunches the current executable through Windows. Consent comes from UAC. Restart is blocked during active mutations and Windows Performance Recorder traces. All destructive action guards still apply in either session.
13. **Local MCP Interface (`mcp.rs`, `cyron.exe --mcp`):** stdio JSON-RPC only, with no port or window. It exposes `scan_folder` and `prepare_cleanup_plan` (both read-only) and `execute_cleanup_plan`. Plans are built by `cleanup::plan_specs_with_exclusions`, pass `guard_path`, refuse links and Cyron's data folder, and are server-held, single-use, expire after 10 minutes and are bound by a SHA-256 `planDigest`. Execution requires a client that declared `elicitation`: Cyron asks the person directly with a one-time code that never appears in a tool result, and no agent-supplied argument counts as approval. Files go to quarantine through `execute_plan` and are logged in `cleanup-log.json`. See [docs/MCP.md](docs/MCP.md).

## Git Workflow: Strict No-Rebase Policy

**Rebasing is permanently prohibited.** Never run `git rebase` or force-push. All branch integrations use standard merge commits (`git merge --no-ff`) or squash merges. This preserves immutable commit provenance, cryptographic hashes, and release audit trails. Enforced locally via `scripts/setup-git-hooks.ps1` and remotely by GitHub branch rules (`allow_rebase_merge: false`, `allow_force_pushes: false`).

## Essential Commands

```powershell
npm install
npm run dev:desktop        # Desktop window with Vite dev server
npm run build:desktop      # Standalone debug executable (no bundle)
npm run typecheck          # TypeScript check (0 errors)
npm test                   # Frontend Vitest suite
npm run test:desktop       # Real Tauri/WebView2 desktop E2E (10 journeys)
npm run docs:check         # Verify documentation integrity
npm run build:unsigned     # cargo release build + NSIS & MSI for "Cyron Uninstaller GPUI" (needs NSIS 3, WiX 5)
npm run build:release      # Same; GPUI releases make no updater .sig
npm run build:signed       # Build and sign with Chryypt Organization certificate
npm run updater:manifest   # Tauri-era only: generate latest.json from the NSIS setup signature
npm run verify:updater     # Tauri-era only: verify updater setup, signature and latest.json agree
npm run verify:legacy-feed # Check the downloaded v0.2.10 latest.json that GPUI releases attach unchanged
npm run verify:signatures  # Authenticode signature & negative checks
npm run verify:metadata    # Windows PE VERSIONINFO & MSI audit
node scripts/msvc-env.mjs cargo test --manifest-path src-tauri/Cargo.toml
node scripts/verify-cleanup.mjs
node scripts/verify-e2e.mjs
node scripts/verify-release-bundles.mjs
```

## Critical Gotchas

- **App Data vs WebView2 Cache:** Application data (`history.json`, `quarantine/`, `cleanup-log.json`) lives in `%APPDATA%\dev.cyron.uninstaller\` (`app.path().app_data_dir()`). The WebView2 browser runtime cache lives in `%LOCALAPPDATA%\dev.cyron.uninstaller\EBWebView\`.
- **Read-Only Mode Scope:** Cyron starts with `read_only = true`. This switch specifically gates cache cleanup (`start_cleanup`) and leftover residual quarantine (`remove_leftovers`, `retry_waiting_leftovers`, `remove_broken_entries`). Process termination and uninstaller execution are independently governed by single-use server confirmation plans and process snapshot verification. Search indexing is always read-only and is not gated by this switch. The `--mcp` server is a separate process and cannot see this in-memory switch; its executions are gated per plan by elicitation instead.
- **Search Index Cache:** The native file index lives at `%APPDATA%\dev.cyron.uninstaller\search-index.bin` (about one record per accessible file and folder, with its name, parent link, size, dates and attributes). It contains no file contents. Deleting it is safe; the Search page rebuilds it on demand. It is separate from the WebView2 cache under `%LOCALAPPDATA%`.
- **Quarantine Limits:** Storage limit is capped at 20 GB (`MAX_QUARANTINE_TOTAL_BYTES`) with a 512 MB low-disk-space abort threshold.
- **MFT vs Walk Counting:** MFT counts physical records; directory walk counts accessible filesystem paths (deduplicating up to 1M hard-link IDs). Volume totals differ by design.
- **Test Fixtures:** Cleanup fixtures use `%TEMP%\cyron-cleanup-<pid>` and are cleaned up on drop. Never test against real user caches.

## Authoritative Documentation Map

- Architecture & IPC: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- Security & Threat Model: [docs/SECURITY.md](docs/SECURITY.md)
- Feature Matrix & Acceptance: [docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md)
- Build, Packaging & Signing: [docs/BUILD_AND_SIGNING.md](docs/BUILD_AND_SIGNING.md)
- Verification Gates Ledger: [GATES.md](GATES.md)
- End-User Guide: [docs/USER_GUIDE.md](docs/USER_GUIDE.md)
- Local MCP Interface: [docs/MCP.md](docs/MCP.md)
- Benchmarks & Counting Rules: [docs/BENCHMARKS.md](docs/BENCHMARKS.md)
- Active Engineering State: [HANDOFF.md](HANDOFF.md)
