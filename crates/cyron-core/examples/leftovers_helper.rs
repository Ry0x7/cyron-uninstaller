//! `cyron.exe --leftovers-helper` without the window, for the leftover tests.
//!
//! `leftovers_helper --leftovers-helper <file> <sha256> <nonce>` is the
//! helper. `leftovers_helper remove <folder> <name> <data dir>` plays the
//! window: it removes the folder of a program that isn't installed any more
//! and prints the outcome as JSON, asking Windows for permission when needed.

use cyron_core::leftover_cleanup::{ChosenItem, CleanupRequest};
use cyron_core::leftover_guard::{Installed, RemovedProgram};
use cyron_core::{leftover_helper, leftover_waiting};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(leftover_helper::HELPER_ARG) => std::process::exit(leftover_helper::main(&args[2..])),
        Some("remove") => {
            let request = CleanupRequest {
                program: RemovedProgram {
                    app_id: format!("machine-64|{}", args[3]),
                    name: args[3].clone(),
                    install_location: Some(args[2].clone()),
                    ..Default::default()
                },
                items: vec![ChosenItem {
                    id: "0".into(),
                    kind: "directory".into(),
                    path: args[2].clone(),
                    seen: None,
                }],
                ..Default::default()
            };
            let data_dir = Path::new(&args[4]);
            let quarantine = data_dir.join("quarantine");
            std::fs::create_dir_all(&quarantine).expect("quarantine");
            println!("ELEVATED {}", cyron_core::mft::is_elevated());
            println!("LIST {:?}", cyron_core::apps::discover_apps().warnings);
            let outcome = leftover_waiting::remove(
                &request,
                &quarantine,
                data_dir,
                &Installed::read(),
                &|_| {},
            );
            println!("OUTCOME {}", serde_json::to_string(&outcome).expect("json"));
        }
        _ => std::process::exit(2),
    }
}
