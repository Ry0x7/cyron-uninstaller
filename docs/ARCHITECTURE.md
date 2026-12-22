# Architecture

Cyron is one Rust program for Windows: a GPUI window over a backend library. Scanning is read-only. Anything that changes the PC goes through a plan you review first. Safety rules are in [SECURITY.md](SECURITY.md). This page covers how the parts fit.

## Stack

| Part | Choice |
| --- | --- |
| Window | GPUI through `gpui-kit`, one window, 1320×860, minimum 1000×680 |
| Backend | `windows-sys`, `winreg`, `sha2`, `minisign-verify` |
| Storage | JSON files, `ui-preferences.json` and `quarantine/` in app data |
| Tests | `cargo test`, plus fixtures that clean and uninstall for real |

## Layout

```text
crates/cyron/src/
  shell.rs           sidebar, view switching, shortcuts
  views/             one file or folder per screen
  *_model.rs         what a screen shows, without a window, so it can be tested
  runtime.rs         runs backend calls off the UI thread, preferences
  theme.rs, ui.rs    colors, sizes, shared pieces
crates/cyron-core/   backend modules, and security, stress and live tests
packaging/windows/   NSIS and WiX sources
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
| `uninstall.rs`, `uninstall_process.rs`, `leftovers.rs` | Uninstallers, leftovers, registry backup |
| `leftover_*.rs`, `secure_fs.rs`, `secure_reg.rs` | Leftovers Windows blocks, removed by checked handles |
| `process.rs` | Process discovery and guarded termination |
| `health.rs` | Dead startup and uninstall entries |
| `explorer.rs` | Right-click verbs, force delete, file locks |
| `hunter.rs` | Find by window |
| `searchindex.rs` | File index and query engine |
| `perf.rs`, `perf_live.rs`, `hardware.rs` | Diagnostics, live sampling, hardware |
| `privileges.rs`, `system.rs` | Elevation and system facts |
| `history.rs` | Scan and cleanup history |
| `mcp.rs` | [MCP server](MCP.md) |
| `updates.rs` | Update check, download and signature check |
| `commands.rs`, `lib.rs` | What the window may ask for, plan registries, state |

## Scanning

`auto` uses the NTFS MFT reader only for a drive root, and reading the MFT needs administrator rights. It reads the whole volume, so it is slower for a subfolder (System32: 3.91 s against 0.28 s walking). Otherwise Cyron walks directories with `GetFileInformationByHandleEx`, falling back to `std::fs`. Results say which method ran and why.

Scans skip reparse points, count hard links once (up to a million file IDs), and cap depth, tree nodes, extensions and errors to bound memory. Totals cover the whole walk. Cancelling returns partial results.

Duplicates are grouped by size, compared by the first and last 4 KiB, then confirmed with a full SHA-256. The default minimum size is 1 MiB, and reports hold 200 groups of 50 files.

## Cleanup

1. The preview takes catalog IDs. Project cleanup takes artifact IDs from a scan held for one hour. The window sends no paths.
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

## Window

`shell.rs` keeps visited screens, so a running scan survives navigation. The sidebar has Overview, Free up space, Apps, Leftovers and Speed, then Recently removed and Settings. **Find a file** opens over any screen. Visual rules are in [DESIGN.md](DESIGN.md).

Views call `cyron_core::commands` directly through `runtime::run`, which works on a background thread and hands the typed result back. The safety rules stay in the backend: plans, confirmations and read-only mode live in `AppState`, and the window only ever holds a plan's id.

## Updates

`updates.rs` goes online only on **Check for updates** and **Update**. It reads `latest-gpui.json` from the newest full release, offers strictly newer versions, checks the setup's signature and signed name, starts it and closes. Only per-user setup installs update this way. 0.2.x installs keep their own feed and stay on their own app ([build and signing](BUILD_AND_SIGNING.md)).

## Releases and tests

`.github/workflows/ci.yml` runs the docs checks, tests and build. `release.yml` tests, packages and publishes a tag. A tag with a `-`, such as a beta, becomes a pre-release and leaves the website alone.

`tests/security.rs` covers protected paths, link swaps, shell rejection, termination limits, and which files may delete, launch or go online. Scan timings are in [BENCHMARKS.md](BENCHMARKS.md).

Not built yet: MFT scanning above about 4.9 million records.
