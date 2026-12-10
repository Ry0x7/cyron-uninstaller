//! Drives `cyron --mcp` over real stdio pipes, as an MCP client would, against
//! a disposable fixture. APPDATA points at the fixture so the quarantine and
//! log never touch the real Cyron data folder.

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

struct Client {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Client {
    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{message}").expect("write");
        self.stdin.flush().expect("flush");
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read");
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON: {line:?}"))
    }

    fn call(&mut self, id: u64, name: &str, args: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } }));
        self.read()
    }
}

#[test]
fn mcp_stdio_client_scans_plans_confirms_and_cleans_a_fixture() {
    let root = std::env::temp_dir().join(format!("cyron-mcp-stdio-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cache = root.join("work").join("cache");
    fs::create_dir_all(cache.join("nested")).expect("fixture");
    fs::write(cache.join("a.tmp"), b"aaaa").expect("fixture");
    fs::write(cache.join("nested").join("b.tmp"), b"bbbbbb").expect("fixture");
    let appdata = root.join("appdata");
    fs::create_dir_all(&appdata).expect("appdata");

    let mut child = Command::new(env!("CARGO_BIN_EXE_cyron"))
        .arg("--mcp")
        .env("APPDATA", &appdata)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn cyron --mcp");
    let mut client = Client {
        stdin: child.stdin.take().unwrap(),
        stdout: BufReader::new(child.stdout.take().unwrap()),
    };

    client.send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": { "elicitation": {} }, "clientInfo": { "name": "stdio-test", "version": "1" }
    }}));
    assert_eq!(client.read()["result"]["serverInfo"]["name"], "cyron");
    client.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    client.send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    assert_eq!(client.read()["result"]["tools"].as_array().unwrap().len(), 3);

    let scan = client.call(3, "scan_folder", json!({ "path": root.join("work") }));
    assert_eq!(scan["result"]["structuredContent"]["entries"][0]["bytes"], 10);

    let plan = client.call(4, "prepare_cleanup_plan", json!({ "paths": [cache] }))["result"]["structuredContent"].clone();
    assert_eq!(plan["totalFiles"], 2);

    client.send(json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {
        "name": "execute_cleanup_plan", "arguments": { "planId": plan["planId"], "planDigest": plan["planDigest"] }
    }}));
    let ask = client.read();
    assert_eq!(ask["method"], "elicitation/create");
    let message = ask["params"]["message"].as_str().unwrap();
    let code = message.rsplit("type this code: ").next().unwrap().trim();
    client.send(json!({ "jsonrpc": "2.0", "id": ask["id"], "result": { "action": "accept", "content": { "confirmationCode": code } } }));
    let done = client.read();
    assert_eq!(done["id"], 5);
    assert_eq!(done["result"]["isError"], false, "{done}");
    assert_eq!(done["result"]["structuredContent"]["quarantined"], 2);

    assert!(cache.is_dir() && fs::read_dir(&cache).unwrap().next().is_none(), "folder kept, contents moved");
    let data = appdata.join("dev.cyron.uninstaller");
    assert!(data.join("cleanup-log.json").exists());
    assert!(data.join("quarantine").is_dir());

    drop(client);
    assert!(child.wait().expect("exit").success(), "server exits cleanly when stdin closes");
    let _ = fs::remove_dir_all(&root);
}
