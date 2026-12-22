# Security model

Cyron reads app and file metadata, moves caches and leftovers to quarantine, runs registered uninstallers, ends processes and samples performance. It protects source code, credentials, settings, AI chats and model weights, Docker and WSL data, browser profiles, the registry, Windows servicing files, critical processes and its own recovery journals.

**Limit:** Cyron does not defend against malware already running as your user. It could read the quarantine and logs or tamper with plans. Cyron defends against its own mistakes, hostile input from Explorer, uninstallers and MCP clients, and UI accidents.

## Trust boundaries

- **Window to backend:** cleanup takes catalog or artifact IDs, never paths. Plans stay in the backend, work once and expire within 10 minutes. A project scan lasts one hour. Paths are checked again at execution.
- **Links:** junctions, symlinks and mount points are never followed. Before a move, the file must be a regular file whose real parent is inside the target.
- **Quarantine:** batches live in per-user app data. Restore and purge validate the run ID. Each batch folder is flat, so file names can't escape it.
- **Programs launched:** Explorer, registered uninstallers, fixed Windows tools, and a checked Cyron update. The window cannot choose the program.
- **Administrator helper:** Cyron starts itself as administrator for one job, removing or putting back leftovers you just reviewed. The helper repeats every check, and its files live where only administrators can write.
- **MCP client:** the agent is untrusted. It can scan and plan, but execution asks you to confirm the exact plan with a one-time code that never appears in tool results. A client without MCP elicitation cannot execute. This relies on the client showing the prompt to you, not the model. See [MCP.md](MCP.md).

## Files

- Each move is journaled and synced to disk first (`recovery_journal.jsonl`). If that fails, the file stays put. Moves never overwrite, including across drives.
- Only purge deletes quarantined files. The 7-day date is informational.
- Cleanup targets come from a fixed catalog of 66 locations or from a project scan. AI chats, models, tokens, Docker, WSL, browser profiles and the Windows Update cache are measured but never planned.
- Read-only mode is on by default. In the app, it and your exclusions are enforced in the backend. MCP runs as a separate process that reads neither, and relies on its own confirmation.
- Locked or system-owned files are left alone. Cleanup never elevates, stops services or ends processes.
- Providers may use only approved environment roots, without `..` or wildcard roots, and cannot mark protected data safe.

### Path-based deletes

Two features take paths, each behind its own review:

- **Disk space actions** recycle or permanently delete up to 64 selected paths. Expired, reused, overlapping, protected or link selections are refused. Permanent delete has no restore, and a failed recycle never turns into one. Recycling goes through the Windows shell, which has a narrow race against a process already running as you.
- **Explorer Force Delete** refuses Windows, Program Files, profile and drive roots, boot and paging files and WindowsApps. It quarantines by default, and permanent delete needs extra confirmation.

## Processes and uninstallers

- Uninstall commands come from the registry, are re-read before launch, and reject shell wrappers and command chaining.
- Ending an app's process requires its image to be inside the app folder. PID, path and creation time are verified again, and an unreadable creation time means refusal. Critical Windows processes are always protected.
- Graceful close comes first. Force needs confirmation.
- Explorer commands only open review dialogs. Device paths, wildcards, control characters and missing paths are rejected.

## Registry

Before deleting, Cyron writes and verifies a `.reg` backup of all values and subkeys. Shared vendor keys such as Microsoft, Google, Apple and Intel are protected. Broken-entry removal is bound to a SHA-256 fingerprint of the live entry. Restore reports every failure.

## Performance and search

Sampling is read-only. Cyron installs no drivers and tunes no services, power, paging, Defender or update settings. It can toggle a startup item after confirmation. Traces need administrator rights and stay local.

Search reads names and metadata, never contents. It writes only its own cache, plus a CSV or TXT export to the path you choose. Query length and term count are capped, and regex runs in linear time.

## Network

No telemetry or accounts. Cyron goes online only when you press **Check for updates** or **Update**. It uses fixed GitHub Releases addresses over HTTPS. A setup runs only when its signature fits Cyron's public key and names that exact version, and the file stays locked until it starts. The signing key is not in the app or repository. Release binaries are not Authenticode-signed yet.

## Administrator mode

Elevation goes through the Windows UAC prompt and restarts only Cyron. Active changes block it.

Report vulnerabilities as [SECURITY.md](../SECURITY.md) describes.
