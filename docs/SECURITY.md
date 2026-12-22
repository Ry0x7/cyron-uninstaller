# Security model

## Scope and assets

Cyron (Phases 1–4) is a local Windows desktop scanner, cache cleaner, application uninstaller and
performance diagnostics tool. It reads installed-application metadata, enumerates filesystem metadata
with either an NTFS MFT reader or a directory walk, verifies duplicate file content by hashing,
classifies storage, measures a fixed catalog of 66 cache locations, moves caches and project artifacts
and leftovers into a per-user recoverable quarantine with atomic restore, safely executes standard
application uninstallers, controls associated application processes with strict critical-process
safeguards, and samples performance counters and startup evidence without changing system tuning.

Protected assets: repositories and source code, credentials, SSH keys and tokens, application
settings, AI conversation histories and memories, AI model weights, Docker images/volumes/containers,
WSL distributions, browser profiles/history/cookies/passwords, the registry, Windows servicing state,
critical Windows system processes, and the integrity of the scan, quarantine, and recovery journals.

Child processes are strictly controlled:
1. `explorer.exe` is launched solely to reveal a validated existing path on explicit user action, resolved under `%SystemRoot%` rather than the search path.
2. Registered application uninstallers are launched only after tokenization, rejection of shell wrappers
   (`cmd.exe`, `powershell.exe`, batch scripts), and explicit operator confirmation.
3. Processes can only be terminated if their executable resides strictly within the target application's
   install directory, and critical system processes are unconditionally protected.
4. Registry key deletion for leftovers is strictly guarded and preceded by an automated backup.
5. Cyron starts itself as administrator for one job, removing or putting back leftovers the person just
   reviewed. The request file is bound by its SHA-256 on the command line, the helper repeats every check
   and reads the installed programs itself, and its answers and files live where only administrators can write.

## Trust boundaries

- **Frontend to Rust IPC (now partially destructive):** the webview is still treated as untrusted.
  Cleanup commands accept **catalog target ids**, never paths: `preview_cleanup` resolves ids through
  `caches::CATALOG`, refuses unknown and `protected` ids, and returns only a preview; the executable
  plan stays in backend state keyed by an opaque plan id. `start_cleanup` consumes that plan exactly
  once, rejects a selection the plan does not contain, enforces the 10-minute TTL and the backend
  read-only switch, and then re-runs the path guard for every target. Exclusions coming from Settings
  are validated (absolute, non-root, at most 128) before use and stored in the plan so preview and
  execution skip the same folders. The Phase 3 developer path is also id-only: a server-held,
  1-hour `DeveloperStorageScan` supplies the artifact record; `preview_developer_cleanup` refuses
  unknown/protected ids and any artifact path that is not inside its recorded project. The frontend
  never sends an artifact path to execution.
- **Windows filesystem and registry:** filesystem metadata and registry values are external input
  and may be missing, malformed, inaccessible or concurrently changed. Enumeration reports bounded
  errors rather than assuming access or completeness. Application discovery reads uninstall registry
  keys only.
- **Reparse points and links:** directory entries marked as reparse points are skipped and never
  followed. Before a file is moved, its `symlink_metadata` must report a regular file without a
  reparse attribute, and the canonicalized parent must still be inside the target root — so a
  junction swapped in after the preview cannot redirect the move. Quarantined files are stored in a
  flat per-run folder with an index prefix, so a crafted file name cannot escape it.
- **Quarantine and log storage:** quarantine batches and `cleanup-log.json` live in the per-user
  Tauri app-data directory. Restoration and purge take a `run-id` validated against
  `[A-Za-z0-9_-]`, and purge deletes only files recorded in that batch's manifest whose canonical
  path is still inside the batch folder.
- **Local MCP client (`cyron.exe --mcp`):** the agent is untrusted. It may scan and prepare plans,
  but it holds only `planId` and `planDigest`, while the plan itself stays in the server process.
  `execute_cleanup_plan` consumes the plan once, checks its expiry and SHA-256 digest, then asks
  the person through an MCP elicitation that shows the exact plan and a one-time code. The code
  never appears in a tool result. A client without `elicitation` cannot execute. Paths pass
  `guard_path`, and links and Cyron's own data folder are refused. The guarantee depends on the
  client showing the elicitation to the person, not to the model; [MCP.md](MCP.md) documents this limit.
- **Tauri webview/plugins:** the dialog plugin can request a folder selection. It does not grant
  delete or registry-write operations. Keep capabilities minimal and review new plugins before
  adding them.

## Scanner guarantees and limits

- The filesystem scanner is read-only: it enumerates directories and metadata and does not modify
  scan targets.
- Junctions, symbolic links, mount points and other reparse points are not traversed.
- Hard links are counted once for allocated bytes while logical bytes reflect file names. Tracking is
  capped at one million file IDs; after that the scanner reports that later links may count twice.
- Per-directory file nodes, retained nodes, extension keys and summaries, largest-file results,
  recursion depth, error messages and IPC tree size are bounded. The walker streams entries rather
  than collecting per-directory vectors. The MFT reader rejects a volume above its derived 768 MiB
  record budget before allocating and parses through one fixed 1,024-byte buffer.
- Duplicate hashing is read-only and reports files that change while being hashed instead of
  trusting them.
- The MFT reader opens a raw volume handle (`\\.\X:`) and therefore needs administrator rights;
  without them it reports the reason and the directory walk runs. No WizTree-level performance claim
  is made.

## Cleanup guarantees and limits

- **Catalog and server-held artifacts only.** There is no command that deletes a caller-supplied
  path. Eligibility comes from the fixed catalog or from artifact ids resolved against a held project
  scan, plus a guard that refuses protected locations and their ancestors.
- **Developer scan is read-only and bounded.** `devscan.rs` never writes or deletes. It skips reparse
  points, never enters dependency/build directories while looking for projects, caps directories,
  projects, roots and measured artifacts, and counts hard links once by file id. Only named
  regenerable artifacts become candidates; `.git`, `.env`-style files, credentials, keys, databases
  and model weights are reported separately as protected. Activity and size are evidence, never
  permission, and the scan has no selection or execution field.
- **Moves, not deletes.** Execution renames each eligible file into the run's quarantine batch and
  writes a manifest during the run. For Cleaner, the only permanent removal is `purge_quarantine`, which deletes
  the files of one manifest that are still inside that batch folder. There is no recursive delete;
  empty directories are removed one at a time with `remove_dir`.
- **Off by default.** `AppState::read_only` starts `true`. Previewing still works there because it
  only reads sizes and paths (that is the dry run); `start_cleanup` refuses while the switch is set.
  Enabling cleaning is an explicit user action, and every run still needs the confirmation checkbox.
- **Protected data.** Protected catalog entries include Claude Code projects, Codex sessions,
  Gemini history and `tmp` session state, Cursor/VS Code workspace storage and local history,
  Antigravity agent data, LM Studio models/conversations/presets, Hugging Face model and token cache,
  Freebuff settings, Ollama models, Docker data, WSL distros, Firefox profiles and the Windows Update
  download cache. They are measured and explained but never planned. Hard-linked and reparse-point
  files are skipped.
- **Locked and system-owned files are left alone.** No elevation request, no restart manager, no VSS
  snapshot, no service stop, no process termination. Failures are reported per item.
- **User exclusions are enforced server-side**, so a preview cannot show a file that will be left
  behind, and an execution cannot touch an excluded folder even if the UI is wrong.
- **Quarantine retention is metadata, not a timer.** The 7-day `expiresAt` is recorded and shown;
  nothing is deleted automatically, and purging is always an explicit user action.
- **Residual risk:** a malicious local process running as the same user can read the quarantine and
  the cleanup log, or modify the plan registry through the same privileges it already has. Cyron
  does not defend against an attacker who already controls the user's session; it defends against
  its own mistakes, hostile inputs through IPC, and UI-level accidents.

## Performance diagnostics boundary

- `perf.rs` samples Windows performance data with read-only APIs: `GetSystemTimes`,
  `GlobalMemoryStatusEx`, PDH physical-disk counters, `GetProcessTimes`,
  `GetProcessMemoryInfo`, `GetProcessIoCounters`, volume queries, the System event log and `schtasks` XML.
  It reads display/storage/network driver names, versions and package dates from the class registry;
  it never writes those values. It never clears standby memory, disables services, deletes Prefetch,
  changes the page file, disables Defender or updates, writes performance registry values, or applies
  driver/power tweaks.
- `hardware.rs` reads CPUID, the `HARDWARE\DESCRIPTION\System\BIOS` registry key, raw SMBIOS memory
  records, temperature properties and Windows `Processor Information` performance counters for
  per-core clocks with read-only APIs. It installs no driver, requests no elevation, writes no
  registry value and starts no service. WMI calls are bounded to three seconds; an absent ACPI thermal
  zone, hardware-monitor namespace, storage temperature or processor clock counter is reported as
  unavailable, never replaced with an estimate. Fan speed and voltage are not measured.
- The only startup modification on the Performance page is `set_startup_item_enabled`, which uses
  the existing Windows `StartupApproved` path after a native confirmation. It refuses protected
  entries and machine-wide entries when Cyron is not elevated; it never deletes the Run registration.
- **End task** is review-first. `prepare_end_task` refuses Windows critical processes, system
  directories, Cyron itself and any process whose executable path or creation time cannot be read;
  it then stores a server-held, single-use 120-second approval bound to that path and creation time.
  `execute_end_task` consumes the approval before doing any work, re-verifies both values, attempts a
  graceful `WM_CLOSE`, and reaches `TerminateProcess` only when the confirmation explicitly chose
  force. A recycled PID or a changed image path ends nothing. The live sampler itself still never
  terminates, suspends or reprioritises anything.
- WPR tracing is opt-in and requires an administrator session. Cyron launches only
  `%SystemRoot%\System32\wpr.exe` with the fixed `-start GeneralProfile` / `-stop <known path>
  -skipPdbGen` arguments and `CREATE_NO_WINDOW`. There is no shell, no caller-supplied executable and
  no uploaded trace. The ETL file stays under the app-data performance-traces folder.
- The fixed **Open Task Manager**, **Resource Monitor**, **Reliability Monitor** and **Windows settings**
  actions launch only Windows binaries and `ms-settings:` URIs; the renderer cannot supply an arbitrary target.
- Recommendations are generated only from measured sample values with evidence, effect, risk and a
  verification method. Per-process I/O is never labeled as physical-disk pressure because Windows
  combines file, network, pipe and device transfers in that counter.

## Network and data handling

Cyron has no telemetry, analytics, diagnostics uploads or account data. Scanned paths, duplicate
hashes, quarantine manifests, performance baselines and traces, and the cleanup log remain local.
The sole user-initiated network path is the in-app updater described below. Tauri's dependency graph
includes HTTP crates transitively; that is not a Cyron network call.

### In-app updater boundary

- The check runs only after **Settings → About → Software updates → Check for updates**. There is no
  background polling, startup check, telemetry identifier or usage payload.
- The endpoint is the fixed GitHub Releases URL configured in `tauri.conf.json`; the renderer cannot
  supply an arbitrary update URL, proxy or executable.
- Tauri downloads `latest.json`, verifies the advertised package signature against the embedded
  minisign public key, and downloads the pinned NSIS setup URL. Cyron asks for native confirmation
  before running the installer. A failed signature check leaves the installed app unchanged.
- The updater private key exists only outside the repository and in the release CI secret; it is
  never bundled with the application. The public key is safe to embed.
- The NSIS setup is the per-user update package. The manifest exposes only
  `windows-x86_64-nsis`, so an MSI installation is never handed the per-user NSIS bundle. The app
  offers the check only when it detects an NSIS bundle; MSI installations are directed to the
  published release page instead.
- Authenticode signing is a separate trust layer; release artifacts are currently unsigned and the
  release notes say so.

### Native search index

The **Search** destination runs Cyron's own local index over fixed local drives. It does not need
Everything, a service, elevation or a network connection. A build walks directories through the
existing read-only `fs.rs` enumerator, records names, parent links, sizes, timestamps and raw
`FILE_ATTRIBUTE_*` flags, and never opens file contents. Reparse points (junctions, symlinks and
mount points) are indexed as entries but never followed, matching the scanner invariant.

The only file the index writes automatically is its own regenerable cache,
`%APPDATA%\dev.cyron.uninstaller\search-index.bin`. It is written to a temp file, flushed with
`sync_all`, and atomically replaced after a versioned magic header; a truncated or foreign file is
ignored and the user is offered a rebuild. Indexed files are never renamed, removed, written or
executed. The stored index contains local file names and paths, which are already visible to the
same Windows account; deleting the cache removes that copy. No telemetry or network request is
made.

Live updates open each indexed volume root read-only with `FILE_LIST_DIRECTORY` and wait on
`ReadDirectoryChangesW`. Events only mutate the in-memory index; a new, renamed or changed path is
re-read with `symlink_metadata` for its metadata. Watcher handles are read-only and never grant
write access to the volume. A failed watcher simply leaves the index stale until the next rebuild;
it cannot write to the filesystem.

The query parser caps input at 512 characters and 32 terms, validates field values and calendar
dates, and compiles regex terms with a bounded size in Rust's linear-time regex engine, so a
pathological query cannot trigger catastrophic backtracking. Results contain display metadata only.
A result is never opened or executed by the backend; the UI may pass its path to the existing
`reveal_path` command, which requires an existing path and launches Explorer. The explicit **Copy
path** action uses the WebView clipboard and never touches the filesystem.

**CSV/TXT export** is the only user-file write in Search. The renderer obtains the destination from
the native save dialog; the backend revalidates that it is absolute, ends in `.csv` or `.txt` to
match the requested format, and sits in an existing folder. It writes only generated rows from the
index (the selected paths or the current sorted result set), caps a single export at 1,000,000 rows,
and refuses a missing, relative or mismatched destination. It never opens, executes or indexes the
destination, and it does not modify any indexed file. Exporting to a path that already exists
truncates it after the save dialog's overwrite confirmation.

## Gates satisfied across Phases 3 and 4

Phases 3 and 4 satisfy all safety requirements for file cleanup, process termination, uninstaller
execution, and residual leftover management:

1. A narrowly scoped provider that derives eligible targets from a reviewed catalog or verified
   application metadata, never from a user-controlled arbitrary path or name alone. *(Phase 3 & 4:
   satisfied — catalog ids and verified application install roots only.)*
2. A dry-run preview showing exact paths/registry values/processes, expected impact, risk and
   reasons, with protected locations excluded by backend enforcement. *(Satisfied for files, processes,
   and registry leftovers.)*
3. Explicit, contextual confirmation immediately before execution, with revalidation of identity and
   scope to defeat time-of-check/time-of-use changes. *(Satisfied — plan TTL, selection re-check,
   snapshot binding, per-file metadata and parent revalidation.)*
4. Path canonicalization, boundary checks, reparse-point checks, and safeguards against root, profile,
   repository, credential, model, Docker/WSL and shared-dependency removal. *(Satisfied for catalog
   caches and leftover paths; system roots and top-level profile folders refused.)*
5. Registry export/backup before registry modifications, plus rollback/recovery for supported file
   operations and clear reporting when rollback is impossible. *(Satisfied — automatic `.reg` backup
   to quarantine batch folder before subkey deletion; durable write-ahead recovery journal for files.)*
6. Process identity checks and critical-process protection before termination; never use shell
   interpolation for process control or uninstall execution. *(Satisfied — executable path must be
   inside application root; critical system processes protected; Win32 APIs used without shells.)*
7. An append-only or otherwise tamper-aware operation record with outcome, timing and recovery
   details, never logging secrets or file contents. *(Satisfied — write-ahead recovery journal,
   manifest, `cleanup-log.json`, and Activity entries.)*
8. Tests against temporary fixtures and faulted conditions, including permissions, races, locked
   files, reparse points and rollback failure, plus a security review before release. *(Phase 3:
   `tests/security.rs`, `tests/cleanup_stress.rs`, `examples/cleanup_fixture.rs`; review pending a
   release build.)*

---

## Priority 0 Security Hardening

Phase 4.1 adds critical defense-in-depth hardening across all destructive operations:

1. **Uninstaller Execution Boundary**:
   - The backend never trusts client-supplied executable paths, arguments, or `isValid` flags.
   - The uninstaller command is resolved server-side from registered Windows uninstall keys using `app_id`.
   - Single-use, expiring confirmation plans (`UninstallPlan`, 10-minute TTL) are retained in `AppState`.
   - Re-validation against live system registry immediately prior to execution ensures the registered command was not tampered with.
   - Shell wrappers (`cmd.exe`, `powershell.exe`, `pwsh`, `bash`, scripts) are strictly rejected.
   - MSI product codes and flags are normalized; command-line argument chaining (`&`, `|`, `>`, `<`) is stripped.

2. **Process Termination Verification**:
   - Process discovery captures a verified snapshot (`StoredProcessSnapshot`) with 64-bit creation times (`GetProcessTimes`).
   - Termination requires `app_id` and checks against the verified snapshot.
   - Process image path must reside strictly inside the application's canonical install location.
   - Process creation time is re-queried immediately before termination to prevent attacks against recycled PIDs.
   - Critical system processes (`csrss.exe`, `smss.exe`, `services.exe`, `lsass.exe`, `explorer.exe`, etc.) and system directories (`System32`, `SysWOW64`) are unconditionally protected.
   - Separate confirmation is enforced for force termination (`TerminateProcess`) after graceful `WM_CLOSE` is attempted.

3. **Leftover & Residual Scanner Hardening**:
   - Residual candidates are generated server-side with a single-use plan (`LeftoverPlan`, 10-minute TTL).
   - Candidate directory paths are re-guarded (`guard_leftover_path`); top-level roots, user profile roots, and system directories are refused.
   - Non-following, bounded directory walker skips reparse points, symlinks, and junctions.
   - Quarantining uses a durable write-ahead journal (`recovery_journal.jsonl`) with physical disk synchronization (`flush()` and `sync_all()`).

4. **Registry Safety & Multi-Type Backup**:
   - Recursive registry export preserves all value types (`REG_SZ`, `REG_DWORD`, `REG_QWORD`, `REG_BINARY`, `REG_EXPAND_SZ`, `REG_MULTI_SZ`) and all nested subkeys.
   - Backup file integrity (header, size, non-empty structure) is strictly verified before calling `delete_subkey_all`.
   - Shared vendor keys (`Software\Microsoft`, `Software\Google`, `Software\Apple`, `Software\Intel`, etc.) are protected from deletion.
   - Roundtrip backup and restoration is verified using isolated test fixtures.

5. **Recovery Correctness**:
   - Recovery journals are appended and physically synchronized (`sync_all`) before each quarantine move. If journal write or synchronization fails, the move is skipped (fail closed) to ensure recoverability.
   - Restoring files verifies that destination parent directories exist and are not symlinks/junctions.
   - Win32 `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` prevents destination overwrites; on the same volume this provides atomic rename, and across volumes it safely copies and removes without overwriting.

6. **Batch Uninstallation & Process Identity Fail-Closed Security (RC1)**:
   - Batch uninstalls require a server-held, single-use, 10-minute expiring `BatchUninstallPlan`. The client cannot execute caller-chosen commands or arbitrate batch queue order.
   - Exact executable and argument lists are presented to the operator for mandatory review and explicit confirmation before batch execution.
   - Live registry uninstaller commands are re-validated immediately before launching each queue item.
   - Process creation time verification fails closed: if a PID's creation time cannot be determined or does not match the snapshot, termination is refused to protect against PID recycling races.
   - Recursive registry backup propagates all subkey enumeration and value errors without silent skipping.
   - Registry backup validation checks syntax structure across all 6 Windows value types (`REG_SZ`, `REG_DWORD`, `REG_QWORD`, `REG_BINARY`, `REG_EXPAND_SZ`, `REG_MULTI_SZ`) and nested subkeys before deleting any key.
   - Registry restoration reports all failures and never claims success on partial recovery.

7. **Explorer Integration Boundary & Path Sanitization (Phase 6)**:
   - Shell verb registration is strictly per-user under `HKCU\Software\Classes` and does not require administrator privileges.
   - Context-menu commands invoke Cyron with tightly restricted command-line arguments: `--analyze`, `--duplicates`, `--storage`, `--uninstall-target`, and `--find-related`.
   - All input paths received from CLI arguments are canonicalized and validated (`sanitize_target_path`). Raw UNC device paths (`\\.\`), wildcard characters, control characters, and nonexistent paths are rejected.
   - Invoking Cyron from Explorer opens the corresponding inspection view in Cyron; it **never** triggers uninstallation, process termination, file quarantine, or any destructive action automatically.
   - Executable right-clicks (`--uninstall-target` and `--find-related`) query registered Win32, Store, Steam, and portable applications server-side to match the target binary. They never execute the clicked file or assume an unregistered executable can be safely uninstalled.

8. **Extensible Declarative Cleanup Provider Schema Validation (Phase 6)**:
   - Providers are validated against `schema_version: 1` specifications before being accepted into the cleaning engine.
   - Target roots must strictly use approved environment variable tokens (`%USERPROFILE%`, `%LOCALAPPDATA%`, `%APPDATA%`, `%TEMP%`, `%PROGRAMDATA%`, `%SYSTEMROOT%`).
   - Path traversal components (`..`) and directory wildcards are strictly rejected.
   - Providers are forbidden from targeting entire system roots, user profiles, or Windows system folders.
   - Providers cannot override or demote protected catalog targets (source repositories, virtual environments, Docker/WSL, model weights, browser profiles) to safe or caution risks.

9. **Broken Inventory Cleanup, Hunter Mode & Startup Safety Hardening (Phase 7.1 & 7.2)**:
   - Broken inventory cleanup resolves the actual subkey name from discovered application metadata (`registry_key_name`), strictly rejecting frontend-supplied arbitrary paths.
   - Server-held, single-use, 5-minute expiring confirmation plan (`BrokenEntryPlan`) requires explicit operator confirmation displaying the exact registry path.
   - Plans are bound to a cryptographic SHA-256 fingerprint of live registry metadata (`BrokenEntryMetadata`: hive, subkey name, registry path, display name, uninstall string, quiet uninstall string, install location, publisher, display version).
   - Validates that the entry qualifies as broken (missing uninstaller or invalid path) at preparation and execution time.
   - Live metadata and broken status are re-read and re-verified immediately before deletion; altered, tampered, recovered, or no-longer-broken entries are refused without deletion (defeats TOCTOU races).
   - Generates collision-resistant plan IDs (`generate_collision_resistant_plan_id`) combining process ID, monotonic timestamps, and crypto nonces.
   - Creates a verified multi-type `.reg` backup in quarantine, writes a durable write-ahead recovery journal (`recovery_journal.jsonl`) and manifest (`manifest.json`), and respects backend read-only mode.
   - Supports verified in-app restoration of quarantined registry backups via native `winreg` restoration (`restore_registry_backup` IPC command) with SHA-256 checksum binding, section scope restriction, and silent overwrite prevention.
   - System-protected entries, root uninstall keys, altered paths, and replay attacks are refused.
   - Hunter Mode separates cursor targeting from application discovery; targets match against cached in-memory apps in under 1 µs, eliminating repeating disk/registry scans.
   - Hunter process snapshots and app snapshots are completely isolated into dedicated state maps (`hunter_snapshots`, `hunter_app_snapshots`) using unique opaque tokens (`hunter-target-<nanos>-<nonce>-<pid>`), ensuring concurrent Hunter cursor polling never overwrites or mutates active Uninstaller process snapshots.
   - Target acquisition registers verified process snapshot (`StoredProcessSnapshot`) and app identity in backend state; termination revalidates PID, path, and creation time immediately before kill.
   - Strict directory boundary matching (`is_path_in_directory`) prevents prefix collisions (`C:\Apps\Foo` vs `C:\Apps\FooBar`).
   - Unregistered application forced removal creates a backend-verified app snapshot, protecting system roots and requiring operator confirmation.
   - Startup Manager toggling uses Windows standard `StartupApproved` registry keys, preserving the exact 12-byte binary payload, setting byte 0 (`0x02` enable, `0x03` disable) and updating FILETIME timestamps in bytes 4..12 matching Windows Task Manager. HKLM write permissions are checked (`is_hklm_startup_writable`), disabling toggles (`can_toggle: false`) when running without elevation instead of indicating false success. Original commands and Windows security components (Windows Defender, SecurityHealthSystray, SmartScreen) are strictly protected.

10. **Explorer Destructive Actions & Restart Manager Locking Security (Milestone 7.4)**:
    - Context-menu commands never perform direct deletion or termination from shell arguments; they always route to interactive modal dialogs backed by server-held, single-use, 10-minute expiring plans (`StoredForceDeletePlan`, `StoredKillProcessPlan`).
    - Protected system targets are strictly refused by `is_protected_delete_target`: Windows directory, System32, SysWOW64, Program Files roots, User Profile roots, Volume roots (`C:\`), boot configuration files, pagefile/swapfile/hiberfil, and WindowsApps.
    - File and directory deletion re-validates path existence, canonical roots, and metadata immediately prior to deletion.
    - Deletion defaults to a recoverable 7-day quarantine batch with crash-consistent recovery journals (`recovery_journal.jsonl` with `sync_all`); permanent deletion requires explicit multi-step confirmation with item count verification.
    - Active file/folder locking processes are detected using official Windows Restart Manager APIs (`rstrtmgr.dll`: `RmStartSession`, `RmRegisterResources`, `RmGetList`).
    - Process termination requires matching exact executable paths (never filename alone), captures 64-bit creation times to block PID recycling, unconditionally protects critical Windows system processes, and reuses the single safe engine (`process::terminate_single_process`).
    - Read-only attribute clearing uses safe standard `std::fs::set_permissions`; directory deletion removes children individually without unchecked recursive deletion.

---

## Code Signing & Release Security

- **Release Classifications**:
  - `UNSIGNED_RC`: Explicitly labelled unsigned release candidate for private testing.
  - `CHRYYPT_SIGNED`: Official Authenticode code-signed releases under the Chryypt Organization (`CN=Chryypt Organization`, RSA 3072, SHA-256) via `scripts/sign-build.ps1` (`npm run build:signed`).
- **Verification Tooling**:
  - `npm run verify:metadata`: Validates PE VERSIONINFO, WiX MSI properties, NSIS headers, and application identifiers (`WINDOWS_METADATA_OK`).
  - `npm run verify:signatures`: Validates cryptographic file integrity, certificate thumbprints, and negative test boundaries (`SIGNATURES_VERIFIED_OK`).
- **Reproducible Checksums**:
  - Every release publishes SHA-256 hashes in `SHA256SUMS.txt`.

---

## Git History Privacy Findings & Remediation

- **Remediation Executed**:
  Per explicit operator directive ("remove .chryypt in github"), historical internal session metadata (`.chryypt/sessions/` and `.chryypt/state/`) has been purged from the repository history using `git-filter-repo --path .chryypt --invert-paths`.
- **Enforcement**:
  The `.gitignore` strictly rejects any `.chryypt/` directory or file from ever being tracked in future commits.
  Pending authorization, access controls and branch protection remain in place.

## Explicit Analyzer mutation boundary

The quarantine guarantee applies to Cleaner and leftover cleanup. Analyzer has an explicit exception for separate user-reviewed Recycle Bin and permanent-delete plans. It does not grant the scanner write access. Plans retain operation, paths, file identities and the descendant set; missing, expired, reused, overlapping, protected or reparse selections are refused. Permanent deletion has no Cyron restore. Recycle errors never trigger a permanent-file retry. Recycle processes files without recursive folder expansion; empty directory removal is separately disclosed.

Permanent operations bind to Windows file handles and pin ancestors against rename. Recycling uses the Windows shell namespace and has a narrow same-name race after the last identity check; Cyron does not claim atomic shell identity binding against a malicious process already controlling the same user session. Follow the existing local-session threat boundary above. Locked or changing files may remain; partial outcomes are shown and scans are discarded after execution.

Cleaner accepts catalog/evidence-backed target identifiers and developer artifact ids from a held scan. Caller-encoded arbitrary directory paths are rejected; arbitrary age or a cache-like name is insufficient classification. Removed-application candidates require retained server identity plus absence from a complete fresh inventory, remain unchecked, and require their own leftover plan. Windows Installer servicing stores and unknown installer files are not offered for cleaning. Quarantine bytes are storage moved, not disk space reclaimed; only purge frees that storage. A project being old, or an artifact being large, is never evidence of ownership or permission.

Cross-volume Cleaner moves use Windows MoveFileEx with COPY_ALLOWED and WRITE_THROUGH after the durable journal entry, without replacing an existing destination. The Windows copy-and-delete path is flushed before returning; a retained source or failed/partial destination is reported and remains recoverable. Logical quarantined bytes are not claimed as physical disk space freed. Restores preserve no-overwrite behavior and keep a full quarantined copy until a destination copy is durably published.

## Administrator mode

An explicit Settings → Safety request can restart Cyron using the native UAC prompt. The IPC takes a boolean and launches only the current executable, with a one-time restart argument. Turning the mode off starts Cyron using the interactive Windows desktop account's standard token. Cancellation leaves the current session open. Windows policy still controls permissions. Active mutations and recording block a restart. Destructive plans are created afresh for each session.
