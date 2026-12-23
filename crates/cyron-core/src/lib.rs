pub mod app_history;
pub mod app_logo;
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
pub mod host;
pub mod health;
pub mod history;
pub mod hunter;
pub mod index;
pub mod leftover_cleanup;
pub mod leftover_guard;
pub mod leftover_helper;
pub mod leftover_store;
pub mod leftover_system;
pub mod leftover_waiting;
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
pub mod secure_fs;
pub mod secure_reg;
pub mod storage;
pub mod store;
pub mod system;
pub mod uninstall;
pub mod updates;
mod uninstall_process;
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
    pub fn new(pending: Option<explorer::StartupRoute>) -> Self {
        Self {
            next_sequence: 0,
            pending,
        }
    }

    /// Claims this launch's place before parsing leaves the window thread.
    pub fn begin(&mut self) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        sequence
    }

    /// Stores the route only while no later launch has begun. A parser that
    /// resolves after a newer launch is a no-op, so the last click wins even
    /// when its route is cheaper to resolve.
    pub fn store_latest(&mut self, sequence: u64, route: explorer::StartupRoute) -> bool {
        if sequence + 1 != self.next_sequence {
            return false;
        }
        self.pending = Some(route);
        true
    }

    pub fn take(&mut self) -> Option<explorer::StartupRoute> {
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

/// Resolves the route Cyron should open on this launch: the Safety page after
/// an administrator-mode restart, otherwise whatever the command line asks for.
/// `Err` means a restart handshake failed and this process should exit.
pub fn initial_startup_route(args: &[String]) -> Result<Option<explorer::StartupRoute>, String> {
    match privileges::wait_for_restart(args.get(1..).unwrap_or_default()) {
        Ok(true) => Ok(Some(explorer::StartupRoute {
            view: "settings".into(),
            path: None,
            subview: Some("safety".into()),
            target_app_id: None,
            action: None,
            note: None,
        })),
        Ok(false) => Ok(explorer::parse_startup_args(args)),
        Err(error) => Err(error.to_string()),
    }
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
