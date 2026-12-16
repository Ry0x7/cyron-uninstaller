# MCP interface

`cyron.exe --mcp` runs a local [Model Context Protocol](https://modelcontextprotocol.io) server over stdio. An agent can scan a folder, prepare a cleanup plan and run it after you approve. It opens no window or port, serves only the process that launched it, and stops when stdin closes.

## Connect

Claude Code (PowerShell):

```powershell
claude mcp add cyron -- "$env:LOCALAPPDATA\Cyron Uninstaller\cyron.exe" --mcp
```

Other stdio clients. Use the full path, since many do not expand `%LOCALAPPDATA%`:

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

## Your client must support elicitation

The client must declare the MCP `elicitation` capability (protocol `2025-06-18`) and **show those requests to you, not to the model**. Without it, scanning and planning work but execution always refuses. An agent cannot override this with an `"approved": true` flag or its own code.

## Tools

| Tool | Changes files | What it does |
| --- | --- | --- |
| `scan_folder {path}` | No | Up to 500 direct children, newest first, with size, file count, modified time and whether each can be planned |
| `prepare_cleanup_plan {paths, exclusions?}` | No | Measures 1–64 exact paths; returns actions, sizes, skipped entries, the first 400 files, totals, `planId` and `planDigest` |
| `execute_cleanup_plan {planId, planDigest}` | Yes | Asks you to confirm, then moves files into quarantine and reports the result |

A planned **folder** is emptied but kept. A planned **file** is moved. To keep rollback builds in a release folder, select only the old files, or exclude the ones to keep.

## Approval

The agent shows you the plan. If you agree, it calls execute, and Cyron sends your client a request listing the items, sizes, exclusions, the start of the digest and a one-time six-character code. Nothing moves unless you accept and type that code. The code never appears in tool results.

- Plans are held by the server, so an agent cannot add paths.
- The digest covers targets, exclusions and each file's size and write time.
- A plan expires after 10 minutes and is consumed by any execution attempt. At most 16 can be pending.
- A file changed after review is skipped.

Files go to `%APPDATA%\dev.cyron.uninstaller\quarantine\<run-id>\`. Restore or delete them under **History & Recovery → Recovery** in the app.

## Refused paths

Relative paths, drive roots, top-level folders (except `Temp`, `npm-cache` and `$Recycle.Bin`), the profile, AppData, Windows, Program Files, Desktop, Documents and Downloads roots, protected catalog data, links and junctions, Cyron's own data, missing or overlapping paths.

Exclusions must be absolute, non-root, at most 128.

## Limits

- **Cyron cannot tell who answered.** If your client auto-answers or passes the request to the model, confirmation means nothing. Use only clients that show it to you.
- Anyone at the client's screen can type the code.
- The app's Read-only switch and Settings exclusions do not apply. Pass exclusions in the plan.
- Runs appear in Recovery and the cleanup log, not in Activity.
- The server has your user's rights and never elevates.

## Tests

`src-tauri/src/mcp.rs` covers refusal cases against disposable fixtures; `src-tauri/tests/mcp_stdio.rs` runs the flow over real pipes.

```powershell
node scripts/msvc-env.mjs cargo test --manifest-path src-tauri/Cargo.toml mcp
```
