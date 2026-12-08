pub mod app_history;
pub mod apps;
pub mod analyzer_actions;
pub mod caches;
pub mod cleanup;
pub mod devscan;
pub mod commands;
pub mod duplicates;
pub mod explorer;
pub mod fs;
pub mod hardware;
pub mod health;
pub mod history;
pub mod hunter;
pub mod index;
pub mod leftovers;
pub mod mcp;
pub mod mft;
pub mod perf;
pub mod perf_live;
pub mod process;
mod privileges;
pub mod providers;
pub mod scan;
pub mod searchindex;
pub mod storage;
pub mod store;
pub mod system;
pub mod uninstall;
pub mod volumes;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Tracks in-flight scans so the UI can cancel them, plus the single-use
/// cleanup and uninstallation plans a preview hands back and the backend read-only switch.
pub struct AppState {
    pub analyzer_actions: Arc<analyzer_actions::AnalyzerActionState>,
    pub scans: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub duplicate_scans: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub plans: Arc<Mutex<HashMap<String, cleanup::CleanupPlan>>>,
    /// Read-only project scans whose artifact ids are the only inputs accepted
    /// by the developer cleanup preview and verification commands.
    pub developer_scans: Arc<Mutex<HashMap<String, devscan::DeveloperStorageScan>>>,
    pub cleanup_jobs: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub uninstall_plans: Arc<Mutex<HashMap<String, uninstall::StoredUninstallPlan>>>,
    pub batch_uninstall_plans: Arc<Mutex<HashMap<String, uninstall::StoredBatchUninstallPlan>>>,
    pub store_uninstall_plans: Arc<Mutex<HashMap<String, store::StoredStoreUninstallPlan>>>,
    pub batch_uninstall_jobs: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub process_snapshots: Arc<Mutex<HashMap<String, process::StoredProcessSnapshot>>>,
    /// Single-use, expiring End task approvals from the Performance table.
    pub end_task_plans: Arc<Mutex<HashMap<String, process::EndTaskPlan>>>,
    pub hunter_snapshots: Arc<Mutex<HashMap<String, process::StoredProcessSnapshot>>>,
    pub leftover_plans: Arc<Mutex<HashMap<String, leftovers::StoredLeftoverPlan>>>,
    pub broken_entry_plans: Arc<Mutex<HashMap<String, leftovers::StoredBrokenEntryPlan>>>,
    pub dead_startup_plans: Arc<Mutex<HashMap<String, health::DeadStartupPlan>>>,
    pub app_snapshots: Arc<Mutex<HashMap<String, apps::InstalledApp>>>,
    pub hunter_app_snapshots: Arc<Mutex<HashMap<String, apps::InstalledApp>>>,
    pub force_delete_plans: Arc<Mutex<HashMap<String, explorer::StoredForceDeletePlan>>>,
    pub kill_process_plans: Arc<Mutex<HashMap<String, explorer::StoredKillProcessPlan>>>,
    pub cached_apps: Arc<Mutex<Option<(std::time::Instant, apps::AppInventory)>>>,
    pub startup_route: Arc<Mutex<StartupRouteSlot>>,
    /// One optional Windows Performance Recorder session started by this app.
    pub performance_trace: Arc<Mutex<Option<perf::TraceSession>>>,
    pub index_manager: Arc<index::IndexManager>,
    /// Native, read-only file index used by the Search destination.
    pub search_index: Arc<searchindex::SearchState>,
    /// True until the user deliberately enables cleaning.
    pub read_only: Arc<AtomicBool>,
    pub(crate) session_writes: privileges::SessionWrites,
}

/// One pending startup route plus the order of second-instance launches. Only
/// the newest launch may store its route, so a slow registry lookup from an
/// older launch cannot overwrite the folder the user clicked last.
pub struct StartupRouteSlot {
    next_sequence: u64,
    pending: Option<explorer::StartupRoute>,
}

impl StartupRouteSlot {
    fn new(pending: Option<explorer::StartupRoute>) -> Self {
        Self {
            next_sequence: 0,
            pending,
        }
    }

    /// Claims this launch's place before parsing leaves the window thread.
    fn begin(&mut self) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        sequence
    }

    /// Stores the route only while no later launch has begun. A parser that
    /// resolves after a newer launch is a no-op, so the last click wins even
    /// when its route is cheaper to resolve.
    fn store_latest(&mut self, sequence: u64, route: explorer::StartupRoute) -> bool {
        if sequence + 1 != self.next_sequence {
            return false;
        }
        self.pending = Some(route);
        true
    }

    pub(crate) fn take(&mut self) -> Option<explorer::StartupRoute> {
        self.pending.take()
    }
}

impl Default for StartupRouteSlot {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            analyzer_actions: Arc::default(),
            scans: Arc::default(),
            duplicate_scans: Arc::default(),
            plans: Arc::default(),
            developer_scans: Arc::default(),
            cleanup_jobs: Arc::default(),
            uninstall_plans: Arc::default(),
            batch_uninstall_plans: Arc::default(),
            store_uninstall_plans: Arc::default(),
            batch_uninstall_jobs: Arc::default(),
            process_snapshots: Arc::default(),
            end_task_plans: Arc::default(),
            hunter_snapshots: Arc::default(),
            leftover_plans: Arc::default(),
            broken_entry_plans: Arc::default(),
            dead_startup_plans: Arc::default(),
            app_snapshots: Arc::default(),
            hunter_app_snapshots: Arc::default(),
            force_delete_plans: Arc::default(),
            kill_process_plans: Arc::default(),
            cached_apps: Arc::default(),
            startup_route: Arc::default(),
            performance_trace: Arc::default(),
            index_manager: Arc::default(),
            search_index: Arc::default(),
            read_only: Arc::new(AtomicBool::new(true)),
            session_writes: privileges::SessionWrites::default(),
        }
    }
}

/// Emitted after a second instance's command line has been stored as the
/// pending startup route, so the webview can take it through `get_startup_route`.
const STARTUP_ROUTE_EVENT: &str = "cyron-startup-route";

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let startup_route = match privileges::wait_for_restart(&args[1..]) {
        Ok(true) => Some(explorer::StartupRoute {
            view: "settings".into(),
            path: None,
            subview: Some("safety".into()),
            target_app_id: None,
            action: None,
            note: None,
        }),
        Ok(false) => explorer::parse_startup_args(&args),
        Err(error) => {
            eprintln!("Could not restart Cyron: {error}");
            return;
        }
    };
    let mut state = AppState::default();
    state.startup_route = Arc::new(Mutex::new(StartupRouteSlot::new(startup_route)));

    tauri::Builder::default()
        // Registered before any other plugin: an extra process (for example a
        // second "Analyze with Cyron" shell verb) exits during setup before it
        // can create a window, handing its command line to this instance. We
        // reuse the running main window instead of growing the window pile.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            use tauri::{Emitter, Manager};
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
            // Claim this launch's place before parsing leaves the window
            // thread, so a slower earlier route cannot overwrite a newer one
            // when it resolves.
            let sequence = match app.state::<AppState>().startup_route.lock() {
                Ok(mut slot) => slot.begin(),
                Err(_) => return,
            };
            // Resolving an executable route reads the uninstall registry, so
            // keep it off the window thread. The route joins the same pending
            // slot the cold-start path already hands to `get_startup_route`.
            let app = app.clone();
            std::thread::spawn(move || {
                let Some(route) = explorer::parse_startup_args(&args) else {
                    return;
                };
                let state = app.state::<AppState>();
                let Ok(mut slot) = state.startup_route.lock() else {
                    return;
                };
                if !slot.store_latest(sequence, route) {
                    return;
                }
                drop(slot);
                let _ = app.emit(STARTUP_ROUTE_EVENT, ());
            });
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::list_installed_apps,
            commands::list_removed_apps,
            commands::list_app_history,
            commands::list_volumes,
            commands::list_caches,
            commands::scan_developer_storage,
            commands::preview_developer_cleanup,
            commands::verify_developer_cleanup,
            commands::prepare_analyzer_action,
            commands::execute_analyzer_action,
            commands::cancel_analyzer_action,
            commands::start_scan,
            commands::cancel_scan,
            commands::start_duplicate_scan,
            commands::cancel_duplicate_scan,
            commands::measure_path,
            commands::reveal_path,
            commands::get_history,
            commands::clear_history,
            commands::get_cleanup_mode,
            commands::set_cleanup_mode,
            commands::get_administrator_mode,
            commands::restart_with_administrator_mode,
            commands::preview_cleanup,
            commands::preview_remnant_cleanup,
            commands::start_cleanup,
            commands::list_quarantine,
            commands::restore_quarantine,
            commands::purge_quarantine,
            commands::get_cleanup_log,
            commands::prepare_uninstall,
            commands::prepare_batch_uninstall,
            commands::prepare_store_uninstall,
            commands::execute_store_uninstall,
            commands::discover_app_processes,
            commands::terminate_app_processes,
            commands::parse_uninstall_command,
            commands::execute_uninstall,
            commands::scan_app_leftovers,
            commands::scan_named_remnants,
            commands::clean_app_leftovers,
            commands::execute_batch_uninstall,
            commands::cancel_batch_uninstall,
            commands::get_startup_route,
            commands::get_explorer_integration_status,
            commands::set_explorer_integration,
            commands::repair_explorer_integration,
            commands::list_cleanup_providers,
            commands::inspect_cleanable_directory,
            commands::query_directory_children,
            commands::search_indexed_files,
            commands::get_scan_index_stats,
            commands::snapshot_app_identity,
            commands::prepare_broken_inventory_cleanup,
            commands::execute_broken_inventory_cleanup,
            commands::prepare_forced_removal_cleanup,
            commands::execute_forced_removal_cleanup,
            commands::restore_registry_backup,
            commands::resolve_cursor_target,
            commands::get_system_specs,
            commands::list_startup_items,
            commands::set_startup_item_enabled,
            commands::scan_dead_entries,
            commands::prepare_dead_startup_removal,
            commands::execute_dead_startup_removal,
            commands::capture_performance_snapshot,
            commands::sample_live_performance,
            commands::read_hardware_profile,
            commands::read_thermal_sensors,
            commands::list_performance_baselines,
            commands::record_performance_baseline,
            commands::start_performance_trace,
            commands::stop_performance_trace,
            commands::open_performance_settings,
            commands::prepare_force_delete_plan,
            commands::execute_force_delete_plan,
            commands::terminate_force_delete_locking_process,
            commands::prepare_kill_process_plan,
            commands::execute_kill_process_plan,
            commands::prepare_end_task,
            commands::execute_end_task,
            commands::find_locking_processes,
            commands::search_index_status,
            commands::build_search_index,
            commands::cancel_search_index_build,
            commands::query_search_index,
            commands::export_search_results,
        ])
        .setup(|app| {
            use tauri::Manager;
            let state = app.state::<AppState>();
            searchindex::start_cached_load(
                app.handle().clone(),
                Arc::clone(&state.search_index),
            );
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Cyron");
}

#[cfg(test)]
mod startup_route_tests {
    use super::*;

    fn route(path: &str) -> explorer::StartupRoute {
        explorer::StartupRoute {
            view: "analyzer".to_string(),
            path: Some(path.to_string()),
            subview: Some("map".to_string()),
            target_app_id: None,
            action: Some("scan".to_string()),
            note: None,
        }
    }

    #[test]
    fn older_launch_cannot_overwrite_a_newer_one() {
        let mut slot = StartupRouteSlot::default();
        let older = slot.begin();
        let newer = slot.begin();

        assert!(!slot.store_latest(older, route("A")));
        assert!(slot.store_latest(newer, route("B")));
        assert_eq!(slot.take().unwrap().path.as_deref(), Some("B"));
        assert!(slot.take().is_none());
    }

    #[test]
    fn later_launch_replaces_a_route_stored_before_it_began() {
        let mut slot = StartupRouteSlot::default();
        let older = slot.begin();
        assert!(slot.store_latest(older, route("A")));

        let newer = slot.begin();
        assert!(slot.store_latest(newer, route("B")));
        assert_eq!(slot.take().unwrap().path.as_deref(), Some("B"));
    }

    #[test]
    fn stale_launch_cannot_refill_after_the_newer_route_was_taken() {
        let mut slot = StartupRouteSlot::default();
        let older = slot.begin();
        let newer = slot.begin();
        assert!(slot.store_latest(newer, route("B")));
        assert_eq!(slot.take().unwrap().path.as_deref(), Some("B"));

        assert!(!slot.store_latest(older, route("A")));
        assert!(slot.take().is_none());
    }
}
