//! Local MCP server (`cyron.exe --mcp`, JSON-RPC over stdio).
//!
//! Agents may scan a folder and prepare a cleanup plan, but only the person at
//! the MCP client can approve one. `execute_cleanup_plan` takes no approval
//! argument: Cyron itself asks the user through an MCP elicitation that shows
//! the exact plan and a one-time code that never appears in any tool result.
//! Execution reuses the cleaner's planner, path guard, quarantine and log.

use crate::cleanup::{self, CleanupPlan, CleanupSpec};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_SCAN_ENTRIES: usize = 500;
const MAX_PLAN_PATHS: usize = 64;
const MAX_HELD_PLANS: usize = 16;
const MAX_REPORT_ITEMS: usize = 100;

pub const NO_ELICITATION: &str = "This MCP client does not support elicitation, so Cyron cannot ask you directly to approve the plan. Nothing was moved. Use a client that declares the MCP `elicitation` capability (see docs/MCP.md).";

/// One JSON-RPC message in, one out. Stdio in production, channels in tests.
pub trait Transport {
    fn recv(&mut self) -> Option<Value>;
    fn send(&mut self, message: &Value);
}

pub struct StdioTransport;

impl Transport for StdioTransport {
    fn recv(&mut self) -> Option<Value> {
        let stdin = std::io::stdin();
        loop {
            let mut line = String::new();
            if stdin.lock().read_line(&mut line).ok()? == 0 {
                return None;
            }
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str(line.trim()) {
                Ok(value) => return Some(value),
                Err(error) => self.send(&json!({
                    "jsonrpc": "2.0", "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {error}") }
                })),
            }
        }
    }

    fn send(&mut self, message: &Value) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    }
}

/// Entry point for `cyron.exe --mcp`. Uses the same data folder as the app,
/// so batches and log lines appear in Cyron's Recovery page.
pub fn run_stdio() -> i32 {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        eprintln!("Cyron MCP: %APPDATA% is not set.");
        return 1;
    };
    let data_dir = PathBuf::from(appdata).join("dev.cyron.uninstaller");
    Server::new(StdioTransport, data_dir).run();
    0
}

struct HeldPlan {
    plan: CleanupPlan,
    digest: String,
    view: Value,
}

pub struct Server<T: Transport> {
    transport: T,
    data_dir: PathBuf,
    client_elicitation: bool,
    plans: HashMap<String, HeldPlan>,
    requests: u64,
}

impl<T: Transport> Server<T> {
    pub fn new(transport: T, data_dir: PathBuf) -> Self {
        Self { transport, data_dir, client_elicitation: false, plans: HashMap::new(), requests: 0 }
    }

    pub fn run(&mut self) {
        while let Some(message) = self.transport.recv() {
            self.handle(message);
        }
    }

    fn handle(&mut self, message: Value) {
        let id = message.get("id").cloned();
        // Stray responses carry no method and need no answer.
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return;
        };
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => Ok(self.call_tool(&params, id.clone())),
            _ if id.is_none() => return,
            _ => Err(format!("Method not found: {method}")),
        };
        let Some(id) = id else { return };
        let reply = match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(message) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": message } }),
        };
        self.transport.send(&reply);
    }

    fn initialize(&mut self, params: &Value) -> Value {
        self.client_elicitation = params.pointer("/capabilities/elicitation").is_some();
        let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
        let version = PROTOCOL_VERSIONS.iter().find(|v| **v == requested).unwrap_or(&PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "cyron", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "Cyron cleans files only through a reviewed plan. 1) scan_folder (read-only). 2) prepare_cleanup_plan with the exact paths; show the user every path, action, size and exclusion it returns. 3) Only after the user approves that exact selection, call execute_cleanup_plan with planId and planDigest. Cyron then asks the user directly to confirm with a one-time code; you cannot approve on their behalf. Files move to Cyron's quarantine and stay there until restored or deleted from Cyron > Recovery."
        })
    }

    fn call_tool(&mut self, params: &Value, call_id: Option<Value>) -> Value {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let outcome = match name {
            "scan_folder" => scan_folder(&args, &self.data_dir),
            "prepare_cleanup_plan" => self.prepare(&args),
            "execute_cleanup_plan" => self.execute(&args, call_id),
            _ => Err(format!("Unknown tool: {name}")),
        };
        match outcome {
            Ok(value) => json!({
                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&value).unwrap_or_default() }],
                "structuredContent": value,
                "isError": false
            }),
            Err(message) => json!({ "content": [{ "type": "text", "text": message }], "isError": true }),
        }
    }

    fn prepare(&mut self, args: &Value) -> Result<Value, String> {
        let raw_paths = string_list(args, "paths")?;
        if raw_paths.is_empty() || raw_paths.len() > MAX_PLAN_PATHS {
            return Err(format!("Give between 1 and {MAX_PLAN_PATHS} paths."));
        }
        let exclusions = cleanup::validate_exclusions(string_list(args, "exclusions")?)?;

        let mut specs: Vec<CleanupSpec> = Vec::new();
        let mut kinds = Vec::new();
        for (index, raw) in raw_paths.iter().enumerate() {
            let path = PathBuf::from(raw.trim());
            if let Some(reason) = selection_refusal(&path, &self.data_dir) {
                return Err(format!("{raw}: {reason}"));
            }
            let meta = fs::symlink_metadata(&path).map_err(|error| format!("{raw}: {error}"))?;
            if let Some(other) = specs.iter().find(|spec| {
                cleanup::is_within(&path, &spec.path) || cleanup::is_within(&spec.path, &path)
            }) {
                return Err(format!("{raw} overlaps {}; select each location once.", other.path.display()));
            }
            let is_dir = meta.is_dir();
            kinds.push(if is_dir { "folder" } else { "file" });
            specs.push(CleanupSpec {
                id: format!("mcp-{}", index + 1),
                tool: "Agent request (MCP)".into(),
                label: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| raw.clone()),
                risk: "caution".into(),
                category: "agent".into(),
                note: action_text(is_dir).into(),
                impact: "Files move to Cyron quarantine and stay there until restored or deleted from Recovery.".into(),
                path,
            });
        }

        let (plan, preview) = cleanup::plan_specs_with_exclusions(specs, false, exclusions)?;
        let digest = plan_digest(&plan);
        let items: Vec<Value> = preview.targets.iter().zip(&kinds).map(|(target, kind)| json!({
            "path": target.path,
            "kind": kind,
            "action": action_text(*kind == "folder"),
            "bytes": target.size,
            "size": crate::commands::human_bytes(target.size),
            "files": target.file_count,
        })).collect();
        let view = json!({
            "planId": plan.plan_id,
            "planDigest": digest,
            "expiresAt": plan.expires_at,
            "items": items,
            "exclusions": plan.exclusions.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            "skipped": preview.skipped,
            "totalFiles": preview.file_count,
            "totalBytes": preview.bytes,
            "totalSize": crate::commands::human_bytes(preview.bytes),
            "files": preview.files.iter().map(|f| json!({ "path": f.path, "bytes": f.size })).collect::<Vec<_>>(),
            "hiddenFileCount": preview.hidden_count,
            "warnings": preview.warnings,
            "nextStep": "Show this plan to the user. Only if they approve this exact selection, call execute_cleanup_plan with planId and planDigest. Cyron will then ask the user directly to confirm."
        });

        let now = now_secs();
        self.plans.retain(|_, held| held.plan.expires_at > now);
        if self.plans.len() >= MAX_HELD_PLANS {
            return Err("Too many plans are waiting. Execute or let older plans expire first.".into());
        }
        self.plans.insert(plan.plan_id.clone(), HeldPlan { plan, digest, view: view.clone() });
        Ok(view)
    }

    fn execute(&mut self, args: &Value, call_id: Option<Value>) -> Result<Value, String> {
        if !self.client_elicitation {
            return Err(NO_ELICITATION.into());
        }
        let plan_id = args.get("planId").and_then(Value::as_str).ok_or("planId is required.")?;
        let digest = args.get("planDigest").and_then(Value::as_str).ok_or("planDigest is required.")?;
        // Single use: any attempt, approved or not, consumes the plan.
        let held = self
            .plans
            .remove(plan_id)
            .ok_or("That plan is unknown, expired or already used. Prepare a new plan.")?;
        if held.plan.expires_at <= now_secs() {
            return Err("The plan expired. Prepare a new plan and review it again.".into());
        }
        if held.digest != digest {
            return Err("planDigest does not match the reviewed plan. Nothing was moved; the plan was discarded.".into());
        }

        let code = cleanup_code();
        let answer = self.elicit(confirmation_message(&held.view, &code), call_id)?;
        let action = answer.get("action").and_then(Value::as_str).unwrap_or("");
        if action != "accept" {
            return Err(format!("The user did not approve the plan ({action}). Nothing was moved."));
        }
        let typed = answer
            .pointer("/content/confirmationCode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !typed.eq_ignore_ascii_case(&code) {
            return Err("The confirmation code did not match. Nothing was moved; the plan was discarded.".into());
        }
        if held.plan.expires_at <= now_secs() {
            return Err("The plan expired before it was confirmed. Nothing was moved.".into());
        }

        let root = self.data_dir.join("quarantine");
        fs::create_dir_all(&root).map_err(|error| format!("Cyron cannot prepare its quarantine folder: {error}"))?;
        let outcome = cleanup::execute_plan(&held.plan, &root, &AtomicBool::new(false), &|_| {});
        let at = now_secs();
        let log = match &outcome {
            Ok(report) => crate::commands::cleanup_log_entry(report, at),
            Err(error) => crate::commands::failed_cleanup_log(
                &held.plan.plan_id,
                held.plan.specs.iter().map(|spec| spec.id.clone()).collect(),
                error,
                at,
            ),
        };
        let _ = cleanup::append_log(&self.data_dir, &log);
        let report = outcome?;
        Ok(json!({
            "runId": report.run_id,
            "status": log.status,
            "quarantined": report.quarantined,
            "skipped": report.skipped,
            "failed": report.failed,
            "bytesMoved": report.bytes,
            "sizeMoved": crate::commands::human_bytes(report.bytes),
            "emptyFoldersRemoved": report.dirs_removed,
            "quarantineDir": report.quarantine_dir,
            "purgeAt": report.purge_at,
            "items": report.items.iter().take(MAX_REPORT_ITEMS).collect::<Vec<_>>(),
            "errors": report.errors,
            "restore": "Open Cyron > Recovery to restore or purge this batch."
        }))
    }

    /// Asks the human at the client to confirm. Other requests that arrive
    /// meanwhile are answered as busy; a cancel for this call aborts it.
    fn elicit(&mut self, message: String, call_id: Option<Value>) -> Result<Value, String> {
        self.requests += 1;
        let id = format!("cyron-confirm-{}", self.requests);
        self.transport.send(&json!({
            "jsonrpc": "2.0", "id": id, "method": "elicitation/create",
            "params": {
                "message": message,
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "confirmationCode": {
                            "type": "string",
                            "title": "Confirmation code",
                            "description": "Type the code shown above to approve this exact plan."
                        }
                    },
                    "required": ["confirmationCode"]
                }
            }
        }));
        loop {
            let message = self.transport.recv().ok_or("The MCP client disconnected. Nothing was moved.")?;
            match message.get("method").and_then(Value::as_str) {
                None if message.get("id").and_then(Value::as_str) == Some(id.as_str()) => {
                    if let Some(error) = message.get("error") {
                        return Err(format!("The client could not show the confirmation ({error}). Nothing was moved."));
                    }
                    return Ok(message.get("result").cloned().unwrap_or_default());
                }
                None => {}
                Some("notifications/cancelled") => {
                    if call_id.is_some() && message.pointer("/params/requestId") == call_id.as_ref() {
                        return Err("The request was cancelled. Nothing was moved.".into());
                    }
                }
                Some(method) => {
                    if let Some(other) = message.get("id") {
                        let reply = if method == "ping" {
                            json!({ "jsonrpc": "2.0", "id": other, "result": {} })
                        } else {
                            json!({ "jsonrpc": "2.0", "id": other, "error": { "code": -32000, "message": "Cyron is waiting for the user to confirm a cleanup plan." } })
                        };
                        self.transport.send(&reply);
                    }
                }
            }
        }
    }
}

/* ------------------------------------------------------------------ tools */

fn tool_definitions() -> Value {
    json!([
        {
            "name": "scan_folder",
            "title": "Scan a folder (read-only)",
            "description": "Lists the direct children of one folder with kind, size, file count and last-modified time (newest first), and whether Cyron would accept each one in a cleanup plan. Changes nothing.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Absolute folder path." } },
                "required": ["path"]
            },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false }
        },
        {
            "name": "prepare_cleanup_plan",
            "title": "Prepare a cleanup plan (read-only)",
            "description": "Measures the exact paths to clean and returns a plan: each path, its action (a folder keeps itself and loses its contents; a file moves to quarantine), sizes, exclusions and skipped entries, plus planId and planDigest. Changes nothing. Show the whole plan to the user before asking to execute it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": { "type": "array", "items": { "type": "string" }, "description": "Absolute paths of folders to empty or files to remove." },
                    "exclusions": { "type": "array", "items": { "type": "string" }, "description": "Absolute paths under the selection to keep untouched." }
                },
                "required": ["paths"]
            },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false }
        },
        {
            "name": "execute_cleanup_plan",
            "title": "Execute a reviewed cleanup plan",
            "description": "Moves the files of one reviewed plan to Cyron quarantine. Cyron asks the user directly (MCP elicitation) to approve the exact plan with a one-time code; an agent cannot approve on the user's behalf. Plans are single use and expire after 10 minutes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "planId": { "type": "string" },
                    "planDigest": { "type": "string" }
                },
                "required": ["planId", "planDigest"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false }
        }
    ])
}

fn scan_folder(args: &Value, data_dir: &Path) -> Result<Value, String> {
    let raw = args.get("path").and_then(Value::as_str).ok_or("path is required.")?;
    let folder = PathBuf::from(raw.trim());
    if !folder.is_absolute() {
        return Err(format!("Give an absolute folder path: {raw}"));
    }
    let meta = fs::symlink_metadata(&folder).map_err(|error| format!("{raw}: {error}"))?;
    if cleanup::is_reparse(&folder) {
        return Err(format!("{raw} is a link or junction; Cyron never follows links."));
    }
    if !meta.is_dir() {
        return Err(format!("{raw} is not a folder."));
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(&folder).map_err(|error| format!("{raw}: {error}"))?.flatten() {
        if entries.len() >= MAX_SCAN_ENTRIES {
            truncated = true;
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        let link = meta.file_attributes() & 0x400 != 0;
        let (bytes, files, partial) = if link { (0, 0, false) } else { cleanup::measure_path(&path) };
        let refusal = selection_refusal(&path, data_dir);
        entries.push(json!({
            "path": path.to_string_lossy(),
            "name": entry.file_name().to_string_lossy(),
            "kind": if link { "link" } else if meta.is_dir() { "folder" } else { "file" },
            "bytes": bytes,
            "size": crate::commands::human_bytes(bytes),
            "files": files,
            "partial": partial,
            "modified": unix_secs(meta.modified().ok()),
            "selectable": refusal.is_none(),
            "refusal": refusal,
        }));
    }
    entries.sort_by(|a, b| b["modified"].as_u64().cmp(&a["modified"].as_u64()));
    let folder_refusal = selection_refusal(&folder, data_dir);
    Ok(json!({
        "folder": folder.to_string_lossy(),
        "folderSelectable": folder_refusal.is_none(),
        "folderRefusal": folder_refusal,
        "entries": entries,
        "truncated": truncated,
        "note": "Read-only scan. Nothing was changed."
    }))
}

/// Why Cyron would refuse to put this path in a plan, if it would. The cleaner's
/// own guard runs first; links and Cyron's own data folder are refused too.
fn selection_refusal(path: &Path, data_dir: &Path) -> Option<String> {
    if let Err(reason) = cleanup::guard_path(path) {
        return Some(reason);
    }
    if cleanup::is_reparse(path) {
        return Some("link or junction; Cyron never follows links".into());
    }
    if cleanup::is_within(path, data_dir) || cleanup::is_within(data_dir, path) {
        return Some("holds Cyron's own data and quarantine".into());
    }
    None
}

fn action_text(is_dir: bool) -> &'static str {
    if is_dir {
        "Empty this folder: move every file inside to quarantine, remove emptied subfolders, keep the folder itself"
    } else {
        "Move this file to quarantine"
    }
}

/// Binds approval to the exact plan: targets, exclusions and every planned
/// file's size and write time.
fn plan_digest(plan: &CleanupPlan) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("plan\t{}\t{}\n", plan.plan_id, plan.expires_at));
    for spec in &plan.specs {
        hasher.update(format!("target\t{}\n", cleanup::normalize_key(&spec.path)));
    }
    for exclusion in &plan.exclusions {
        hasher.update(format!("exclude\t{}\n", cleanup::normalize_key(exclusion)));
    }
    let mut files: Vec<_> = plan.snapshot_paths.iter().collect();
    files.sort_by(|a, b| a.0.cmp(b.0));
    for (key, snapshot) in files {
        hasher.update(format!("file\t{key}\t{}\t{}\n", snapshot.size, snapshot.last_write_time));
    }
    hasher.update(format!("total\t{}\t{}\n", plan.expected_files, plan.expected_bytes));
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn confirmation_message(view: &Value, code: &str) -> String {
    let mut text = String::from("Cyron: an agent asks to clean files. Approve only if this matches what you reviewed in chat.\n\n");
    for item in view["items"].as_array().into_iter().flatten() {
        text.push_str(&format!(
            "- {}\n  {} ({}, {} files)\n",
            item["path"].as_str().unwrap_or(""),
            item["action"].as_str().unwrap_or(""),
            item["size"].as_str().unwrap_or(""),
            item["files"]
        ));
    }
    let exclusions: Vec<&str> = view["exclusions"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !exclusions.is_empty() {
        text.push_str(&format!("\nKept (excluded): {}\n", exclusions.join("; ")));
    }
    text.push_str(&format!(
        "\nTotal: {} files, {}. Files go to Cyron quarantine and stay there until restored or deleted from Recovery.\nPlan {} · digest {}\n\nTo approve, type this code: {code}",
        view["totalFiles"],
        view["totalSize"].as_str().unwrap_or(""),
        view["planId"].as_str().unwrap_or(""),
        &view["planDigest"].as_str().unwrap_or("")[..12.min(view["planDigest"].as_str().unwrap_or("").len())],
    ));
    text
}

/// Six characters from the OS random source; only the human sees it.
fn cleanup_code() -> String {
    crate::leftovers::generate_crypto_nonce(3).to_ascii_uppercase()
}

fn string_list(args: &Value, key: &str) -> Result<Vec<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| value.as_str().map(str::to_string).ok_or(format!("{key} must be a list of strings.")))
            .collect(),
        Some(_) => Err(format!("{key} must be a list of strings.")),
    }
}

fn unix_secs(time: Option<SystemTime>) -> Option<u64> {
    time?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

fn now_secs() -> u64 {
    unix_secs(Some(SystemTime::now())).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::fs::File;
    use std::time::Duration;

    type Reply = Box<dyn FnMut(&Value) -> Vec<Value>>;

    /// In-process client: messages the server sends are recorded, and an
    /// elicitation request is answered by `reply`, as the human would.
    struct TestTransport {
        inbox: VecDeque<Value>,
        sent: Vec<Value>,
        reply: Reply,
    }

    impl Transport for TestTransport {
        fn recv(&mut self) -> Option<Value> {
            self.inbox.pop_front()
        }
        fn send(&mut self, message: &Value) {
            self.sent.push(message.clone());
            if message["method"] == "elicitation/create" {
                let answers = (self.reply)(message);
                self.inbox.extend(answers);
            }
        }
    }

    fn fixture(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("cyron-mcp-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("fixture root");
        root
    }

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).expect("parent");
        fs::write(path, vec![b'x'; bytes]).expect("fixture file");
    }

    fn server(root: &Path, elicitation: bool, reply: Reply) -> Server<TestTransport> {
        let transport = TestTransport { inbox: VecDeque::new(), sent: Vec::new(), reply };
        let mut server = Server::new(transport, root.join("data"));
        let capabilities = if elicitation { json!({ "elicitation": {} }) } else { json!({}) };
        server.handle(json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": capabilities, "clientInfo": { "name": "test" } }
        }));
        server
    }

    fn call(server: &mut Server<TestTransport>, name: &str, args: Value) -> Value {
        server.requests += 1;
        let id = 1000 + server.requests;
        server.handle(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } }));
        let reply = server.transport.sent.last().cloned().expect("reply");
        assert_eq!(reply["id"], id, "the last message answers the call");
        reply["result"].clone()
    }

    fn ok(result: &Value) -> &Value {
        assert_eq!(result["isError"], false, "tool failed: {}", result["content"][0]["text"]);
        &result["structuredContent"]
    }

    fn err(result: &Value) -> String {
        assert_eq!(result["isError"], true, "expected a refusal: {result}");
        result["content"][0]["text"].as_str().unwrap_or("").to_string()
    }

    fn code_in(elicitation: &Value) -> String {
        let text = elicitation["params"]["message"].as_str().expect("message");
        text.rsplit("type this code: ").next().expect("code").trim().to_string()
    }

    fn answer(elicitation: &Value, action: &str, code: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": elicitation["id"], "result": { "action": action, "content": { "confirmationCode": code } } })
    }

    fn human_types_the_code() -> Reply {
        Box::new(|request| vec![answer(request, "accept", &code_in(request))])
    }

    fn execute(server: &mut Server<TestTransport>, plan: &Value) -> Value {
        call(server, "execute_cleanup_plan", json!({ "planId": plan["planId"], "planDigest": plan["planDigest"] }))
    }

    fn elicitations(server: &Server<TestTransport>) -> Vec<Value> {
        server.transport.sent.iter().filter(|m| m["method"] == "elicitation/create").cloned().collect()
    }

    #[test]
    fn handshake_lists_three_tools() {
        let root = fixture("handshake");
        let mut server = server(&root, true, human_types_the_code());
        assert_eq!(server.transport.sent[0]["result"]["protocolVersion"], "2025-06-18");
        assert!(server.client_elicitation);
        server.handle(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
        let names: Vec<String> = server.transport.sent[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["scan_folder", "prepare_cleanup_plan", "execute_cleanup_plan"]);
        server.handle(json!({ "jsonrpc": "2.0", "id": 2, "method": "nope" }));
        assert_eq!(server.transport.sent[2]["error"]["code"], -32601);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clears_a_cache_folder_but_keeps_it_and_its_exclusion() {
        let root = fixture("cache");
        let cache = root.join("app").join("cache");
        write(&cache.join("a.bin"), 10);
        write(&cache.join("sub").join("b.bin"), 20);
        write(&cache.join("keep.txt"), 5);
        let keep = cache.join("keep.txt");
        let mut server = server(&root, true, human_types_the_code());

        let scan = call(&mut server, "scan_folder", json!({ "path": root.join("app") }));
        let entry = &ok(&scan)["entries"][0];
        assert_eq!(entry["kind"], "folder");
        assert_eq!(entry["bytes"], 35);
        assert_eq!(entry["selectable"], true);

        let prepared = call(&mut server, "prepare_cleanup_plan", json!({ "paths": [cache], "exclusions": [keep] }));
        let plan = ok(&prepared).clone();
        assert!(plan["items"][0]["action"].as_str().unwrap().contains("keep the folder itself"));
        assert_eq!(plan["totalFiles"], 2);
        assert_eq!(plan["totalBytes"], 30);
        assert_eq!(plan["exclusions"][0], keep.to_string_lossy().as_ref());
        assert!(elicitations(&server).is_empty(), "preparing never asks or moves anything");
        assert!(cache.join("a.bin").exists());

        let report = execute(&mut server, &plan);
        let report = ok(&report).clone();
        let asked = elicitations(&server);
        assert_eq!(asked.len(), 1);
        let message = asked[0]["params"]["message"].as_str().unwrap();
        assert!(message.contains(&*cache.to_string_lossy()) && message.contains("Kept (excluded)"));
        assert!(!report.to_string().contains(&code_in(&asked[0])), "the code never reaches the agent");

        assert_eq!(report["quarantined"], 2);
        assert_eq!(report["bytesMoved"], 30);
        assert!(cache.is_dir(), "the folder itself stays");
        assert!(keep.exists(), "the exclusion stays");
        assert!(!cache.join("a.bin").exists() && !cache.join("sub").join("b.bin").exists());
        assert!(root.join("data").join("cleanup-log.json").exists(), "the run is logged");
        assert!(Path::new(report["quarantineDir"].as_str().unwrap()).join("manifest.json").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_older_releases_and_keeps_rollback_versions() {
        let root = fixture("releases");
        let releases = root.join("releases");
        let now = SystemTime::now();
        for (name, days_old) in [("v1.0.0.zip", 4), ("v1.1.0.zip", 3), ("v1.2.0.zip", 2)] {
            let path = releases.join(name);
            write(&path, 100);
            let file = File::options().write(true).open(&path).expect("open");
            file.set_modified(now - Duration::from_secs(days_old * 86_400)).expect("mtime");
        }
        write(&releases.join("v1.3.0").join("app.exe"), 50);
        let mut server = server(&root, true, human_types_the_code());

        let scan = call(&mut server, "scan_folder", json!({ "path": releases }));
        let names: Vec<String> = ok(&scan)["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["v1.3.0", "v1.2.0.zip", "v1.1.0.zip", "v1.0.0.zip"], "newest first");

        let old = [releases.join("v1.0.0.zip"), releases.join("v1.1.0.zip")];
        let prepared = call(&mut server, "prepare_cleanup_plan", json!({ "paths": old }));
        let plan = ok(&prepared).clone();
        assert_eq!(plan["items"][0]["action"], "Move this file to quarantine");
        assert_eq!(plan["totalBytes"], 200);

        let report = execute(&mut server, &plan);
        assert_eq!(ok(&report)["quarantined"], 2);
        assert!(old.iter().all(|path| !path.exists()));
        assert!(releases.join("v1.2.0.zip").exists() && releases.join("v1.3.0").join("app.exe").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn agent_cannot_approve_without_an_elicitation_client() {
        let root = fixture("no-elicitation");
        let file = root.join("old").join("a.zip");
        write(&file, 10);
        let mut server = server(&root, false, human_types_the_code());
        let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
        let refused = call(
            &mut server,
            "execute_cleanup_plan",
            json!({ "planId": plan["planId"], "planDigest": plan["planDigest"], "approved": true, "confirmationCode": "ABC123" }),
        );
        assert!(err(&refused).contains("elicitation"));
        assert!(elicitations(&server).is_empty());
        assert!(file.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn wrong_code_decline_digest_mismatch_and_expiry_move_nothing_and_burn_the_plan() {
        let root = fixture("refusals");
        let file = root.join("old").join("a.zip");
        write(&file, 10);

        let wrong: Reply = Box::new(|request| vec![answer(request, "accept", "ZZZZZZ")]);
        let decline: Reply = Box::new(|request| {
            vec![json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "action": "decline" } })]
        });
        for (reply, expected) in [(wrong, "did not match"), (decline, "did not approve")] {
            let mut server = server(&root, true, reply);
            let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
            assert!(err(&execute(&mut server, &plan)).contains(expected));
            assert!(file.exists());
            assert!(err(&execute(&mut server, &plan)).contains("already used"), "single use");
        }

        let mut server = server(&root, true, human_types_the_code());
        let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
        let forged = call(&mut server, "execute_cleanup_plan", json!({ "planId": plan["planId"], "planDigest": "0".repeat(64) }));
        assert!(err(&forged).contains("does not match"));
        assert!(elicitations(&server).is_empty(), "a bad digest never reaches the user");
        assert!(err(&execute(&mut server, &plan)).contains("already used"));
        assert!(file.exists());

        let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
        server.plans.get_mut(plan["planId"].as_str().unwrap()).unwrap().plan.expires_at = 1;
        assert!(err(&execute(&mut server, &plan)).contains("expired"));
        assert!(file.exists());

        let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
        ok(&execute(&mut server, &plan));
        assert!(!file.exists());
        assert!(err(&execute(&mut server, &plan)).contains("already used"), "no replay");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_changed_after_review_is_not_cleaned() {
        let root = fixture("changed");
        let file = root.join("old").join("a.zip");
        write(&file, 10);
        // The file changes while the human reads the confirmation.
        let changed = file.clone();
        let reply: Reply = Box::new(move |request| {
            fs::write(&changed, b"edited after review").expect("edit");
            vec![answer(request, "accept", &code_in(request))]
        });
        let mut server = server(&root, true, reply);
        let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
        let report = execute(&mut server, &plan);
        assert_eq!(ok(&report)["quarantined"], 0);
        assert_eq!(fs::read(&file).expect("kept"), b"edited after review");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn waiting_for_the_user_answers_ping_refuses_other_calls_and_honours_cancel() {
        let root = fixture("cancel");
        let file = root.join("old").join("a.zip");
        write(&file, 10);
        let reply: Reply = Box::new(|_| {
            vec![
                json!({ "jsonrpc": "2.0", "id": 77, "method": "ping" }),
                json!({ "jsonrpc": "2.0", "id": 78, "method": "tools/list" }),
                json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1002 } }),
            ]
        });
        let mut server = server(&root, true, reply);
        let plan = ok(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": [file] }))).clone();
        assert!(err(&execute(&mut server, &plan)).contains("cancelled"));
        let sent = &server.transport.sent;
        assert!(sent.iter().any(|m| m["id"] == 77 && m["result"].is_object()));
        assert!(sent.iter().any(|m| m["id"] == 78 && m["error"]["code"] == -32000));
        assert!(file.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unsafe_selections_are_refused_before_planning() {
        let root = fixture("guard");
        let cache = root.join("cache");
        write(&cache.join("sub").join("a.bin"), 10);
        fs::create_dir_all(root.join("data").join("quarantine")).expect("data dir");
        let mut server = server(&root, true, human_types_the_code());
        let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let profile = std::env::var("USERPROFILE").expect("USERPROFILE");
        let cases = [
            json!(["cache"]),
            json!([r"C:\"]),
            json!([windows]),
            json!([profile]),
            json!([root.join("data")]),
            json!([root.join("data").join("quarantine")]),
            json!([root]),
            json!([cache, cache.join("sub")]),
            json!([cache, cache]),
            json!([root.join("missing")]),
            json!([]),
        ];
        for paths in cases {
            err(&call(&mut server, "prepare_cleanup_plan", json!({ "paths": paths })));
        }
        assert!(server.plans.is_empty());
        assert!(cache.join("sub").join("a.bin").exists());

        let scan = call(&mut server, "scan_folder", json!({ "path": root }));
        let entries = ok(&scan)["entries"].as_array().unwrap().clone();
        let data = entries.iter().find(|e| e["name"] == "data").unwrap();
        assert_eq!(data["selectable"], false);
        let _ = fs::remove_dir_all(&root);
    }
}
