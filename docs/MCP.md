# Cyron MCP interface

`cyron.exe --mcp` runs a local [Model Context Protocol](https://modelcontextprotocol.io) server over stdio. It lets any local MCP client, such as Claude Code, Chryypt-OS or another agent host, scan a folder, prepare a cleanup plan, and run that plan through Cyron's cleaner after the person at the client approves it.

The server opens no window and no network port, and only one client can talk to it: the process that launched it. It stops when the client closes its stdin.

## Connect a client

Cyron installs per user to `%LOCALAPPDATA%\Cyron Uninstaller\cyron.exe`. Register that executable with the argument `--mcp` as a stdio server.

**Claude Code** (PowerShell):

```powershell
claude mcp add cyron -- "$env:LOCALAPPDATA\Cyron Uninstaller\cyron.exe" --mcp
```

**Any stdio MCP client** (Chryypt-OS, desktop agent hosts and others that read an `mcpServers` JSON block):

```json
{
  "mcpServers": {
    "cyron": {
      "command": "C:\\Users\\<you>\\AppData\\Local\\Cyron Uninstaller\\cyron.exe",
      "args": ["--mcp"]
    }
  }
}
```

Use the full path, because many clients do not expand `%LOCALAPPDATA%`. The server shares Cyron's data folder (`%APPDATA%\dev.cyron.uninstaller`), so batches it creates appear under **History & Recovery → Recovery** in the app.

## Required client support: elicitation

Cleaning only works with a client that declares the MCP **`elicitation`** capability (protocol `2025-06-18`) in `initialize` and **shows elicitation requests to the person, not to the model**. Cyron uses that request to ask the person directly.

If the client does not declare elicitation, `scan_folder` and `prepare_cleanup_plan` still work, but `execute_cleanup_plan` always refuses and moves nothing. No argument can turn this off: an `"approved": true` flag or a code supplied by the agent is ignored.

Check your client's documentation for elicitation support before relying on this interface.

## Tools

| Tool | Changes files | What it does |
| --- | --- | --- |
| `scan_folder` `{path}` | No | Lists up to 500 direct children of one folder, newest first. Each entry has its kind (file, folder or link), size, file count, last-modified time and whether Cyron would accept it in a plan, with the reason if not. |
| `prepare_cleanup_plan` `{paths, exclusions?}` | No | Measures 1–64 exact paths and returns the plan: each path with its action, size and file count, the exclusions, skipped entries with reasons, planned files (first 400), totals, `planId` and `planDigest`. |
| `execute_cleanup_plan` `{planId, planDigest}` | Yes, after the person confirms | Asks the person to confirm, then moves the planned files into a Cyron quarantine batch and returns the report: quarantined, skipped, failed, bytes moved, per-item results and the quarantine folder. |

Actions:

- **Folder:** empty it. Every file inside moves to quarantine, emptied subfolders are removed, and the folder itself stays. Use this to clear a cache while keeping the cache folder.
- **File:** move that file to quarantine. To keep rollback versions of a release folder, select only the older packages as individual files, or select the folder and exclude the versions to keep.

## Approval flow

1. The agent calls `scan_folder` and `prepare_cleanup_plan`. Both are read-only.
2. The agent shows the person the whole plan in chat: every path, action, size and exclusion.
3. If the person approves that exact selection, the agent calls `execute_cleanup_plan` with `planId` and `planDigest`.
4. Cyron sends an `elicitation/create` request to the client. The request lists the exact items, actions, sizes, exclusions and the start of the plan digest, and includes a one-time six-character code. The person types the code to approve.
5. Cyron executes only if the person accepts and the typed code matches. Otherwise nothing moves.

Every file moves into `%APPDATA%\dev.cyron.uninstaller\quarantine\<run-id>\` and stays there until the person restores or deletes the batch. The run is recorded in `cleanup-log.json`, and the batch can be restored or permanently deleted from Cyron's **Recovery** page.

## What binds approval to the plan

- **Server-held plans.** The plan lives in the server process. The agent only holds its id and digest, and execution takes nothing else, so the agent cannot add a path at execution time.
- **Digest.** `planDigest` is a SHA-256 over the plan id, expiry, targets, exclusions, and every planned file's path, size and last-write time. A digest that does not match refuses execution and discards the plan.
- **Single use and expiry.** Plans expire after 10 minutes. Any execution attempt consumes the plan, whether it is approved, declined, mismatched or fails. The server holds at most 16 pending plans.
- **Changed files are skipped.** The cleaner re-checks each file's size and write time immediately before moving it. A file that changed after review stays where it is and is reported as skipped.
- **The one-time code reaches only the person.** The code is generated from the OS random source when execution is requested. It appears only in the elicitation request and never in any tool result, so a model that sees only tool results cannot learn it. Saying "the user approved" does not move anything.

## Path protections

Plans go through the same `guard_path` as Cyron's cleaner, which refuses:

- relative paths and drive roots;
- top-level folders (except volume `Temp`, `npm-cache` and `$Recycle.Bin`);
- the profile, AppData, Windows, Program Files, Desktop, Documents and Downloads roots themselves;
- any path that contains protected catalog data.

The MCP server additionally refuses:

- links and junctions;
- Cyron's own data and quarantine folder, and any folder that contains it;
- missing paths, duplicates, and overlapping selections.

Exclusions are validated like the Settings exclusions: absolute, non-root, at most 128.

## Limits of the trust model

- **Cyron cannot tell who answered the elicitation.** If a client answers elicitations automatically or hands them to the model, the code reaches the model and the confirmation means nothing. Only connect Cyron to clients that put the elicitation in front of you.
- **The code forces a human step; it does not identify the human.** Anyone at the client's UI can type it.
- **The in-app Read-only switch does not apply.** That switch lives in the running app window, and the MCP server is a separate process. Every MCP execution is gated by its own confirmation instead.
- **The app's Settings exclusions do not apply.** They are stored in the app's UI, so pass exclusions in `prepare_cleanup_plan`.
- **Recovery only, not Activity.** MCP runs appear in Recovery and the cleanup log, not in the Activity tab's history.
- **Same rights as the client.** The server runs as the user who launched the client. It cannot reach files that user cannot reach, and it does not elevate.

## Verification

- `src-tauri/src/mcp.rs` unit tests drive the server in-process against disposable `%TEMP%\cyron-mcp-<pid>-*` fixtures:
  - clearing a cache folder while keeping the folder and an excluded file;
  - removing older release packages while keeping rollback versions;
  - refusal when the client has no elicitation support, even with an agent-supplied `approved` flag;
  - wrong code, decline, digest mismatch, expiry, replay and cancellation;
  - a file changed after review;
  - protected, relative, top-level, Cyron-data, nested and duplicate selections.
- `src-tauri/tests/mcp_stdio.rs` spawns the built `cyron --mcp` and runs the whole flow over real stdio pipes, with `APPDATA` pointed at a fixture.

```powershell
node scripts/msvc-env.mjs cargo test --manifest-path src-tauri/Cargo.toml mcp
```
