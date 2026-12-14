// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `cyron.exe --mcp` serves the local MCP interface over stdio instead of opening the window.
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        std::process::exit(cyron_lib::mcp::run_stdio());
    }
    cyron_lib::run()
}
