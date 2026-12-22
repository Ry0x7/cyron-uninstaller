use crate::scan::{self, ScanProgress, ScanResult};
use crate::{
    app_history, apps, caches, cleanup, devscan, duplicates, explorer, hardware, history,
    leftover_cleanup, leftover_guard, leftover_helper, leftover_store, leftover_waiting, leftovers, mft, perf, perf_live, process, searchindex, store, uninstall, volumes, AppState,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const SCAN_EVENT: &str = "cyron-scan-progress";

/* --------------------------------------------------------------- validation */

fn validate_job_id(job_id: &str) -> Result<String, String> {
    let trimmed = job_id.trim();
    if trimmed.is_empty() {
        return Err("A scan job id is required.".into());
    }
    if trimmed.len() > 64 {
        return Err("The scan job id is too long.".into());
    }
    if !trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("The scan job id contains unsupported characters.".into());
    }
    Ok(trimmed.to_string())
}

fn validate_existing(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("No path was provided.".into());
    }
    let raw = PathBuf::from(trimmed);
    if !raw.is_absolute() {
        return Err(format!("The path must be absolute: {trimmed}"));
    }
    if !raw.exists() {
        return Err(format!("That path does not exist: {trimmed}"));
    }
    raw.canonicalize()
        .map_err(|error| format!("Windows refused access to {trimmed}: {error}"))
}

fn validate_directory(path: &str) -> Result<PathBuf, String> {
    let canonical = validate_existing(path)?;
    if !canonical.is_dir() {
        return Err(format!("That path is not a folder: {path}"));
    }
    Ok(canonical)
}

/// Keep concurrent jobs addressable by an unambiguous cancellation id. Without
/// this check a repeated id replaces the first job's flag and its eventual
/// cleanup can also remove the newer job from the registry.
fn register_scan(
    registry: &std::sync::Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
    job_id: &str,
    cancel: Arc<AtomicBool>,
    label: &str,
) -> Result<(), String> {
    let mut scans = registry
        .lock()
        .map_err(|_| format!("The {label} scan registry is unavailable."))?;
    if scans.contains_key(job_id) {
        return Err(format!(
            "A {label} scan with this job id is already running."
        ));
    }
    scans.insert(job_id.to_string(), cancel);
    Ok(())
}

/* -------------------------------------------------------------- background */

async fn run_blocking<T, F>(label: &str, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    crate::host::spawn_blocking(work)
        .await
        .map_err(|error| format!("{label} failed: {error}"))
}

/* ---------------------------------------------------------------- commands */

pub(crate) fn get_or_discover_cached_apps(state: &AppState) -> Vec<apps::InstalledApp> {
    if let Ok(cache) = state.cached_apps.lock() {
        if let Some((ts, ref inv)) = *cache {
            if ts.elapsed().as_secs() < 60 {
                return inv.apps.clone();
            }
        }
    }
    let inv = apps::discover_apps();
    if let Ok(mut cache) = state.cached_apps.lock() {
        *cache = Some((std::time::Instant::now(), inv.clone()));
    }
    inv.apps
}

pub async fn list_installed_apps(
    app: crate::host::Host,
    state: &AppState,
) -> Result<apps::AppInventory, String> {
    let inv = run_blocking("Application discovery", apps::discover_apps).await?;
    app_history::sync_inventory(&app, &inv);
    if let Ok(mut cache) = state.cached_apps.lock() {
        *cache = Some((std::time::Instant::now(), inv.clone()));
    }
    Ok(inv)
}

/// Returns the bounded installed/removed lifecycle history. Records are
/// descriptive only; cleanup still needs a fresh scan and a server-held plan.
pub fn list_app_history(app: crate::host::Host) -> Vec<app_history::AppHistoryRecord> {
    app_history::load(&app)
}

pub fn list_volumes() -> Vec<volumes::VolumeInfo> {
    volumes::list_volumes()
}

pub async fn list_removed_apps(
    app: crate::host::Host,
    state: &AppState,
) -> Result<Vec<apps::InstalledApp>, String> {
    let live = run_blocking("Removed application verification", apps::discover_apps).await?;
    if !live.warnings.is_empty() {
        return Err("Application inventory was incomplete. Removed applications cannot be reliably identified; refresh later.".into());
    }
    let mut removed = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Ok(snapshots) = state.app_snapshots.lock() {
        for record in snapshots.values().filter(|app| {
            !app.is_protected && !live.apps.iter().any(|current| current.id == app.id)
        }) {
            if seen.insert(record.id.clone()) {
                removed.push(record.clone());
            }
        }
    }
    for record in app_history::load(&app)
        .into_iter()
        .filter(|record| record.removed_at.is_some())
    {
        if seen.contains(&record.id)
            || live.apps.iter().any(|current| current.id == record.id)
        {
            continue;
        }
        seen.insert(record.id.clone());
        removed.push(apps::InstalledApp {
            id: record.id,
            name: record.name,
            version: record.version,
            publisher: record.publisher,
            install_location: record.install_location,
            install_date: record.install_date,
            uninstall_string: None,
            quiet_uninstall_string: None,
            display_icon: None,
            estimated_size: None,
            hive: "history".into(),
            scope: "unknown".into(),
            architecture: "neutral".into(),
            is_protected: false,
            source: record.source,
            uninstall_support: "missing".into(),
            confidence: "confirmed".into(),
            detection_reason: Some(format!(
                "Persistent lifecycle history ({}); removal is descriptive, not ownership proof.",
                record.removal_method.unwrap_or_else(|| "observed".into())
            )),
            registry_key_name: None,
        });
    }
    removed.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(removed)
}

pub async fn list_caches(
    drive_letters: Option<Vec<String>>,
) -> Result<caches::CacheInventory, String> {
    run_blocking("Cache discovery", move || {
        caches::discover_caches_for_drives(drive_letters)
    })
    .await?
}

pub async fn scan_developer_storage(
    state: &AppState,
    roots: Option<Vec<String>>,
    drive_letters: Option<Vec<String>>,
) -> Result<devscan::DeveloperStorageScan, String> {
    let roots = roots.unwrap_or_default();
    if roots.len() > devscan::MAX_ROOTS {
        return Err(format!(
            "Select at most {} project folders.",
            devscan::MAX_ROOTS
        ));
    }
    let scan = run_blocking("Developer project scan", move || {
        devscan::scan(roots, drive_letters)
    })
    .await??;
    let mut scans = state
        .developer_scans
        .lock()
        .map_err(|_| "The developer scan registry is unavailable.".to_string())?;
    let now = now_secs();
    scans.retain(|_, existing| now.saturating_sub(existing.scanned_at) < 3_600);
    scans.insert(scan.scan_id.clone(), scan.clone());
    Ok(scan)
}

/// Builds a cleanup preview only from artifact ids in a server-held project
/// scan. The frontend never supplies artifact paths or execution commands.
pub async fn preview_developer_cleanup(
    state: &AppState,
    scan_id: String,
    artifact_ids: Vec<String>,
    exclusions: Option<Vec<String>>,
) -> Result<cleanup::CleanupPreview, String> {
    let scan_id = validate_job_id(&scan_id)?;
    let artifact_ids = validate_target_ids(artifact_ids)?;
    let exclusions = cleanup::validate_exclusions(exclusions.unwrap_or_default())?;
    let scan = {
        let scans = state
            .developer_scans
            .lock()
            .map_err(|_| "The developer scan registry is unavailable.".to_string())?;
        let scan = scans
            .get(&scan_id)
            .cloned()
            .ok_or("The project scan expired. Scan again before reviewing artifacts.")?;
        if now_secs().saturating_sub(scan.scanned_at) >= 3_600 {
            return Err("The project scan expired. Scan again before reviewing artifacts.".into());
        }
        scan
    };

    let (plan, preview) = run_blocking("Developer cleanup preview", move || {
        let specs = devscan::selected_specs(&scan, &artifact_ids)?;
        cleanup::plan_specs_with_exclusions(specs, false, exclusions)
    })
    .await??;

    let mut plans = state
        .plans
        .lock()
        .map_err(|_| "The cleanup plan registry is unavailable.".to_string())?;
    let now = now_secs();
    plans.retain(|_, existing| existing.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);
    Ok(preview)
}

/// Re-measures the selected artifacts after execution and reports which
/// quarantine batches still hold recoverable copies. Read-only.
pub async fn verify_developer_cleanup(
    app: crate::host::Host,
    state: &AppState,
    scan_id: String,
    artifact_ids: Vec<String>,
) -> Result<devscan::DeveloperCleanupVerification, String> {
    let scan_id = validate_job_id(&scan_id)?;
    let artifact_ids = validate_target_ids(artifact_ids)?;
    let scan = state
        .developer_scans
        .lock()
        .map_err(|_| "The developer scan registry is unavailable.".to_string())?
        .get(&scan_id)
        .cloned()
        .ok_or("The project scan expired. Scan again to verify the result.")?;
    let ids_for_verify = artifact_ids.clone();
    let mut report = run_blocking("Developer cleanup verification", move || {
        devscan::verify(&scan, &ids_for_verify)
    })
    .await??;
    let root = cleanup_quarantine_root(&app)?;
    report.restorable_run_ids = cleanup::list_quarantine(&root)
        .into_iter()
        .filter(|batch| {
            batch
                .target_ids
                .iter()
                .any(|id| artifact_ids.iter().any(|selected| selected == id))
        })
        .map(|batch| batch.run_id)
        .collect();
    Ok(report)
}

pub async fn prepare_analyzer_action(
    state: &AppState,
    paths: Vec<String>,
    operation: crate::analyzer_actions::AnalyzerAction,
) -> Result<crate::analyzer_actions::AnalyzerActionPreview, String> {
    let actions = state.analyzer_actions.clone();
    run_blocking("Analyzer action review", move || {
        crate::analyzer_actions::prepare_analyzer_action(&actions, paths, operation)
    })
    .await?
}

pub async fn execute_analyzer_action(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
) -> Result<crate::analyzer_actions::AnalyzerActionReport, String> {
    let _write = state.session_writes.begin()?;
    let actions = state.analyzer_actions.clone();
    run_blocking("Analyzer action", move || {
        // The core reports every item; a 150k-item run must not send each one to the webview.
        let last_emit = std::cell::Cell::new(None::<std::time::Instant>);
        crate::analyzer_actions::execute_analyzer_action(&actions, &plan_id, |progress| {
            let due = last_emit.get().map_or(true, |at| {
                at.elapsed() >= std::time::Duration::from_millis(100)
            });
            if due || progress.completed >= progress.total {
                last_emit.set(Some(std::time::Instant::now()));
                let _ = app.emit("cyron-analyzer-action-progress", progress);
            }
        })
    })
    .await?
}

pub fn cancel_analyzer_action(state: &AppState, plan_id: String) -> Result<(), String> {
    crate::analyzer_actions::cancel_analyzer_action(&state.analyzer_actions, &plan_id)
}

pub async fn start_scan(
    app: crate::host::Host,
    state: &AppState,
    job_id: String,
    path: String,
    options: scan::ScanOptions,
) -> Result<ScanResult, String> {
    let _write = state.session_writes.begin()?;
    let job_id = validate_job_id(&job_id)?;
    let root = validate_directory(&path)?;

    let mut options = options;
    options.max_depth = options.max_depth.clamp(1, 64);
    options.exclusions = options
        .exclusions
        .into_iter()
        .map(|entry| entry.trim().to_string())
        .filter(|entry| !entry.is_empty())
        .take(200)
        .collect();
    // Auto uses the MFT only for a whole volume, where reading the table pays
    // for itself. A subfolder scan is faster through the directory walk because
    // the MFT path must parse every record on the volume first.
    let method = match options.method.trim().to_ascii_lowercase().as_str() {
        "mft" => "mft",
        "directory" => "directory",
        _ if root.parent().is_none() => "mft",
        _ => "directory",
    }
    .to_string();
    options.method = method.clone();

    let cancel = Arc::new(AtomicBool::new(false));
    register_scan(&state.scans, &job_id, Arc::clone(&cancel), "filesystem")?;

    let scans = Arc::clone(&state.scans);
    let cleanup_job = job_id.clone();
    let scan_index = state.index_manager.get_or_create(&job_id);
    let task = crate::host::spawn_blocking(move || {
        let emit_target = app.clone();
        let progress = move |payload: ScanProgress| {
            // A closed window only means nobody is listening.
            let _ = emit_target.emit(SCAN_EVENT, payload);
        };
        let started = SystemTime::now();
        let mut note: Option<String> = None;
        let mut result = if method == "directory" {
            scan::scan_directory_with_index(
                &job_id,
                &root,
                &options,
                cancel,
                &progress,
                Some(scan_index),
            )
        } else {
            let mft_attempt = mft::support(&root)
                .and_then(|()| mft::scan(&job_id, &root, &options, Arc::clone(&cancel), &progress));
            match mft_attempt {
                Ok(outcome) => mft_scan_result(&job_id, &root, outcome, &started),
                Err(reason) => {
                    // An explicit MFT request still falls back rather than
                    // failing the scan; the note explains why.
                    note = Some(reason);
                    scan::scan_directory_with_index(
                        &job_id,
                        &root,
                        &options,
                        cancel,
                        &progress,
                        Some(scan_index),
                    )
                }
            }
        };
        result.method_note = note;
        let elapsed = started.elapsed().unwrap_or_default().as_millis() as u64;

        let status = if result.cancelled {
            "cancelled"
        } else if result.file_count == 0 && !result.errors.is_empty() {
            "failed"
        } else {
            "completed"
        };
        history::push_history(
            &app,
            scan_history_entry(&root, &result, status, elapsed.max(result.elapsed_ms)),
        );
        result
    });

    let outcome = task.await;
    if let Ok(mut scans) = scans.lock() {
        scans.remove(&cleanup_job);
    }
    outcome.map_err(|error| format!("The scan task stopped unexpectedly: {error}"))
}

pub fn cancel_scan(state: &AppState, job_id: String) {
    let Ok(scans) = state.scans.lock() else {
        return;
    };
    if let Some(flag) = scans.get(job_id.trim()) {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub async fn start_duplicate_scan(
    app: crate::host::Host,
    state: &AppState,
    job_id: String,
    path: String,
    options: duplicates::DuplicateOptions,
) -> Result<duplicates::DuplicateReport, String> {
    let _write = state.session_writes.begin()?;
    let job_id = validate_job_id(&job_id)?;
    let root = validate_directory(&path)?;

    let mut options = options;
    options.exclusions = options
        .exclusions
        .into_iter()
        .map(|entry| entry.trim().to_string())
        .filter(|entry| !entry.is_empty())
        .take(200)
        .collect();

    let cancel = Arc::new(AtomicBool::new(false));
    register_scan(
        &state.duplicate_scans,
        &job_id,
        Arc::clone(&cancel),
        "duplicate",
    )?;

    let scans = Arc::clone(&state.duplicate_scans);
    let cleanup_job = job_id.clone();
    let task = crate::host::spawn_blocking(move || {
        let emit_target = app.clone();
        let progress = move |payload: duplicates::DuplicateProgress| {
            let _ = emit_target.emit(duplicates::DUPLICATE_EVENT, payload);
        };
        duplicates::find_duplicates(&job_id, &root, &options, cancel, &progress)
    });

    let outcome = task.await;
    if let Ok(mut scans) = scans.lock() {
        scans.remove(&cleanup_job);
    }
    outcome.map_err(|error| format!("The duplicate scan task stopped unexpectedly: {error}"))
}

pub fn cancel_duplicate_scan(state: &AppState, job_id: String) {
    let Ok(scans) = state.duplicate_scans.lock() else {
        return;
    };
    if let Some(flag) = scans.get(job_id.trim()) {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub async fn measure_path(path: String) -> Result<scan::Measured, String> {
    let root = validate_directory(&path)?;
    run_blocking("Folder measurement", move || scan::measure_path(&root)).await
}

pub fn reveal_path(path: String) -> Result<(), String> {
    let target = validate_existing(&path)?;
    // Resolve Explorer under %SystemRoot% instead of searching the application
    // directory and PATH, so a planted explorer.exe is never launched.
    let mut command = perf::windows_command("explorer.exe")?;
    if target.is_dir() {
        command.arg(&target);
    } else {
        command.arg(format!("/select,{}", target.display()));
    }
    command
        .spawn()
        .map_err(|error| format!("Could not open Explorer: {error}"))?;
    Ok(())
}

pub fn get_history(app: crate::host::Host) -> Vec<history::HistoryEntry> {
    history::load_history(&app)
}

pub fn clear_history(state: &AppState, app: crate::host::Host) -> Result<(), String> {
    let _write = state.session_writes.begin()?;
    history::clear(&app)
}

/* ------------------------------------------------------------------ cleanup */

const READ_ONLY_MESSAGE: &str =
    "Read-only mode is on. Enable cleaning in Settings before Cyron can move any file.";
const MAX_CLEANUP_TARGETS: usize = 64;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn app_data_dir(app: &crate::host::Host) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|error| format!("Cyron cannot locate its application data folder: {error}"))
}

fn cleanup_quarantine_root(app: &crate::host::Host) -> Result<PathBuf, String> {
    let root = app_data_dir(app)?.join("quarantine");
    std::fs::create_dir_all(&root)
        .map_err(|error| format!("Cyron cannot prepare its quarantine folder: {error}"))?;
    Ok(root)
}

/// Catalog ids are the only thing the frontend may name. Anything that is not
/// a short identifier is rejected before it can reach the planner.
fn validate_target_ids(target_ids: Vec<String>) -> Result<Vec<String>, String> {
    let mut result: Vec<String> = Vec::new();
    for raw in target_ids {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("A cleanup location id is empty.".into());
        }
        if trimmed.len() > 64 {
            return Err(format!("A cleanup location id is too long: {trimmed}"));
        }
        if !trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        {
            return Err(format!(
                "A cleanup location id contains unsupported characters: {trimmed}"
            ));
        }
        if !result.iter().any(|existing| existing == trimmed) {
            result.push(trimmed.to_string());
        }
    }
    if result.is_empty() {
        return Err("Select at least one cleanup location first.".into());
    }
    if result.len() > MAX_CLEANUP_TARGETS {
        return Err(format!(
            "Select at most {MAX_CLEANUP_TARGETS} cleanup locations at once."
        ));
    }
    Ok(result)
}

fn validate_cleanup_record_id(value: &str) -> Result<String, String> {
    validate_job_id(value).map_err(|_| "That cleanup record id is not recognized.".to_string())
}

fn ensure_cleanup_enabled(read_only: bool) -> Result<(), String> {
    if read_only {
        return Err(READ_ONLY_MESSAGE.into());
    }
    Ok(())
}

/// Plans are single use: taking one removes it, so a stale confirmation cannot
/// be replayed against files that changed in between.
fn take_plan(
    plans: &std::sync::Mutex<HashMap<String, cleanup::CleanupPlan>>,
    plan_id: &str,
    now: u64,
) -> Result<cleanup::CleanupPlan, String> {
    let mut plans = plans
        .lock()
        .map_err(|_| "The cleanup plan registry is unavailable.".to_string())?;
    plans.retain(|_, plan| plan.expires_at > now);
    plans.remove(plan_id).ok_or_else(|| {
        "That cleanup preview expired or was already used. Preview the selection again.".to_string()
    })
}

fn check_plan_selection(plan: &cleanup::CleanupPlan, target_ids: &[String]) -> Result<(), String> {
    let mut planned: Vec<&str> = plan.specs.iter().map(|spec| spec.id.as_str()).collect();
    planned.sort_unstable();
    let mut requested: Vec<&str> = target_ids.iter().map(String::as_str).collect();
    requested.sort_unstable();
    if planned != requested {
        return Err(
            "The selection changed after the preview. Preview the selection again.".to_string(),
        );
    }
    Ok(())
}

fn cleanup_run_id(at: u64, nanos: u32) -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("cleanup-{at}-{nanos}-{sequence}")
}

fn cleanup_status(report: &cleanup::CleanupReport) -> &'static str {
    // A stop or a failure is only "partial" when some files already moved.
    // Reporting those runs as fully completed would hide the per-item failures.
    if report.cancelled {
        if report.quarantined > 0 {
            "partial"
        } else {
            "cancelled"
        }
    } else if report.quarantined == 0 && report.failed > 0 {
        "failed"
    } else if report.failed > 0 {
        "partial"
    } else {
        "completed"
    }
}

pub(crate) fn cleanup_log_entry(report: &cleanup::CleanupReport, at: u64) -> cleanup::CleanupLogEntry {
    let targets: Vec<String> = report
        .items
        .iter()
        .map(|item| item.target_id.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let some = |count: u64, what: &str| if count == 0 { String::new() } else { format!(" · {count} {what}") };
    cleanup::CleanupLogEntry {
        id: format!("cleanup-{}-{at}", report.run_id),
        at,
        title: format!(
            "Cleanup · {} location{}",
            targets.len(),
            if targets.len() == 1 { "" } else { "s" }
        ),
        targets,
        bytes: report.bytes,
        files: report.files,
        quarantined: report.quarantined,
        skipped: report.skipped,
        failed: report.failed,
        status: cleanup_status(report).into(),
        detail: format!(
            "{} moved to Recently removed{}{} · {}{}",
            report.quarantined,
            some(report.skipped, "skipped"),
            some(report.failed, "failed"),
            human_bytes(report.bytes),
            if report.cancelled {
                " · cancelled"
            } else {
                ""
            }
        ),
    }
}

pub(crate) fn failed_cleanup_log(
    run_id: &str,
    targets: Vec<String>,
    message: &str,
    at: u64,
) -> cleanup::CleanupLogEntry {
    cleanup::CleanupLogEntry {
        id: format!("cleanup-{run_id}-{at}"),
        at,
        title: format!(
            "Cleanup did not run · {} location{}",
            targets.len(),
            if targets.len() == 1 { "" } else { "s" }
        ),
        targets,
        bytes: 0,
        files: 0,
        quarantined: 0,
        skipped: 0,
        failed: 0,
        status: "failed".into(),
        detail: message.to_string(),
    }
}

fn cleanup_history_entry(log: &cleanup::CleanupLogEntry) -> history::HistoryEntry {
    history::HistoryEntry {
        id: log.id.clone(),
        kind: "cleanup".into(),
        title: log.title.clone(),
        detail: log.detail.clone(),
        at: log.at,
        bytes: log.bytes,
        items: log.files,
        status: match log.status.as_str() {
            "cancelled" => "cancelled",
            "failed" => "failed",
            "partial" => "partial",
            _ => "completed",
        }
        .into(),
    }
}

pub fn get_cleanup_mode(state: &AppState) -> bool {
    state.read_only.load(Ordering::Relaxed)
}

pub fn get_administrator_mode() -> bool {
    crate::mft::is_elevated()
}

/// `owner_hwnd` is the native window UAC should parent its prompt to. On
/// success the current process exits so the relaunched copy can take over.
pub fn restart_with_administrator_mode(
    owner_hwnd: isize,
    state: &AppState,
    elevated: bool,
) -> Result<bool, String> {
    if elevated == crate::mft::is_elevated() {
        return Ok(false);
    }
    let restarting = state.session_writes.restart()?;
    if state.performance_trace.lock().map_err(|_| "Performance trace state is unavailable.")?.is_some() {
        return Err("Stop the performance trace before restarting Cyron.".into());
    }
    let Some(lock) = crate::privileges::launch(elevated, owner_hwnd as _)
        .map_err(|error| format!("Cyron could not restart: {error}"))? else {
            return Ok(false);
        };
    // Keep the restart lock and mutation guard alive until the window thread exits.
    std::mem::forget(lock);
    std::mem::forget(restarting);
    std::process::exit(0)
}

pub fn check_for_updates() -> Result<crate::updates::Answer, String> {
    crate::updates::check(env!("CARGO_PKG_VERSION"))
}

/// `percent` rises to 100 while the setup downloads.
pub fn download_update(
    app: &crate::host::Host,
    update: &crate::updates::Update,
    percent: &AtomicU64,
) -> Result<crate::updates::Ready, String> {
    crate::updates::download(update, &app_data_dir(app)?.join("update"), percent)
}

/// On success the program ends here, and the new version opens in its place.
pub fn install_update(state: &AppState, ready: &crate::updates::Ready) -> Result<std::convert::Infallible, String> {
    // Held until the program ends, so nothing starts that this would cut off.
    let _closing = state.session_writes.restart()?;
    if state.performance_trace.lock().map_err(|_| "Performance trace state is unavailable.")?.is_some() {
        return Err("Stop the performance trace before updating Cyron.".into());
    }
    crate::updates::start(ready)?;
    std::process::exit(0)
}

pub fn set_cleanup_mode(state: &AppState, read_only: bool) -> bool {
    state.read_only.store(read_only, Ordering::Relaxed);
    read_only
}

pub async fn preview_cleanup(
    state: &AppState,
    target_ids: Vec<String>,
    exclusions: Option<Vec<String>>,
) -> Result<cleanup::CleanupPreview, String> {
    let target_ids = validate_target_ids(target_ids)?;
    // Exclusions are validated here, never trusted as opaque prefixes.
    let exclusions = cleanup::validate_exclusions(exclusions.unwrap_or_default())?;
    // Previewing is a dry run: it reads sizes and paths only, so it stays
    // available in read-only mode. Execution enforces the switch separately.

    let (plan, preview) = crate::host::spawn_blocking(move || {
        cleanup::plan_catalog_with_exclusions(&target_ids, false, exclusions)
    })
    .await
    .map_err(|error| format!("The cleanup preview stopped unexpectedly: {error}"))??;

    let mut plans = state
        .plans
        .lock()
        .map_err(|_| "The cleanup plan registry is unavailable.".to_string())?;
    let now = now_secs();
    plans.retain(|_, existing| existing.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);
    Ok(preview)
}

pub async fn preview_remnant_cleanup(
    state: &AppState,
    app_id: String,
    plan_id: String,
    candidate_ids: Vec<String>,
    exclusions: Vec<String>,
    drive_letters: Vec<String>,
) -> Result<cleanup::CleanupPreview, String> {
    let selected = validate_target_ids(candidate_ids)?;
    let exclusions = cleanup::validate_exclusions(exclusions)?;
    let plan = state
        .leftover_plans
        .lock()
        .map_err(|_| "Leftover plan registry unavailable.")?
        .remove(&plan_id)
        .ok_or("Residual review expired or was already used. Scan again.")?;
    if plan.app_id != app_id || plan.expires_at <= now_secs() {
        return Err("Residual review expired or changed application. Scan again.".into());
    }
    let read_only = state.read_only.load(Ordering::Relaxed);
    let source_app_id = plan.app_id.clone();
    let (mut cleanup_plan, preview) = run_blocking("Remnant quarantine preview", move || {
        verify_removed_app(&app_id, &apps::discover_apps())?;
        let specs =
            remnant_cleanup_specs(&plan, &selected, &drive_letters, &volumes::list_volumes())?;
        cleanup::plan_specs_with_exclusions(specs, read_only, exclusions)
    })
    .await??;
    cleanup_plan.source_app_id = Some(source_app_id);
    state
        .plans
        .lock()
        .map_err(|_| "Cleanup plan registry unavailable.")?
        .insert(cleanup_plan.plan_id.clone(), cleanup_plan);
    Ok(preview)
}

fn verify_removed_app(app_id: &str, inventory: &apps::AppInventory) -> Result<(), String> {
    if !inventory.warnings.is_empty() || inventory.apps.iter().any(|app| app.id == app_id) {
        return Err("The application may be installed again or inventory is incomplete. Remnant cleanup was refused; refresh and review again.".into());
    }
    Ok(())
}

fn remnant_cleanup_specs(
    plan: &leftovers::StoredLeftoverPlan,
    selected: &[String],
    drive_letters: &[String],
    local_volumes: &[volumes::VolumeInfo],
) -> Result<Vec<cleanup::CleanupSpec>, String> {
    if drive_letters.is_empty()
        || drive_letters.iter().any(|letter| {
            letter.len() != 1
                || !letter.bytes().all(|byte| byte.is_ascii_alphabetic())
                || !local_volumes.iter().any(|volume| {
                    matches!(volume.kind.as_str(), "fixed" | "removable")
                        && volume
                            .mount
                            .to_ascii_uppercase()
                            .starts_with(&letter.to_ascii_uppercase())
                })
        })
    {
        return Err("Select mounted local drives before reviewing remnants.".into());
    }
    selected.iter().map(|id| {
        let candidate = plan.candidates.iter().find(|candidate| candidate.id == *id)
            .ok_or("A selected remnant is outside the server-held review.")?;
        if candidate.risk == "protected" || !matches!(candidate.kind.as_str(), "file" | "directory") {
            return Err("Cleaner only quarantines unprotected filesystem remnants. Registry review stays in Uninstaller.".into());
        }
        let path = PathBuf::from(&candidate.path);
        leftovers::guard_leftover_path(&path)?;
        let display = scan::display_path(&candidate.path);
        let drive = display.chars().next().ok_or("Residual path has no local drive.")?.to_ascii_uppercase().to_string();
        if !display.as_bytes().get(1).is_some_and(|byte| *byte == b':') || !drive_letters.iter().any(|letter| letter.eq_ignore_ascii_case(&drive)) {
            return Err("A selected remnant is outside the selected local drives.".into());
        }
        Ok(cleanup::CleanupSpec {
            id: candidate.id.clone(), tool: plan.app_name.clone(), label: "Reviewed application remnant".into(),
            risk: "caution".into(), category: "windows".into(), note: candidate.reason.clone(),
            impact: "Residual data can include application settings. Only reviewed files move to quarantine; existing restore destinations are never overwritten.".into(), path,
        })
    }).collect()
}

pub async fn start_cleanup(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    target_ids: Vec<String>,
) -> Result<cleanup::CleanupReport, String> {
    let _write = state.session_writes.begin()?;
    let plan_id = validate_job_id(&plan_id)?;
    let target_ids = validate_target_ids(target_ids)?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;

    let plan = take_plan(&state.plans, &plan_id, now_secs())?;
    check_plan_selection(&plan, &target_ids)?;
    if let Some(app_id) = plan.source_app_id.clone() {
        let inventory =
            run_blocking("Removed application revalidation", apps::discover_apps).await?;
        verify_removed_app(&app_id, &inventory)?;
    }

    let quarantine_root = cleanup_quarantine_root(&app)?;
    let data_dir = app_data_dir(&app)?;
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let run_id = cleanup_run_id(since_epoch.as_secs(), since_epoch.subsec_nanos());

    let cancel = Arc::new(AtomicBool::new(false));
    register_scan(&state.cleanup_jobs, &run_id, Arc::clone(&cancel), "cleanup")?;

    let jobs = Arc::clone(&state.cleanup_jobs);
    let registered_run = run_id.clone();
    let app_for_task = app.clone();
    let plan_for_task = plan;
    let task = crate::host::spawn_blocking(move || {
        let emitter = app_for_task.clone();
        let progress = move |payload: cleanup::CleanupProgress| {
            let _ = emitter.emit(cleanup::CLEANUP_EVENT, payload);
        };
        let report = cleanup::execute_plan(&plan_for_task, &quarantine_root, &cancel, &progress);
        let at = now_secs();
        let log = match &report {
            Ok(report) => cleanup_log_entry(report, at),
            Err(error) => failed_cleanup_log(
                &run_id,
                plan_for_task
                    .specs
                    .iter()
                    .map(|spec| spec.id.clone())
                    .collect(),
                error,
                at,
            ),
        };
        // A cancelled or partly failed run is still a real operation; record it.
        let _ = cleanup::append_log(&data_dir, &log);
        history::push_history(&app_for_task, cleanup_history_entry(&log));
        report
    });

    let outcome = task.await;
    if let Ok(mut jobs) = jobs.lock() {
        jobs.remove(&registered_run);
    }
    outcome.map_err(|error| format!("The cleanup task stopped unexpectedly: {error}"))?
}

pub fn list_quarantine(app: crate::host::Host) -> Vec<cleanup::QuarantineBatch> {
    let mut batches = cleanup_quarantine_root(&app)
        .map(|root| cleanup::list_quarantine(&root))
        .unwrap_or_default();
    if let Some(root) = leftover_store::protected_root() {
        let elevated = crate::mft::is_elevated();
        batches.extend(cleanup::list_quarantine(&root).into_iter().map(|batch| {
            cleanup::QuarantineBatch { needs_admin: !elevated, ..batch }
        }));
        batches.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    }
    batches
}

/// Batches that needed administrator rights live in the protected store, and
/// so do the steps on them.
fn is_protected_batch(run_id: &str) -> bool {
    leftover_store::protected_root().is_some_and(|root| {
        leftover_store::UndoRecord::exists(&root.join(run_id))
    })
}

pub async fn restore_quarantine(
    state: &AppState,
    app: crate::host::Host,
    run_id: String,
) -> Result<cleanup::RestoreReport, String> {
    let _write = state.session_writes.begin()?;
    let run_id = validate_cleanup_record_id(&run_id)?;
    let root = cleanup_quarantine_root(&app)?;
    let data_dir = app_data_dir(&app)?;
    let helper_dir = data_dir.clone();
    let report = run_blocking("Quarantine restore", move || {
        if is_protected_batch(&run_id) {
            leftover_helper::put_back(&run_id, &helper_dir).map_err(String::from)
        } else {
            cleanup::restore_batch(&root, &run_id)
        }
    })
    .await??;
    let at = now_secs();
    let log = cleanup::CleanupLogEntry {
        id: format!("restore-{}-{at}", report.run_id),
        at,
        title: "Put files back".into(),
        targets: Vec::new(),
        bytes: 0,
        files: report.restored,
        quarantined: 0,
        skipped: report.skipped,
        failed: report.failed,
        status: if report.failed == 0 {
            "completed"
        } else {
            "failed"
        }
        .into(),
        detail: format!(
            "{} restored · {} skipped · {} failed",
            report.restored, report.skipped, report.failed
        ),
    };
    let _ = cleanup::append_log(&data_dir, &log);
    Ok(report)
}

pub async fn purge_quarantine(
    state: &AppState,
    app: crate::host::Host,
    run_id: String,
) -> Result<cleanup::PurgeReport, String> {
    let _write = state.session_writes.begin()?;
    let run_id = validate_cleanup_record_id(&run_id)?;
    let root = cleanup_quarantine_root(&app)?;
    let data_dir = app_data_dir(&app)?;
    let helper_dir = data_dir.clone();
    let report = run_blocking("Quarantine purge", move || {
        if is_protected_batch(&run_id) {
            leftover_helper::purge(&run_id, &helper_dir).map_err(String::from)
        } else {
            cleanup::purge_batch(&root, &run_id)
        }
    })
    .await??;
    let at = now_secs();
    let log = cleanup::CleanupLogEntry {
        id: format!("purge-{}-{at}", report.run_id),
        at,
        title: "Deleted removed files for good".into(),
        targets: Vec::new(),
        bytes: report.freed_bytes,
        files: report.removed_files,
        quarantined: 0,
        skipped: 0,
        failed: 0,
        status: "completed".into(),
        detail: format!(
            "{} {} permanently removed · {} freed",
            report.removed_files,
            if report.removed_files == 1 { "file" } else { "files" },
            human_bytes(report.freed_bytes)
        ),
    };
    let _ = cleanup::append_log(&data_dir, &log);
    Ok(report)
}

pub fn get_cleanup_log(app: crate::host::Host) -> Vec<cleanup::CleanupLogEntry> {
    app_data_dir(&app)
        .map(|dir| cleanup::load_log(&dir))
        .unwrap_or_default()
}

/* ----------------------------------------------------------------- phase 4 */

pub async fn discover_app_processes(
    state: &AppState,
    app_id: String,
) -> Result<Vec<process::AppProcess>, String> {
    let app_id_trimmed = app_id.trim().to_string();
    let inventory = run_blocking(
        "Application lookup for process discovery",
        apps::discover_apps,
    )
    .await?;
    let app = inventory
        .apps
        .iter()
        .find(|a| a.id == app_id_trimmed)
        .cloned()
        .or_else(|| {
            state
                .app_snapshots
                .lock()
                .ok()?
                .get(&app_id_trimmed)
                .cloned()
        });

    if let Some(ref a) = app {
        if let Ok(mut snapshots) = state.app_snapshots.lock() {
            snapshots.insert(a.id.clone(), a.clone());
        }
    }

    let candidate_roots = if let Some(ref a) = app {
        process::extract_candidate_roots(
            a.install_location.as_deref(),
            a.uninstall_string.as_deref(),
            a.display_icon.as_deref(),
        )
    } else {
        Vec::new()
    };

    let (snapshot, procs) = run_blocking("Process discovery", move || {
        process::discover_app_processes_with_candidates(&app_id_trimmed, &candidate_roots)
    })
    .await?;

    let mut snapshots = state
        .process_snapshots
        .lock()
        .map_err(|_| "Process snapshot registry is unavailable.".to_string())?;
    snapshots.insert(snapshot.app_id.clone(), snapshot);

    Ok(procs)
}

pub async fn terminate_app_processes(
    state: &AppState,
    app_id: String,
    pids: Vec<u32>,
    force: bool,
) -> Result<Vec<process::ProcessTerminateResult>, String> {
    let _write = state.session_writes.begin()?;
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    if pids.len() > 64 {
        return Err("Cannot terminate more than 64 processes at once.".into());
    }

    let snapshot = if app_id.starts_with("hunter-") {
        let snapshots = state
            .hunter_snapshots
            .lock()
            .map_err(|_| "Hunter process snapshot registry is unavailable.".to_string())?;
        snapshots.get(&app_id).cloned().ok_or_else(|| {
            "Target snapshot expired or process identity changed. Target again.".to_string()
        })?
    } else {
        let snapshots = state
            .process_snapshots
            .lock()
            .map_err(|_| "Process snapshot registry is unavailable.".to_string())?;
        snapshots.get(&app_id).cloned().ok_or_else(|| {
            "No verified process snapshot found for this application. Please refresh processes."
                .to_string()
        })?
    };

    run_blocking("Process termination", move || {
        process::terminate_processes_verified(&app_id, &snapshot, &pids, force)
    })
    .await
}

pub fn parse_uninstall_command(raw_command: String) -> uninstall::ParsedUninstallCommand {
    uninstall::parse_uninstall_command(&raw_command)
}

pub async fn prepare_uninstall(
    state: &AppState,
    app_id: String,
    quiet: bool,
) -> Result<uninstall::UninstallPlan, String> {
    let app_id_trimmed = app_id.trim().to_string();
    if app_id_trimmed.is_empty() {
        return Err("Application ID is required.".into());
    }

    let inventory = run_blocking("Application lookup", apps::discover_apps).await?;
    let app = inventory
        .apps
        .iter()
        .find(|a| a.id == app_id_trimmed)
        .cloned()
        .ok_or_else(|| "Application is not registered in uninstall inventory.".to_string())?;

    if let Ok(mut snapshots) = state.app_snapshots.lock() {
        snapshots.insert(app.id.clone(), app.clone());
    }

    let plan = uninstall::create_uninstall_plan(&app, quiet)?;
    let public_plan = uninstall::to_public_plan(&plan);

    let mut plans = state
        .uninstall_plans
        .lock()
        .map_err(|_| "Uninstall plan registry is unavailable.".to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, p| p.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);

    Ok(public_plan)
}

pub async fn execute_uninstall(
    app: crate::host::Host,
    state: &AppState,
    app_id: String,
    plan_id: String,
    timeout_secs: Option<u64>,
) -> Result<uninstall::UninstallExecutionResult, String> {
    let _write = state.session_writes.begin()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Consume single-use plan from backend registry
    let plan = {
        let mut plans = state
            .uninstall_plans
            .lock()
            .map_err(|_| "Uninstall plan registry is unavailable.".to_string())?;
        plans.remove(&plan_id).ok_or_else(|| {
            "Uninstall plan expired or not found. Please review and confirm again.".to_string()
        })?
    };

    if now > plan.expires_at {
        return Err("Uninstall plan has expired. Please review and confirm again.".into());
    }

    if plan.app_id != app_id {
        return Err("Uninstall plan application ID mismatch.".into());
    }

    // Re-verify against live system inventory to detect uninstaller tampering or uninstalled state
    let inventory = run_blocking("Live application verification", apps::discover_apps).await?;
    let live_app = inventory
        .apps
        .iter()
        .find(|a| a.id == app_id)
        .cloned()
        .ok_or_else(|| "Application is no longer registered in uninstall inventory.".to_string())?;

    if let Ok(mut snapshots) = state.app_snapshots.lock() {
        snapshots.insert(live_app.id.clone(), live_app.clone());
    }

    if !live_uninstaller_matches(&live_app, &plan.raw_command) {
        return Err("The registered uninstaller command or protection changed after confirmation. Execution aborted.".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let timeout = timeout_secs.unwrap_or(600);
    let plan_command = plan.command;
    let plan_app_id = plan.app_id;

    let outcome = run_blocking("Standard uninstall", move || {
        let mut result =
            uninstall::execute_uninstaller(&plan_app_id, &plan_command, &cancel, timeout)?;
        let app_id = result.app_id.clone();
        let inventory = settle_and_reconcile(&app_id, &mut result);
        Ok::<_, String>((result, inventory))
    })
    .await?;
    let (result, inventory) = outcome?;
    app_history::sync_inventory(&app, &inventory);
    if result.status == "completed" {
        app_history::record_removal(&app, &result.app_id, "vendor-uninstaller");
    }
    *state
        .cached_apps
        .lock()
        .map_err(|_| "Application cache unavailable.")? = None;
    Ok(result)
}

pub async fn prepare_store_uninstall(
    state: &AppState,
    app_id: String,
) -> Result<store::StoreUninstallPlan, String> {
    let app_id = app_id.trim().to_string();
    if app_id.is_empty() {
        return Err("Application ID is required.".into());
    }
    let inventory = run_blocking("Store application lookup", apps::discover_apps).await?;
    let app = inventory
        .apps
        .iter()
        .find(|candidate| candidate.id == app_id)
        .cloned()
        .ok_or_else(|| "Application is not present in the current inventory.".to_string())?;
    if app.source != "store" {
        return Err("This application is not a Microsoft Store / MSIX package.".into());
    }
    if app.is_protected {
        return Err("Windows system packages are protected and cannot be removed by Cyron.".into());
    }
    let family = app
        .id
        .strip_prefix("store|")
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "Store package identity is missing.".to_string())?;
    let package = store::package_for_family(family)?.ok_or_else(|| {
        "Windows no longer reports this package for the current user. Refresh the inventory.".to_string()
    })?;
    if package.is_framework || package.is_resource || package.is_bundle || package.is_system {
        return Err("This package is a Windows dependency or system component and cannot be removed.".into());
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let nonce = leftovers::generate_crypto_nonce(6);
    let plan = store::StoredStoreUninstallPlan {
        plan_id: format!("store-{now}-{}-{nonce}", std::process::id()),
        app_id: app.id.clone(),
        app_name: app.name.clone(),
        package_full_name: package.full_name.clone(),
        package_family_name: package.family_name.clone(),
        publisher: package.publisher.clone(),
        publisher_id: package.publisher_id.clone(),
        install_location: package.install_location.clone(),
        expires_at: now + 600,
    };
    let public = plan.to_public();
    let mut plans = state
        .store_uninstall_plans
        .lock()
        .map_err(|_| "Store uninstall plan registry is unavailable.".to_string())?;
    plans.retain(|_, stored| stored.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);
    Ok(public)
}

pub async fn execute_store_uninstall(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
) -> Result<store::StoreUninstallResult, String> {
    let _write = state.session_writes.begin()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let plan = {
        let mut plans = state
            .store_uninstall_plans
            .lock()
            .map_err(|_| "Store uninstall plan registry is unavailable.".to_string())?;
        plans.remove(&plan_id).ok_or_else(|| {
            "Store removal plan expired or not found. Review the package again.".to_string()
        })?
    };
    if now > plan.expires_at {
        return Err("Store removal plan expired. Review the package again.".into());
    }

    let live = store::package_for_family(&plan.package_family_name)?;
    let Some(live) = live else {
        app_history::record_removal(&app, &plan.app_id, "store-native");
        return Ok(store::StoreUninstallResult {
            app_id: plan.app_id,
            status: "completed".into(),
            package_full_name: plan.package_full_name,
            message: "Windows no longer reports this package for the current user; removal is verified.".into(),
            elapsed_ms: 0,
        });
    };
    if !live.full_name.eq_ignore_ascii_case(&plan.package_full_name)
        || live.family_name != plan.package_family_name
        || live.publisher_id != plan.publisher_id
    {
        return Err("The Store package identity changed after confirmation. Review the package again.".into());
    }
    if live.is_framework || live.is_resource || live.is_bundle || live.is_system {
        return Err("The package is now a Windows dependency or system component; removal was refused.".into());
    }

    let started = std::time::Instant::now();
    let full_name = plan.package_full_name.clone();
    let outcome = run_blocking("Store package removal", move || store::remove_package(&full_name)).await?;
    let mut last_inventory: Option<apps::AppInventory> = None;
    let absent = uninstall::verify_after_exit(
        || {
            let inventory = apps::discover_apps();
            let present = inventory.apps.iter().any(|candidate| candidate.id == plan.app_id);
            last_inventory = Some(inventory);
            present
        },
        6,
    );
    if let Some(inventory) = last_inventory.as_ref() {
        app_history::sync_inventory(&app, inventory);
    }
    if absent {
        app_history::record_removal(&app, &plan.app_id, "store-native");
    }

    let status = if absent {
        "completed"
    } else if outcome.permission_denied {
        "permission_denied"
    } else if outcome.success {
        "remaining"
    } else {
        "failed"
    };
    let message = if absent {
        "Windows removed the package for the current user. Removal is verified in the live package inventory.".to_string()
    } else if outcome.permission_denied {
        outcome.error.unwrap_or_else(|| "Windows denied permission to remove this package.".into())
    } else if outcome.success {
        "Windows reported success, but the package is still registered. Refresh after any package operations finish.".to_string()
    } else {
        outcome.error.unwrap_or_else(|| "Windows did not remove the package.".into())
    };
    Ok(store::StoreUninstallResult {
        app_id: plan.app_id,
        status: status.into(),
        package_full_name: plan.package_full_name,
        message,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn reconcile_uninstall_result(
    result: &mut uninstall::UninstallExecutionResult,
    inventory: &apps::AppInventory,
) {
    // User cancellation is a final outcome, not an exit-code question.
    if result.status == "cancelled" {
        return;
    }
    // The program's own entry in Windows' list settles it. Only when that
    // can't be read does the whole inventory decide, and then an incomplete
    // one is not evidence of absence: a failed read must never become a
    // removal claim.
    let still_registered = apps::registration_present(&result.app_id).unwrap_or_else(|| {
        !inventory.warnings.is_empty()
            || inventory.apps.iter().any(|app| app.id == result.app_id)
    });
    let (status, message) = uninstall::reconcile_status(
        result.exit_code,
        still_registered,
        result.restart_required,
    );
    result.status = status;
    result.message = message;
}

/// Gives a vendor uninstaller a short window to finish its own background
/// registration work, then reconciles against the last complete inventory read.
fn settle_and_reconcile(
    app_id: &str,
    result: &mut uninstall::UninstallExecutionResult,
) -> apps::AppInventory {
    let mut last_inventory: Option<apps::AppInventory> = None;
    uninstall::verify_after_exit(
        || {
            let inventory = apps::discover_apps();
            let present = inventory.apps.iter().any(|app| app.id == app_id);
            last_inventory = Some(inventory);
            present
        },
        4,
    );
    let inventory = last_inventory.unwrap_or_else(apps::discover_apps);
    reconcile_uninstall_result(result, &inventory);
    inventory
}

fn live_uninstaller_matches(app: &apps::InstalledApp, approved: &str) -> bool {
    !app.is_protected
        && app.source != "store"
        && !approved.is_empty()
        && [
            app.uninstall_string.as_deref(),
            app.quiet_uninstall_string.as_deref(),
        ]
        .contains(&Some(approved))
}

pub async fn snapshot_app_identity(
    state: &AppState,
    app_id: String,
) -> Result<apps::InstalledApp, String> {
    let app_id_trimmed = app_id.trim().to_string();
    if app_id_trimmed.starts_with("hunter-") {
        let snapshots = state
            .hunter_app_snapshots
            .lock()
            .map_err(|_| "Hunter application snapshot registry is unavailable.".to_string())?;
        return snapshots.get(&app_id_trimmed).cloned().ok_or_else(|| {
            format!("Target '{app_id_trimmed}' expired or not found. Target again.")
        });
    }

    let inventory = run_blocking("Application lookup for snapshot", apps::discover_apps).await?;
    let app = inventory
        .apps
        .iter()
        .find(|a| a.id == app_id_trimmed)
        .cloned()
        .or_else(|| {
            state
                .app_snapshots
                .lock()
                .ok()?
                .get(&app_id_trimmed)
                .cloned()
        })
        .ok_or_else(|| {
            "Application not found in uninstall inventory or cached snapshots.".to_string()
        })?;

    let mut snapshots = state
        .app_snapshots
        .lock()
        .map_err(|_| "Application snapshot registry is unavailable.".to_string())?;
    snapshots.insert(app.id.clone(), app.clone());
    Ok(app)
}

pub async fn scan_app_leftovers(
    app: crate::host::Host,
    state: &AppState,
    app_id: String,
) -> Result<leftovers::LeftoverScanReport, String> {
    let app_id_trimmed = app_id.trim().to_string();
    let inventory =
        run_blocking("Application lookup for leftover scan", apps::discover_apps).await?;
    let live_app = inventory
        .apps
        .iter()
        .find(|candidate| candidate.id == app_id_trimmed)
        .cloned();
    let snapshot = state
        .app_snapshots
        .lock()
        .ok()
        .and_then(|snapshots| snapshots.get(&app_id_trimmed).cloned());
    let history = app_history::load(&app)
        .into_iter()
        .find(|record| record.id == app_id_trimmed && record.removed_at.is_some());
    let (name, publisher, install_location, uninstall_string, display_icon, app_hive) =
        if let Some(live) = live_app {
            (
                live.name,
                live.publisher,
                live.install_location,
                live.uninstall_string,
                live.display_icon,
                live.hive,
            )
        } else if let Some(snapshot) = snapshot {
            (
                snapshot.name,
                snapshot.publisher,
                snapshot.install_location,
                snapshot.uninstall_string,
                snapshot.display_icon,
                snapshot.hive,
            )
        } else if let Some(record) = history {
            (
                record.name,
                record.publisher,
                record.install_location,
                None,
                None,
                String::new(),
            )
        } else {
            return Err("Application not found in live inventory, cached snapshots, or persistent removal history.".into());
        };

    let (plan, report) = run_blocking("Leftover scan", move || {
        leftovers::scan_app_leftovers_expanded(
            &app_id_trimmed,
            &name,
            publisher.as_deref(),
            install_location.as_deref(),
            uninstall_string.as_deref(),
            display_icon.as_deref(),
            &app_hive,
        )
    })
    .await?;

    let mut plans = state
        .leftover_plans
        .lock()
        .map_err(|_| "Leftover plan registry is unavailable.".to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, p| p.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);

    Ok(report)
}

/// Scans for an application removed before Cyron was installed. The supplied
/// name, publisher, and path are unverified evidence: every returned candidate
/// stays caution and unselected until the user reviews it.
pub async fn scan_named_remnants(
    state: &AppState,
    app_name: String,
    publisher: Option<String>,
    install_location: Option<String>,
) -> Result<leftovers::LeftoverScanReport, String> {
    let name = app_name.trim().to_string();
    if name.is_empty() {
        return Err("An application name is required for an explicit remnant scan.".into());
    }
    if name.len() > 120 || name.chars().any(|character| character.is_control()) {
        return Err("The application name is too long or contains unsupported characters.".into());
    }
    let publisher = publisher
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let install_location = install_location
        .map(|value| value.trim().trim_matches('"').to_string())
        .filter(|value| !value.is_empty());
    if let Some(path) = install_location.as_deref() {
        let candidate = std::path::Path::new(path);
        if !candidate.is_absolute() {
            return Err("The optional install path must be an absolute path.".into());
        }
        if !candidate.exists() {
            return Err("The optional install path does not exist.".into());
        }
    }

    let (plan, report) = run_blocking("Explicit remnant scan", move || {
        leftovers::scan_named_leftovers(&name, publisher.as_deref(), install_location.as_deref())
    })
    .await?;
    let mut plans = state
        .leftover_plans
        .lock()
        .map_err(|_| "Leftover plan registry is unavailable.".to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, stored| stored.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);
    Ok(report)
}

pub async fn prepare_broken_inventory_cleanup(
    state: &AppState,
    app_id: String,
) -> Result<leftovers::BrokenEntryPlan, String> {
    let app_id_trimmed = app_id.trim().to_string();
    if app_id_trimmed.is_empty() {
        return Err("Application ID is required.".into());
    }

    let (hive, subkey_name) = if let Some((h, s)) = app_id_trimmed.split_once('|') {
        (h.to_string(), s.to_string())
    } else {
        let inventory = run_blocking(
            "Application lookup for broken entry cleanup",
            apps::discover_apps,
        )
        .await?;
        let found_app = inventory
            .apps
            .iter()
            .find(|a| a.id == app_id_trimmed)
            .ok_or_else(|| {
                format!("Application '{app_id_trimmed}' not found in registry inventory.")
            })?;
        let sub = found_app
            .registry_key_name
            .clone()
            .unwrap_or_else(|| app_id_trimmed.clone());
        (found_app.hive.clone(), sub)
    };

    // 1. Read live registry entry metadata directly from Windows registry
    let live_meta = leftovers::read_live_broken_entry_metadata(&hive, &subkey_name)?;

    // 2. Verify it qualifies as genuinely broken right now (never trusting stale cached state)
    leftovers::verify_live_broken_status(&live_meta)?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let plan_id = leftovers::generate_collision_resistant_plan_id("broken-plan");

    let stored_plan = leftovers::StoredBrokenEntryPlan {
        plan_id: plan_id.clone(),
        app_id: app_id_trimmed.clone(),
        app_name: live_meta.display_name.clone(),
        registry_key_path: live_meta.registry_key_path.clone(),
        subkey_name: live_meta.subkey_name.clone(),
        hive: live_meta.hive.clone(),
        fingerprint: live_meta.fingerprint.clone(),
        expires_at: now + 300,
    };

    let public_plan = leftovers::BrokenEntryPlan {
        plan_id: plan_id.clone(),
        app_id: app_id_trimmed,
        app_name: live_meta.display_name,
        registry_key_path: live_meta.registry_key_path,
        subkey_name: live_meta.subkey_name,
        hive: live_meta.hive,
        fingerprint: live_meta.fingerprint,
        expires_at: now + 300,
    };

    let mut plans = state
        .broken_entry_plans
        .lock()
        .map_err(|_| "Broken entry plan registry is unavailable.".to_string())?;
    plans.retain(|_, p| p.expires_at > now);
    plans.insert(plan_id, stored_plan);

    Ok(public_plan)
}

pub async fn execute_broken_inventory_cleanup(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    confirmed_key_path: String,
) -> Result<leftovers::LeftoverCleanReport, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let quarantine_root = cleanup_quarantine_root(&app)?;

    let plan = {
        let mut plans = state
            .broken_entry_plans
            .lock()
            .map_err(|_| "Broken entry plan registry is unavailable.".to_string())?;
        plans.remove(plan_id.trim()).ok_or_else(|| {
            "Broken inventory cleanup plan expired or not found. Please prepare again.".to_string()
        })?
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now > plan.expires_at {
        return Err("Broken inventory cleanup plan has expired. Please prepare again.".into());
    }

    if plan.registry_key_path.to_ascii_lowercase() != confirmed_key_path.trim().to_ascii_lowercase()
    {
        return Err("Confirmed registry key path does not match the prepared cleanup plan.".into());
    }

    // Invalidate app cache on successful cleanup
    if let Ok(mut cache) = state.cached_apps.lock() {
        *cache = None;
    }

    let plan_clone = plan.clone();
    let report = run_blocking("Clean broken inventory entry", move || {
        leftovers::execute_broken_entry_removal(&plan_clone, &quarantine_root)
    })
    .await??;

    // Log the successful cleanup to cleanup-log.json so it is discoverable in Activity/History
    if let Ok(data_dir) = app_data_dir(&app) {
        let at = now_secs();
        let log = cleanup::CleanupLogEntry {
            id: format!("clean-broken-{}-{at}", plan.plan_id),
            at,
            title: format!(
                "Cleaned broken uninstall registry entry ({})",
                plan.app_name
            ),
            targets: vec![plan.registry_key_path.clone()],
            bytes: 0,
            files: 0,
            quarantined: 0,
            skipped: 0,
            failed: 0,
            status: "completed".into(),
            detail: format!(
                "Created verified .reg backup in quarantine batch {}",
                plan.plan_id
            ),
        };
        let _ = cleanup::append_log(&data_dir, &log);
    }

    Ok(report)
}

pub async fn prepare_forced_removal_cleanup(
    state: &AppState,
    app_id: String,
) -> Result<leftovers::BrokenEntryPlan, String> {
    let app_id_trimmed = app_id.trim().to_string();
    if app_id_trimmed.is_empty() {
        return Err("Application ID is required.".into());
    }

    if app_id_trimmed.starts_with("store|") {
        return Err("Microsoft Store packages must be uninstalled using Windows Package Manager, not registry key purging.".into());
    }

    let (hive, subkey_name) = if let Some((h, s)) = app_id_trimmed.split_once('|') {
        (h.to_string(), s.to_string())
    } else {
        let inventory = run_blocking(
            "Application lookup for forced removal cleanup",
            apps::discover_apps,
        )
        .await?;
        let found_app = inventory
            .apps
            .iter()
            .find(|a| a.id == app_id_trimmed)
            .ok_or_else(|| {
                format!("Application '{app_id_trimmed}' not found in registry inventory.")
            })?;
        let sub = found_app
            .registry_key_name
            .clone()
            .unwrap_or_else(|| app_id_trimmed.clone());
        (found_app.hive.clone(), sub)
    };

    let live_meta = leftovers::read_live_broken_entry_metadata(&hive, &subkey_name)?;
    leftovers::verify_live_forced_removal_status(&live_meta)?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let plan_id = leftovers::generate_collision_resistant_plan_id("forced-plan");

    let stored_plan = leftovers::StoredBrokenEntryPlan {
        plan_id: plan_id.clone(),
        app_id: app_id_trimmed.clone(),
        app_name: live_meta.display_name.clone(),
        registry_key_path: live_meta.registry_key_path.clone(),
        subkey_name: live_meta.subkey_name.clone(),
        hive: live_meta.hive.clone(),
        fingerprint: live_meta.fingerprint.clone(),
        expires_at: now + 300,
    };

    let public_plan = leftovers::BrokenEntryPlan {
        plan_id: plan_id.clone(),
        app_id: app_id_trimmed,
        app_name: live_meta.display_name,
        registry_key_path: live_meta.registry_key_path,
        subkey_name: live_meta.subkey_name,
        hive: live_meta.hive,
        fingerprint: live_meta.fingerprint,
        expires_at: now + 300,
    };

    let mut plans = state
        .broken_entry_plans
        .lock()
        .map_err(|_| "Forced removal plan registry is unavailable.".to_string())?;
    plans.retain(|_, p| p.expires_at > now);
    plans.insert(plan_id, stored_plan);

    Ok(public_plan)
}

pub async fn execute_forced_removal_cleanup(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    confirmed_key_path: String,
) -> Result<leftovers::LeftoverCleanReport, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let quarantine_root = cleanup_quarantine_root(&app)?;

    let plan = {
        let mut plans = state
            .broken_entry_plans
            .lock()
            .map_err(|_| "Forced removal plan registry is unavailable.".to_string())?;
        plans.remove(plan_id.trim()).ok_or_else(|| {
            "Forced removal cleanup plan expired or not found. Please prepare again.".to_string()
        })?
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now > plan.expires_at {
        return Err("Forced removal cleanup plan has expired. Please prepare again.".into());
    }

    if plan.registry_key_path.to_ascii_lowercase() != confirmed_key_path.trim().to_ascii_lowercase()
    {
        return Err("Confirmed registry key path does not match the prepared cleanup plan.".into());
    }

    // Invalidate app cache on successful cleanup
    if let Ok(mut cache) = state.cached_apps.lock() {
        *cache = None;
    }

    let plan_clone = plan.clone();
    let report = run_blocking("Clean forced removal entry", move || {
        leftovers::execute_forced_entry_removal(&plan_clone, &quarantine_root)
    })
    .await??;

    // Log the successful cleanup to cleanup-log.json so it is discoverable in Activity/History
    if let Ok(data_dir) = app_data_dir(&app) {
        let at = now_secs();
        let log = cleanup::CleanupLogEntry {
            id: format!("clean-forced-{}-{at}", plan.plan_id),
            at,
            title: format!(
                "Forced removal of uninstall registry entry ({})",
                plan.app_name
            ),
            targets: vec![plan.registry_key_path.clone()],
            bytes: 0,
            files: 0,
            quarantined: 0,
            skipped: 0,
            failed: 0,
            status: "completed".into(),
            detail: format!(
                "Created verified .reg backup in quarantine batch {}",
                plan.plan_id
            ),
        };
        let _ = cleanup::append_log(&data_dir, &log);
    }

    Ok(report)
}

pub async fn restore_registry_backup(
    app: crate::host::Host,
    state: &AppState,
    run_id: String,
    overwrite_conflict: Option<bool>,
) -> Result<leftovers::RegistryRestoreReport, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let run_id = validate_cleanup_record_id(&run_id)?;
    let root = cleanup_quarantine_root(&app)?;
    let data_dir = app_data_dir(&app)?;
    let batch_dir = root.join(&run_id);
    let backup_file = batch_dir.join("registry_backup.reg");

    if !backup_file.exists() {
        return Err(format!(
            "No registry backup (.reg) found in quarantine batch '{run_id}'."
        ));
    }

    // Read and validate manifest binding
    let manifest = cleanup::read_manifest(&batch_dir)
        .ok_or_else(|| format!("Quarantine batch '{run_id}' is missing a valid manifest.json."))?;

    if manifest.run_id != run_id {
        return Err(format!(
            "Manifest runId mismatch: expected '{run_id}', found '{}'",
            manifest.run_id
        ));
    }

    let allow_overwrite = overwrite_conflict.unwrap_or(false);

    // Invalidate cached apps
    if let Ok(mut cache) = state.cached_apps.lock() {
        *cache = None;
    }

    let report = run_blocking("Registry backup restoration", move || {
        leftovers::restore_registry_backup_with_policy(
            &backup_file,
            Some(&manifest),
            allow_overwrite,
        )
    })
    .await??;

    // Clean up batch or update manifest after successful restoration
    let _ = cleanup::cleanup_restored_registry_batch(&batch_dir);

    let at = now_secs();
    let log = cleanup::CleanupLogEntry {
        id: format!("restore-reg-{run_id}-{at}"),
        at,
        title: "Put settings entries back".into(),
        targets: vec![format!("Batch {run_id}")],
        bytes: 0,
        files: 0,
        quarantined: 0,
        skipped: 0,
        failed: report.errors.len() as u64,
        status: if report.errors.is_empty() {
            "completed"
        } else {
            "failed"
        }
        .into(),
        detail: format!(
            "Restored {} keys and {} values from backup",
            report.keys_restored, report.values_restored
        ),
    };
    let _ = cleanup::append_log(&data_dir, &log);

    Ok(report)
}

/// Removes the chosen leftovers of a scan, asking Windows for permission once
/// when some of them need it. This is the one way leftovers are removed from
/// the window, after an uninstall as well as from the Leftovers screen.
///
/// The outcome names every chosen item: removed, waiting and why, or kept.
/// What waits is remembered for [`list_waiting_leftovers`]. `Err` means
/// nothing was touched.
///
/// `without_uninstaller` is for a program whose own uninstaller is missing or
/// broken: its entry in Windows' list may then still be there.
pub async fn remove_leftovers(
    app: crate::host::Host,
    state: &AppState,
    app_id: String,
    plan_id: String,
    candidate_ids: Vec<String>,
    without_uninstaller: bool,
) -> Result<leftover_cleanup::CleanupOutcome, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let plan = state
        .leftover_plans
        .lock()
        .map_err(|_| "Leftover plan registry is unavailable.".to_string())?
        .remove(&plan_id)
        .ok_or("That review expired or was already used. Check again.")?;
    if plan.app_id != app_id {
        return Err("That review is for another program. Check again.".into());
    }
    if plan.expires_at <= now_secs() {
        return Err("That review expired. Check again.".into());
    }
    let mut request = plan.request(&candidate_ids);
    if request.items.is_empty() {
        return Err("Choose at least one thing to remove.".into());
    }
    request.without_uninstaller = without_uninstaller;
    run_leftover_request(app, state, request).await
}

/// What earlier cleanups couldn't remove and is still there, with the reason.
pub async fn list_waiting_leftovers(
    app: crate::host::Host,
) -> Result<Vec<leftover_waiting::WaitingLeftovers>, String> {
    let data_dir = app_data_dir(&app)?;
    run_blocking("Waiting leftovers", move || leftover_waiting::list(&data_dir)).await
}

/// Tries the chosen waiting items of one program again, asking Windows for
/// permission when needed. With `close_running`, programs that still run from
/// its folder are closed first; the list names them.
pub async fn retry_waiting_leftovers(
    app: crate::host::Host,
    state: &AppState,
    app_id: String,
    item_ids: Vec<String>,
    close_running: bool,
) -> Result<leftover_cleanup::CleanupOutcome, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let data_dir = app_data_dir(&app)?;
    let request = run_blocking("Waiting leftovers", move || {
        leftover_waiting::request(&data_dir, &app_id, &item_ids, close_running)
    })
    .await?
    .ok_or("Nothing is waiting for that program any more.")?;
    run_leftover_request(app, state, request).await
}

/// Removed programs that still have something on this PC, newest first. The
/// reports are for showing: a removal starts from its own fresh scan.
pub async fn scan_removed_programs(
    app: crate::host::Host,
) -> Result<Vec<leftovers::LeftoverScanReport>, String> {
    // shortcut: the 40 newest removals, raise it when people miss older ones
    const NEWEST: usize = 40;
    run_blocking("Leftover scan", move || {
        let inventory = apps::discover_apps();
        let installed = leftover_guard::Installed::from_inventory(&inventory);
        if !installed.complete() {
            return Err("Windows didn't give Cyron its full list of apps. Try again in a moment.".to_string());
        }
        let mut removed = app_history::sync_inventory(&app, &inventory);
        removed.retain(|record| record.removed_at.is_some());
        removed.sort_by_key(|record| std::cmp::Reverse(record.removed_at));
        Ok(removed
            .into_iter()
            .take(NEWEST)
            .filter(|record| {
                let program = leftover_guard::RemovedProgram {
                    app_id: record.id.clone(),
                    name: record.name.clone(),
                    install_location: record.install_location.clone(),
                    ..Default::default()
                };
                installed.still_there(&program, false).is_none()
            })
            .map(|record| {
                leftovers::scan_app_leftovers(
                    &record.id,
                    &record.name,
                    record.publisher.as_deref(),
                    record.install_location.as_deref(),
                )
                .1
            })
            .filter(|report| !report.candidates.is_empty())
            .collect())
    })
    .await?
}

/// Removes startup entries and entries in Windows' list of programs that
/// point at nothing. `ids` come from [`scan_dead_entries`]: a startup id or an
/// app id. Each one is looked up and proven broken again.
pub async fn remove_broken_entries(
    app: crate::host::Host,
    state: &AppState,
    ids: Vec<String>,
) -> Result<leftover_cleanup::CleanupOutcome, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let found = scan_dead_entries().await?;
    let startup = found
        .startup
        .into_iter()
        .map(|entry| (entry.id, "registry_value", format!("{}|{}", entry.registry_key_path, entry.value_name)));
    let listed =
        found.registry.into_iter().map(|entry| (entry.app_id, "registry_key", entry.registry_key_path));
    let items: Vec<_> = startup
        .chain(listed)
        .filter(|(id, _, _)| ids.contains(id))
        .map(|(id, kind, path)| leftover_cleanup::ChosenItem { id, kind: kind.into(), path, seen: None })
        .collect();
    if items.is_empty() {
        return Err("Those entries aren't broken any more.".into());
    }
    let request = leftover_cleanup::CleanupRequest {
        program: leftover_guard::RemovedProgram {
            app_id: "broken-entries".into(),
            name: "Broken entries".into(),
            ..Default::default()
        },
        items,
        broken_entries: true,
        ..Default::default()
    };
    run_leftover_request(app, state, request).await
}

/// Stops listing a program's waiting items. Nothing on the disk changes.
pub fn forget_waiting_leftovers(app: crate::host::Host, app_id: &str) -> Result<(), String> {
    leftover_waiting::forget(&app_data_dir(&app)?, app_id)
}

async fn run_leftover_request(
    app: crate::host::Host,
    state: &AppState,
    request: leftover_cleanup::CleanupRequest,
) -> Result<leftover_cleanup::CleanupOutcome, String> {
    let quarantine_root = cleanup_quarantine_root(&app)?;
    let data_dir = app_data_dir(&app)?;
    let emitter = app.clone();
    let outcome = run_blocking("Leftover cleanup", move || {
        let installed = leftover_guard::Installed::read();
        let progress = |step: leftover_cleanup::CleanupStep| {
            let _ = emitter.emit(leftover_cleanup::PROGRESS_EVENT, step);
        };
        let outcome = leftover_waiting::remove(
            &request,
            &quarantine_root,
            &data_dir,
            &installed,
            &progress,
        )?;
        // Broken entries show up by themselves for as long as they exist.
        if !request.broken_entries {
            leftover_waiting::remember(&data_dir, &request, &outcome)?;
        }
        let at = now_secs();
        let log = leftover_log(&outcome, at);
        let _ = cleanup::append_log(&data_dir, &log);
        history::push_history(&emitter, cleanup_history_entry(&log));
        let entry_gone = !request.broken_entries && outcome.items.iter().any(|item| {
            item.kind == "registry_key"
                && item.state == leftover_cleanup::ItemState::Removed
                && item.path.to_ascii_lowercase().contains(r"\currentversion\uninstall\")
        });
        if entry_gone {
            app_history::record_removal(&emitter, &outcome.app_id, "leftover-cleanup");
        }
        Ok::<_, String>(outcome)
    })
    .await??;
    if let Ok(mut cache) = state.cached_apps.lock() {
        *cache = None;
    }
    Ok(outcome)
}

fn leftover_log(outcome: &leftover_cleanup::CleanupOutcome, at: u64) -> cleanup::CleanupLogEntry {
    use leftover_cleanup::ItemState;
    let removed = outcome.count(ItemState::Removed);
    let waiting = outcome.count(ItemState::Waiting);
    let kept = outcome.count(ItemState::Kept);
    cleanup::CleanupLogEntry {
        id: format!("leftovers-{at}-{}", leftovers::generate_crypto_nonce(3)),
        at,
        title: format!("Leftovers of {}", outcome.app_name),
        targets: vec![outcome.app_id.clone()],
        bytes: outcome.bytes_removed(),
        files: outcome.files_removed(),
        quarantined: outcome.files_removed(),
        skipped: kept as u64,
        failed: waiting as u64,
        status: match (removed, waiting + kept) {
            (_, 0) => "completed",
            (0, _) if outcome.files_removed() == 0 => "failed",
            _ => "partial",
        }
        .into(),
        detail: [(removed, "removed"), (waiting, "waiting"), (kept, "kept")]
            .iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| format!("{count} {word} · "))
            .chain([human_bytes(outcome.bytes_removed())])
            .collect(),
    }
}

pub async fn capture_performance_snapshot(
    state: &AppState,
    force_startup: Option<bool>,
) -> Result<perf::PerformanceSnapshot, String> {
    let force_startup = force_startup.unwrap_or(false);
    let mut snapshot = run_blocking("Performance capture", move || {
        perf::capture_snapshot(force_startup)
    })
    .await?;
    let active = state
        .performance_trace
        .lock()
        .map_err(|_| "Performance trace state is unavailable.".to_string())?
        .clone();
    snapshot.trace = perf::trace_status(&active);
    Ok(snapshot)
}

/// Lightweight live sample for the Performance monitor; meant to be polled
/// about once a second while the monitor is visible. Read-only.
pub async fn sample_live_performance(
    include_processes: Option<bool>,
) -> Result<perf_live::LivePerformance, String> {
    let include_processes = include_processes.unwrap_or(false);
    run_blocking("Live performance sample", move || {
        perf_live::sample(include_processes)
    })
    .await
}

/// Static hardware identity for the CPU-Z-style panel: CPU, mainboard, BIOS
/// and SMBIOS memory modules. Read-only; the module caches the inventory.
pub async fn read_hardware_profile() -> Result<hardware::HardwareProfile, String> {
    run_blocking("Hardware profile", hardware::read_profile).await
}

/// Best-effort temperatures from ACPI thermal zones, an already-running
/// LibreHardwareMonitor/OpenHardwareMonitor service and storage IOCTL, plus
/// current per-core clocks from Windows' Processor Information counters. Every
/// reading names its source; missing sensors and clocks stay missing.
pub async fn read_thermal_sensors() -> Result<hardware::ThermalSnapshot, String> {
    run_blocking("Thermal sensors", hardware::read_thermal).await
}

pub fn list_performance_baselines(app: crate::host::Host) -> Vec<perf::PerformanceBaseline> {
    perf::list_baselines(&app)
}

/// The baseline is measured again on the backend. A frontend payload never
/// becomes a persisted measurement, so a stale or edited snapshot cannot be
/// presented as a before/after result.
pub async fn record_performance_baseline(
    state: &AppState,
    app: crate::host::Host,
    label: String,
) -> Result<perf::PerformanceBaseline, String> {
    let _write = state.session_writes.begin()?;
    let snapshot = run_blocking("Performance baseline", || perf::capture_snapshot(true)).await?;
    perf::record_baseline(&app, &label, &snapshot)
}

pub async fn start_performance_trace(
    app: crate::host::Host,
    state: &AppState,
) -> Result<perf::TraceStatus, String> {
    let _write = state.session_writes.begin()?;
    if state
        .performance_trace
        .lock()
        .map_err(|_| "Performance trace state is unavailable.".to_string())?
        .is_some()
    {
        return Err("A Cyron performance trace is already recording. Stop it first.".into());
    }

    let handle = app.clone();
    let session = run_blocking("Performance trace start", move || {
        perf::start_trace(&handle)
    })
    .await??;

    let mut active = state
        .performance_trace
        .lock()
        .map_err(|_| "Performance trace state is unavailable.".to_string())?;
    if active.is_some() {
        let _ = perf::stop_trace(&session);
        return Err("Another Cyron performance trace started at the same time.".into());
    }
    *active = Some(session.clone());
    Ok(perf::trace_status(&Some(session)))
}

pub async fn stop_performance_trace(
    state: &AppState,
) -> Result<perf::TraceStatus, String> {
    let _write = state.session_writes.begin()?;
    let session = state
        .performance_trace
        .lock()
        .map_err(|_| "Performance trace state is unavailable.".to_string())?
        .take()
        .ok_or_else(|| "No Cyron performance trace is recording.".to_string())?;
    let fallback = session.clone();
    match run_blocking("Performance trace stop", move || perf::stop_trace(&session)).await? {
        Ok(path) => {
            let mut status = perf::trace_status(&None);
            status.output_path = Some(path.to_string_lossy().to_string());
            status.message = format!(
                "Trace saved to {}. Open it in Windows Performance Analyzer (WPA) to inspect CPU, disk and wait behaviour.",
                path.display()
            );
            Ok(status)
        }
        Err(error) => {
            let mut active = state
                .performance_trace
                .lock()
                .map_err(|_| "Performance trace state is unavailable.".to_string())?;
            *active = Some(fallback);
            Err(error)
        }
    }
}

pub fn open_performance_settings(page: String) -> Result<(), String> {
    perf::open_supported_tool(&page)
}

/// Opens Steam's own uninstall page for a game from the inventory.
pub fn open_steam_uninstall(app_id: String) -> Result<(), String> {
    perf::open_steam_uninstall(app_id.trim())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUninstallItemResult {
    pub app_id: String,
    pub name: String,
    pub status: String,
    pub exit_code: Option<i32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUninstallReport {
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub remaining: usize,
    pub restart_required: usize,
    pub results: Vec<BatchUninstallItemResult>,
}

pub async fn prepare_batch_uninstall(
    state: &AppState,
    app_ids: Vec<String>,
    quiet: bool,
) -> Result<uninstall::BatchUninstallPlan, String> {
    if app_ids.is_empty() {
        return Err("Select at least one application to uninstall.".into());
    }
    if app_ids.len() > 32 {
        return Err("Select at most 32 applications for batch uninstall.".into());
    }

    let inventory = run_blocking("Batch application lookup", apps::discover_apps).await?;
    let mut selected_apps = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in &app_ids {
        if !seen.insert(id) {
            return Err("An application was selected more than once.".into());
        }
        let app = inventory.apps.iter().find(|a| a.id == *id).ok_or_else(|| {
            "A selected application is no longer registered. Refresh and review again.".to_string()
        })?;
        if app.is_protected {
            return Err(format!(
                "{} is a Windows-protected application and cannot be batch uninstalled.",
                app.name
            ));
        }
        uninstall::batch_uninstall_command(app, quiet)
            .map_err(|reason| format!("{} cannot be batch uninstalled: {reason}", app.name))?;
        selected_apps.push(app.clone());
    }

    {
        let mut snapshots = state
            .app_snapshots
            .lock()
            .map_err(|_| "Application snapshot registry unavailable.")?;
        for app in &selected_apps {
            snapshots.insert(app.id.clone(), app.clone());
        }
    }

    let plan = uninstall::create_batch_uninstall_plan(&selected_apps, quiet)?;
    let public_plan = uninstall::to_public_batch_plan(&plan);

    let mut plans = state
        .batch_uninstall_plans
        .lock()
        .map_err(|_| "Batch uninstall plan registry is unavailable.".to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, p| p.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);

    Ok(public_plan)
}

pub async fn execute_batch_uninstall(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
) -> Result<BatchUninstallReport, String> {
    let _write = state.session_writes.begin()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Consume single-use plan from backend registry
    let plan = {
        let mut plans = state
            .batch_uninstall_plans
            .lock()
            .map_err(|_| "Batch uninstall plan registry is unavailable.".to_string())?;
        plans.remove(&plan_id).ok_or_else(|| {
            "Batch uninstall plan expired or not found. Please review and confirm again."
                .to_string()
        })?
    };

    if now > plan.expires_at {
        return Err("Batch uninstall plan has expired. Please review and confirm again.".into());
    }

    let cancel = Arc::new(AtomicBool::new(false));
    register_scan(
        &state.batch_uninstall_jobs,
        &plan_id,
        cancel.clone(),
        "batch uninstall",
    )?;
    let job_id = plan_id.clone();
    let result = run_blocking("Batch uninstallation", move || {
        let mut results = Vec::new();
        let mut completed = 0;
        let mut failed = 0;
        let mut cancelled = 0;
        let mut remaining = 0;
        let mut restart_required = 0;
        let total = plan.items.len();
        for item in plan.items {
            if cancel.load(Ordering::Relaxed) {
                cancelled += 1;
                results.push(BatchUninstallItemResult { app_id: item.app_id, name: item.app_name, status: "cancelled".into(), exit_code: None, message: "Not launched: queue stopped by the user.".into() });
                continue;
            }
            let _ = app.emit("cyron-batch-uninstall-progress", serde_json::json!({"planId": plan_id, "completed": results.len(), "results": results, "total": total, "currentApp": item.app_name}));
            if !item.is_valid {
                results.push(BatchUninstallItemResult {
                    app_id: item.app_id,
                    name: item.app_name,
                    status: "failed".into(),
                    exit_code: None,
                    message: item.rejection_reason.unwrap_or_else(|| "Invalid uninstaller command".into()),
                });
                failed += 1;
                continue;
            }

            // Re-verify against live system inventory to detect tampering or changed uninstaller commands
            let inventory = apps::discover_apps();
            let live_app = inventory.apps.iter().find(|a| a.id == item.app_id);
            let Some(live_app) = live_app else {
                results.push(BatchUninstallItemResult {
                    app_id: item.app_id,
                    name: item.app_name,
                    status: "failed".into(),
                    exit_code: None,
                    message: "Application is no longer registered in uninstall inventory.".into(),
                });
                failed += 1;
                continue;
            };

            if !live_uninstaller_matches(live_app, &item.raw_command) {
                results.push(BatchUninstallItemResult {
                    app_id: item.app_id, name: item.app_name, status: "failed".into(), exit_code: None,
                    message: "The registered uninstaller command or protection changed after confirmation. Execution skipped.".into(),
                });
                failed += 1;
                continue;
            }
            let parsed_cmd = uninstall::ParsedUninstallCommand {
                executable: item.executable,
                arguments: item.arguments,
                is_msi: item.is_msi,
                is_valid: true,
                rejection_reason: None,
            };

            // Stop requests apply between applications; do not kill a running vendor uninstaller.
            match uninstall::execute_uninstaller(&item.app_id, &parsed_cmd, &AtomicBool::new(false), 600) {
                Ok(mut res) => {
                    let inventory = settle_and_reconcile(&item.app_id, &mut res);
                    app_history::sync_inventory(&app, &inventory);
                    if res.status == "completed" {
                        app_history::record_removal(&app, &item.app_id, "vendor-uninstaller-batch");
                        completed += 1;
                    } else if res.status == "restart_required" {
                        restart_required += 1;
                    } else if res.status == "cancelled" {
                        cancelled += 1;
                    } else if res.status == "remaining" {
                        remaining += 1;
                    } else {
                        failed += 1;
                    }
                    results.push(BatchUninstallItemResult {
                        app_id: item.app_id,
                        name: item.app_name,
                        status: res.status,
                        exit_code: res.exit_code,
                        message: res.message,
                    });
                }
                Err(err) => {
                    failed += 1;
                    results.push(BatchUninstallItemResult {
                        app_id: item.app_id,
                        name: item.app_name,
                        status: "failed".into(),
                        exit_code: None,
                        message: err,
                    });
                }
            }
        }

        let total = results.len();
        Ok(BatchUninstallReport {
            total,
            completed,
            failed,
            cancelled,
            remaining,
            restart_required,
            results,
        })
    })
    .await;
    state
        .batch_uninstall_jobs
        .lock()
        .map_err(|_| "Batch job registry unavailable.")?
        .remove(&job_id);
    *state
        .cached_apps
        .lock()
        .map_err(|_| "Application cache unavailable.")? = None;
    result?
}

pub fn cancel_batch_uninstall(state: &AppState, plan_id: String) -> Result<(), String> {
    let jobs = state
        .batch_uninstall_jobs
        .lock()
        .map_err(|_| "Batch job registry unavailable.")?;
    let flag = jobs
        .get(&plan_id)
        .ok_or("This queue is no longer running.")?;
    flag.store(true, Ordering::Relaxed);
    Ok(())
}

/* ----------------------------------------------------------------- helpers */

/// Adapts an MFT outcome to the same contract the directory walk returns, so
/// the UI does not have to branch on the scanner.
fn mft_scan_result(
    job_id: &str,
    root: &std::path::Path,
    outcome: mft::MftOutcome,
    started: &SystemTime,
) -> ScanResult {
    ScanResult {
        job_id: job_id.to_string(),
        root_path: scan::display_path(&root.to_string_lossy()),
        root: outcome.root,
        total_size: outcome.total_size,
        total_allocated: outcome.total_allocated,
        file_count: outcome.file_count,
        dir_count: outcome.dir_count,
        deduped_files: outcome.deduped_files,
        skipped_reparse: outcome.skipped_reparse,
        errors: outcome.errors,
        extension_stats: outcome.extension_stats,
        largest_files: outcome.largest_files,
        elapsed_ms: started.elapsed().unwrap_or_default().as_millis() as u64,
        cancelled: outcome.cancelled,
        truncated: outcome.truncated,
        method: "mft".into(),
        method_note: None,
        categories: outcome.categories,
        age_buckets: outcome.age_buckets,
        insights: outcome.insights,
    }
}

/// Two scans can finish in the same second with the same file count, so the
/// id also carries sub-second precision and a process-local sequence.
fn scan_history_id(at: u64, nanos: u32) -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("scan-{at}-{nanos}-{sequence}")
}

fn scan_history_entry(
    root: &std::path::Path,
    result: &ScanResult,
    status: &str,
    elapsed_ms: u64,
) -> history::HistoryEntry {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let at = since_epoch.as_secs();
    let detail = format!(
        "{} files in {} folders · {} · {}",
        result.file_count,
        result.dir_count,
        human_bytes(result.total_allocated),
        human_duration(elapsed_ms),
    );
    let title = root.display().to_string();
    history::HistoryEntry {
        id: scan_history_id(at, since_epoch.subsec_nanos()),
        kind: "scan".into(),
        title,
        detail,
        at,
        bytes: result.total_allocated,
        items: result.file_count,
        status: status.into(),
    }
}

pub(crate) fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

fn human_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{} m {} s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanableInspection {
    pub path: String,
    pub is_recognized: bool,
    pub provider_id: Option<String>,
    pub tool_label: Option<String>,
    pub risk: Option<String>,
    pub category: Option<String>,
    pub explanation: String,
    pub is_cleanable: bool,
    pub expected_reclaimable_bytes: u64,
    pub total_occupied_bytes: u64,
}

pub fn get_startup_route(
    state: &AppState,
) -> Result<Option<crate::explorer::StartupRoute>, String> {
    let mut guard = state.startup_route.lock().map_err(|e| e.to_string())?;
    Ok(guard.take())
}

pub fn get_explorer_integration_status(
) -> Result<crate::explorer::ExplorerIntegrationStatus, String> {
    Ok(crate::explorer::get_integration_status())
}

pub fn set_explorer_integration(state: &AppState, standard: bool, advanced: bool) -> Result<(), String> {
    let _write = state.session_writes.begin()?;
    explorer::register_explorer_integration(standard, advanced)
}

pub fn repair_explorer_integration(state: &AppState) -> Result<(), String> {
    let _write = state.session_writes.begin()?;
    let status = explorer::get_integration_status();
    explorer::register_explorer_integration(
        status.standard_actions_registered || !status.is_registered,
        status.advanced_actions_registered,
    )
}

pub async fn find_locking_processes(
    target_path: String,
) -> Result<Vec<explorer::LockingProcessInfo>, String> {
    run_blocking("Find locking processes", move || {
        let p = PathBuf::from(target_path.trim().trim_matches('"'));
        explorer::find_locking_processes(&p)
    })
    .await?
}

pub async fn prepare_force_delete_plan(
    state: &AppState,
    target_path: String,
) -> Result<explorer::ForceDeletePlanPreview, String> {
    let preview = run_blocking("Force delete preparation", move || {
        explorer::prepare_force_delete_plan(&target_path)
    })
    .await??;

    let mut plans = state
        .force_delete_plans
        .lock()
        .map_err(|_| "Internal state lock failure".to_string())?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, p| p.expires_at > now);

    let stored = explorer::StoredForceDeletePlan {
        plan_id: preview.plan_id.clone(),
        target_path: PathBuf::from(&preview.inspection.path),
        canonical_path: PathBuf::from(&preview.inspection.canonical_path),
        is_directory: preview.inspection.is_directory,
        expires_at: preview.expires_at,
        inspection: preview.inspection.clone(),
        locking_processes: preview.locking_processes.clone(),
    };
    plans.insert(preview.plan_id.clone(), stored);

    Ok(preview)
}

pub async fn execute_force_delete_plan(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    mode: String,
) -> Result<explorer::ForceDeleteResult, String> {
    let _write = state.session_writes.begin()?;
    if mode != "quarantine" && mode != "permanent" {
        return Err(format!(
            "Unknown force delete mode '{mode}'. Use quarantine or permanent."
        ));
    }
    let plan = {
        let mut plans = state
            .force_delete_plans
            .lock()
            .map_err(|_| "Internal state lock failure".to_string())?;
        plans
            .remove(&plan_id)
            .ok_or_else(|| "The force delete execution plan has expired or was already executed. Please preview again.".to_string())?
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now > plan.expires_at {
        return Err("The force delete execution plan has expired. Please inspect again.".into());
    }

    let quarantine_root = cleanup_quarantine_root(&app)?;
    let target_name = plan
        .canonical_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    let result = run_blocking("Force delete execution", move || {
        explorer::execute_force_delete(&plan, &mode, &quarantine_root)
    })
    .await??;
    let detail_text = if result.mode == "quarantine" {
        format!(
            "Moved {} ({}) to Recently removed",
            target_name,
            human_bytes(result.freed_bytes)
        )
    } else {
        format!(
            "Permanently deleted {} ({} items, {})",
            target_name,
            result.deleted_files + result.deleted_dirs,
            human_bytes(result.freed_bytes)
        )
    };

    history::push_history(
        &app,
        history::HistoryEntry {
            id: format!("hist-{}", now),
            kind: "cleanup".into(),
            title: format!(
                "{}: {}",
                if result.mode == "quarantine" {
                    "Removed"
                } else {
                    "Deleted for good"
                },
                target_name
            ),
            detail: detail_text,
            at: now,
            bytes: result.freed_bytes,
            items: result.deleted_files + result.deleted_dirs,
            status: if result.success {
                "completed".into()
            } else {
                "partial".into()
            },
        },
    );

    Ok(result)
}

pub async fn terminate_force_delete_locking_process(
    state: &AppState,
    plan_id: String,
    pid: u32,
    force: bool,
) -> Result<process::ProcessTerminateResult, String> {
    let _write = state.session_writes.begin()?;
    let target_proc = {
        let plans = state
            .force_delete_plans
            .lock()
            .map_err(|_| "State lock error")?;
        let plan = plans.get(&plan_id).ok_or("Plan expired or not found")?;
        plan.locking_processes
            .iter()
            .find(|p| p.pid == pid)
            .cloned()
            .ok_or("Process not found in locking plan")?
    };

    let res = run_blocking("Terminate locking process", move || {
        process::terminate_single_process(pid, target_proc.creation_time, force)
    })
    .await?;

    if res.success {
        if let Ok(mut plans) = state.force_delete_plans.lock() {
            if let Some(p) = plans.get_mut(&plan_id) {
                p.locking_processes.retain(|lp| lp.pid != pid);
            }
        }
    }

    Ok(res)
}

pub async fn prepare_kill_process_plan(
    state: &AppState,
    exe_path: String,
) -> Result<explorer::KillProcessPlanPreview, String> {
    let preview = run_blocking("Kill process preparation", move || {
        explorer::prepare_kill_process_plan(&exe_path)
    })
    .await??;

    let mut plans = state
        .kill_process_plans
        .lock()
        .map_err(|_| "State lock error")?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, p| p.expires_at > now);

    let stored = explorer::StoredKillProcessPlan {
        plan_id: preview.plan_id.clone(),
        exe_path: PathBuf::from(&preview.exe_path),
        canonical_exe_path: PathBuf::from(&preview.exe_path),
        expires_at: preview.expires_at,
        matching_processes: preview.matching_processes.clone(),
    };
    plans.insert(preview.plan_id.clone(), stored);

    Ok(preview)
}

pub async fn execute_kill_process_plan(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    pids: Vec<u32>,
    force: bool,
) -> Result<Vec<process::ProcessTerminateResult>, String> {
    let _write = state.session_writes.begin()?;
    let plan = {
        let mut plans = state
            .kill_process_plans
            .lock()
            .map_err(|_| "State lock error")?;
        plans
            .remove(&plan_id)
            .ok_or("The kill process plan has expired or was already executed.")?
    };

    let results = run_blocking("Kill process execution", move || {
        let mut out = Vec::new();
        for pid in pids {
            let Some(expected) = plan.matching_processes.iter().find(|p| p.pid == pid) else {
                out.push(process::ProcessTerminateResult {
                    pid,
                    name: format!("PID {pid}"),
                    success: false,
                    graceful: false,
                    error: Some("PID was not present in the verified plan.".into()),
                });
                continue;
            };

            let res = process::terminate_single_process(pid, expected.creation_time, force);
            out.push(res);
        }
        out
    })
    .await?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    for res in &results {
        if res.success {
            history::push_history(
                &app,
                history::HistoryEntry {
                    id: format!("hist-kp-{}", now),
                    kind: "app-scan".into(),
                    title: format!("Closed {}", res.name),
                    detail: format!(
                        "{} (process {}) closed from the right-click menu",
                        res.name, res.pid
                    ),
                    at: now,
                    bytes: 0,
                    items: 1,
                    status: "completed".into(),
                },
            );
        }
    }

    Ok(results)
}

/// Builds a single-use, expiring approval for ending one process from the
/// Performance table. Refuses protected processes before the UI can confirm.
pub async fn prepare_end_task(
    state: &AppState,
    pid: u32,
) -> Result<process::EndTaskPlanPreview, String> {
    let plan = run_blocking("End task preparation", move || {
        process::prepare_end_task_plan(pid)
    })
    .await??;
    let preview = plan.preview();

    let mut plans = state
        .end_task_plans
        .lock()
        .map_err(|_| "State lock error")?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    plans.retain(|_, stored| stored.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan);
    Ok(preview)
}

/// Consumes an End task approval. The plan is removed before any work, so a
/// second invocation can never terminate twice. Creation time and image path
/// are re-verified inside `process`, and the report names the outcome so the
/// dialog can offer a truthful next step instead of a dead retry.
pub async fn execute_end_task(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    force: bool,
) -> Result<process::EndTaskReport, String> {
    let _write = state.session_writes.begin()?;
    let plan = {
        let mut plans = state
            .end_task_plans
            .lock()
            .map_err(|_| "State lock error")?;
        plans.remove(&plan_id)
    };
    let Some(plan) = plan else {
        return Ok(process::EndTaskReport::expired_approval());
    };

    let result = run_blocking("End task", move || {
        process::execute_end_task_plan(&plan, force)
    })
    .await?;

    if result.success {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        history::push_history(
            &app,
            history::HistoryEntry {
                id: format!("hist-et-{now}"),
                kind: "process-end".into(),
                title: format!("Closed {}", result.name),
                detail: format!(
                    "{} (PID {}) {} from the Performance process table",
                    result.name,
                    result.pid,
                    if result.graceful {
                        "closed normally"
                    } else {
                        "was terminated"
                    }
                ),
                at: now,
                bytes: 0,
                items: 1,
                status: "completed".into(),
            },
        );
    }

    Ok(result)
}

pub fn list_cleanup_providers() -> Result<Vec<crate::providers::CleanupProviderDef>, String> {
    Ok(crate::providers::get_default_providers())
}

pub fn inspect_cleanable_directory(path: String) -> Result<CleanableInspection, String> {
    let canonical = validate_directory(&path)?;
    let providers = crate::providers::get_default_providers();

    if let Some((provider, _)) = crate::providers::match_path_to_provider(&providers, &canonical) {
        let is_cleanable = provider.risk != crate::providers::PROTECTED;
        let measured = scan::measure_path(&canonical);
        let explanation = if provider.risk == crate::providers::PROTECTED {
            format!("Protected cache: {}. Cyron protects user history and configurations from automated deletion.", provider.impact)
        } else {
            format!("Recognized {}: {}. Files move to quarantine; space is freed only when permanently purged.", provider.tool, provider.impact)
        };

        Ok(CleanableInspection {
            path: canonical.to_string_lossy().to_string(),
            is_recognized: true,
            provider_id: Some(provider.id.clone()),
            tool_label: Some(provider.tool.clone()),
            risk: Some(provider.risk.clone()),
            category: Some(provider.category.clone()),
            explanation,
            is_cleanable,
            expected_reclaimable_bytes: if is_cleanable { measured.allocated } else { 0 },
            total_occupied_bytes: measured.allocated,
        })
    } else {
        let measured = scan::measure_path(&canonical);
        Ok(CleanableInspection {
            path: canonical.to_string_lossy().to_string(),
            is_recognized: false,
            provider_id: None,
            tool_label: None,
            risk: None,
            category: None,
            explanation: "Not a recognized cache location. Cyron only cleans reviewed, validated cache targets to prevent accidental data loss.".to_string(),
            is_cleanable: false,
            expected_reclaimable_bytes: 0,
            total_occupied_bytes: measured.allocated,
        })
    }
}

pub fn query_directory_children(
    state: &AppState,
    query: crate::index::DirectoryQuery,
) -> Result<crate::index::DirectoryPage, String> {
    let index = state
        .index_manager
        .get(&query.job_id)
        .ok_or_else(|| format!("Scan index for job '{}' is not available.", query.job_id))?;
    Ok(index.query_children(&query))
}

pub fn search_indexed_files(
    state: &AppState,
    query: crate::index::SearchQuery,
) -> Result<crate::index::SearchResultPage, String> {
    let index = state
        .index_manager
        .get(&query.job_id)
        .ok_or_else(|| format!("Scan index for job '{}' is not available.", query.job_id))?;
    Ok(index.search(&query))
}

pub fn get_scan_index_stats(
    state: &AppState,
    job_id: String,
) -> Result<crate::index::IndexStats, String> {
    let index = state
        .index_manager
        .get(&job_id)
        .ok_or_else(|| format!("Scan index for job '{job_id}' is not available."))?;
    Ok(index.stats())
}

pub fn resolve_cursor_target(
    state: &AppState,
) -> Result<Option<crate::hunter::HunterTargetInfo>, String> {
    let cached_apps = get_or_discover_cached_apps(&state);
    let target = crate::hunter::resolve_cursor_target(&cached_apps)?;

    if let Some(ref t) = target {
        if let (Ok(mut h_proc_snaps), Ok(mut h_app_snaps)) = (
            state.hunter_snapshots.lock(),
            state.hunter_app_snapshots.lock(),
        ) {
            crate::hunter::register_target_in_state(t, &mut h_proc_snaps, &mut h_app_snaps);
        }
    }

    Ok(target)
}

pub fn get_system_specs() -> crate::system::SystemSpecs {
    crate::system::query_system_specs()
}

pub fn list_startup_items() -> Vec<crate::system::StartupItem> {
    crate::system::list_startup_items()
}

pub fn set_startup_item_enabled(
    state: &AppState,
    id: String,
    enabled: bool,
) -> Result<crate::system::StartupItem, String> {
    let _write = state.session_writes.begin()?;
    crate::system::set_startup_item_enabled(id.trim(), enabled)
}

pub async fn scan_dead_entries() -> Result<crate::health::DeadEntryScanReport, String> {
    run_blocking("Dead entry scan", crate::health::scan_dead_entries).await
}

pub async fn prepare_dead_startup_removal(
    state: &AppState,
    startup_id: String,
) -> Result<crate::health::DeadStartupPlan, String> {
    let id = startup_id.trim().to_string();
    if id.is_empty() {
        return Err("Startup entry ID is required.".into());
    }
    let plan = run_blocking("Dead startup plan", move || {
        crate::health::prepare_dead_startup_plan(&id)
    })
    .await??;

    let now = now_secs();
    let mut plans = state
        .dead_startup_plans
        .lock()
        .map_err(|_| "Dead startup plan registry is unavailable.".to_string())?;
    plans.retain(|_, stored| stored.expires_at > now);
    plans.insert(plan.plan_id.clone(), plan.clone());
    Ok(plan)
}

pub async fn execute_dead_startup_removal(
    app: crate::host::Host,
    state: &AppState,
    plan_id: String,
    confirmed_location: String,
) -> Result<crate::health::DeadStartupRemovalReport, String> {
    let _write = state.session_writes.begin()?;
    ensure_cleanup_enabled(state.read_only.load(Ordering::Relaxed))?;
    let quarantine_root = cleanup_quarantine_root(&app)?;

    let plan = {
        let mut plans = state
            .dead_startup_plans
            .lock()
            .map_err(|_| "Dead startup plan registry is unavailable.".to_string())?;
        plans.remove(plan_id.trim()).ok_or_else(|| {
            "Dead startup removal plan expired or not found. Please prepare again.".to_string()
        })?
    };

    let now = now_secs();
    if now > plan.expires_at {
        return Err("Dead startup removal plan has expired. Please prepare again.".into());
    }
    if plan.location.to_ascii_lowercase() != confirmed_location.trim().to_ascii_lowercase() {
        return Err("Confirmed startup location does not match the prepared removal plan.".into());
    }

    let plan_clone = plan.clone();
    let report = run_blocking("Remove dead startup entry", move || {
        crate::health::execute_dead_startup_removal(&plan_clone, &quarantine_root)
    })
    .await??;

    if let Ok(data_dir) = app_data_dir(&app) {
        let at = now_secs();
        let log = cleanup::CleanupLogEntry {
            id: format!("clean-dead-startup-{}-{at}", plan.plan_id),
            at,
            title: format!("Removed dead startup entry ({})", plan.name),
            targets: vec![format!("{}\\{}", plan.registry_key_path, plan.value_name)],
            bytes: 0,
            files: 0,
            quarantined: 0,
            skipped: 0,
            failed: 0,
            status: "completed".into(),
            detail: format!(
                "Created verified .reg backup at {}",
                report.registry_backup_path
            ),
        };
        let _ = cleanup::append_log(&data_dir, &log);
    }

    Ok(report)
}

pub fn search_index_status(state: &AppState) -> searchindex::SearchIndexStatus {
    state.search_index.status()
}

pub fn build_search_index(
    app: crate::host::Host,
    state: &AppState,
) -> Result<searchindex::SearchIndexStatus, String> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("The application data folder is unavailable: {error}"))?;
    state.search_index.start_build(directory)?;
    Ok(state.search_index.status())
}

pub fn cancel_search_index_build(
    state: &AppState,
) -> searchindex::SearchIndexStatus {
    state.search_index.cancel_build();
    state.search_index.status()
}

pub async fn query_search_index(
    state: &AppState,
    options: searchindex::SearchQueryOptions,
) -> Result<searchindex::SearchIndexPage, String> {
    let search = Arc::clone(&state.search_index);
    run_blocking("Search index query", move || search.query(&options)).await?
}

pub async fn export_search_results(
    state: &AppState,
    options: searchindex::SearchQueryOptions,
    format: String,
    destination: String,
    selected: Option<Vec<String>>,
) -> Result<searchindex::SearchExportReport, String> {
    let _write = state.session_writes.begin()?;
    let search = Arc::clone(&state.search_index);
    run_blocking("Search export", move || {
        search.export(&options, &format, &destination, selected.as_deref())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_exit_requires_inventory_verification() {
        let mut result = uninstall::UninstallExecutionResult {
            app_id: "fixture".into(),
            exit_code: Some(0),
            status: "completed".into(),
            restart_required: false,
            message: String::new(),
            elapsed_ms: 1,
        };
        let mut inventory = apps::AppInventory {
            apps: Vec::new(),
            warnings: vec!["access denied".into()],
        };
        reconcile_uninstall_result(&mut result, &inventory);
        assert_eq!(result.status, "remaining");
        result.status = "completed".into();
        inventory.warnings.clear();
        reconcile_uninstall_result(&mut result, &inventory);
        assert_eq!(result.status, "completed");
        assert!(result.message.contains("Residual files may remain"));
        result.restart_required = true;
        reconcile_uninstall_result(&mut result, &inventory);
        assert_eq!(result.status, "restart_required");
        result.status = "cancelled".into();
        reconcile_uninstall_result(&mut result, &inventory);
        assert_eq!(result.status, "cancelled");
    }

    #[test]
    fn missing_changed_or_protected_live_commands_are_rejected() {
        let mut app = apps::InstalledApp {
            id: "fixture".into(),
            name: "Fixture".into(),
            version: None,
            publisher: None,
            install_location: None,
            install_date: None,
            uninstall_string: Some("normal.exe".into()),
            quiet_uninstall_string: Some("quiet.exe /verysilent".into()),
            display_icon: None,
            estimated_size: None,
            hive: "user-64".into(),
            scope: "user".into(),
            architecture: "x64".into(),
            is_protected: false,
            source: "win32".into(),
            uninstall_support: "standard".into(),
            confidence: "confirmed".into(),
            detection_reason: None,
            registry_key_name: None,
        };
        assert!(live_uninstaller_matches(&app, "quiet.exe /verysilent"));
        assert!(live_uninstaller_matches(&app, "normal.exe"));
        assert!(!live_uninstaller_matches(&app, "changed.exe"));
        app.uninstall_string = None;
        assert!(!live_uninstaller_matches(&app, "normal.exe"));
        app.is_protected = true;
        assert!(!live_uninstaller_matches(&app, "quiet.exe /verysilent"));
        app.is_protected = false;
        app.source = "store".into();
        assert!(!live_uninstaller_matches(&app, "quiet.exe /verysilent"));
        let mut inventory = apps::AppInventory {
            apps: vec![app],
            warnings: Vec::new(),
        };
        assert!(verify_removed_app("fixture", &inventory).is_err());
        inventory.apps.clear();
        assert!(verify_removed_app("fixture", &inventory).is_ok());
        inventory.warnings.push("incomplete inventory".into());
        assert!(verify_removed_app("fixture", &inventory).is_err());
    }

    #[test]
    fn remnant_quarantine_requires_reviewed_filesystem_ids_and_selected_local_drive() {
        let dir = temp_dir();
        let path = dir.to_string_lossy().into_owned();
        let drive = path
            .chars()
            .next()
            .unwrap()
            .to_ascii_uppercase()
            .to_string();
        let local = vec![volumes::VolumeInfo {
            mount: format!("{drive}:\\"),
            label: String::new(),
            file_system: "NTFS".into(),
            total: 0,
            free: 0,
            kind: "fixed".into(),
        }];
        let mut plan = leftovers::StoredLeftoverPlan {
            plan_id: "fixture".into(),
            app_id: "app".into(),
            app_name: "Fixture".into(),
            expires_at: u64::MAX,
            candidates: vec![leftovers::LeftoverCandidate {
                id: "cand-0".into(),
                kind: "directory".into(),
                path,
                confidence: "medium".into(),
                risk: "safe".into(),
                reason: "Retained application metadata".into(),
                size: 0,
                file_count: 0,
                selected: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        let selected = vec!["cand-0".into()];
        let specs = remnant_cleanup_specs(&plan, &selected, &[drive.clone()], &local).unwrap();
        assert_eq!(specs[0].risk, "caution");
        assert!(
            remnant_cleanup_specs(&plan, &["forged".into()], &[drive.clone()], &local).is_err()
        );
        assert!(remnant_cleanup_specs(&plan, &selected, &[], &local).is_err());
        plan.candidates[0].kind = "registry_key".into();
        assert!(remnant_cleanup_specs(&plan, &selected, &[drive.clone()], &local).is_err());
        plan.candidates[0].kind = "directory".into();
        plan.candidates[0].risk = "protected".into();
        assert!(remnant_cleanup_specs(&plan, &selected, &[drive], &local).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cyron-commands-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp directory");
        dir
    }

    #[test]
    fn rejects_empty_and_relative_paths() {
        assert!(validate_existing("   ").is_err());
        assert!(validate_existing("relative\\folder").is_err());
    }

    #[test]
    fn rejects_missing_paths() {
        let missing = std::env::temp_dir().join("cyron-definitely-missing-folder-xyz");
        assert!(validate_existing(&missing.to_string_lossy()).is_err());
    }

    #[test]
    fn accepts_an_existing_folder() {
        let dir = temp_dir();
        let validated = validate_directory(&dir.to_string_lossy()).expect("existing folder");
        assert!(validated.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_a_file_as_scan_root() {
        let dir = temp_dir();
        let file = dir.join("note.txt");
        std::fs::write(&file, "hello").expect("write file");
        assert!(validate_directory(&file.to_string_lossy()).is_err());
        assert!(validate_existing(&file.to_string_lossy()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_ids_are_restricted() {
        assert_eq!(
            validate_job_id(" 6f1c2b7e-3d5a-4b6e-9f00-123456789abc ")
                .unwrap()
                .len(),
            36
        );
        assert!(validate_job_id("").is_err());
        assert!(validate_job_id("scan/one").is_err());
        assert!(validate_job_id(&"a".repeat(65)).is_err());
    }

    #[test]
    fn duplicate_job_ids_do_not_replace_the_cancellable_scan() {
        let registry = std::sync::Mutex::new(std::collections::HashMap::new());
        let original = Arc::new(AtomicBool::new(false));
        let replacement = Arc::new(AtomicBool::new(false));

        register_scan(&registry, "same-job", Arc::clone(&original), "duplicate")
            .expect("first job registers");
        let error = register_scan(&registry, "same-job", Arc::clone(&replacement), "duplicate")
            .expect_err("duplicate job id must be rejected");

        assert!(error.contains("already running"));
        let scans = registry.lock().expect("registry lock");
        assert!(Arc::ptr_eq(
            scans.get("same-job").expect("original remains"),
            &original
        ));
        assert!(!replacement.load(Ordering::Relaxed));
    }

    #[test]
    fn scan_history_ids_never_collide_within_a_process() {
        let first = scan_history_id(1_700_000_000, 0);
        let second = scan_history_id(1_700_000_000, 0);
        assert_ne!(first, second);
        assert!(first.starts_with("scan-1700000000-0-"));
    }

    #[test]
    fn byte_formatting_is_readable() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(1024), "1.00 KB");
        assert_eq!(human_bytes(12_345_678), "11.8 MB");
    }

    /* ------------------------------------------------------- cleanup layer */

    fn spec(id: &str) -> cleanup::CleanupSpec {
        cleanup::CleanupSpec {
            id: id.into(),
            tool: "Tool".into(),
            label: "Cache".into(),
            risk: "safe".into(),
            category: "ide".into(),
            note: "A disposable cache used only by tests.".into(),
            impact: "Regenerated automatically.".into(),
            path: std::env::temp_dir(),
        }
    }

    fn plan(specs: Vec<cleanup::CleanupSpec>, expires_at: u64) -> cleanup::CleanupPlan {
        cleanup::CleanupPlan {
            plan_id: "plan-1".into(),
            expected_files: 1,
            expected_bytes: 1,
            specs,
            expires_at,
            read_only: false,
            exclusions: Vec::new(),
            snapshot_paths: HashMap::new(),
            source_app_id: None,
        }
    }

    fn report() -> cleanup::CleanupReport {
        cleanup::CleanupReport {
            run_id: "cleanup-1".into(),
            plan_id: "plan-1".into(),
            bytes: 2048,
            space_moved: 2048,
            space_freed: 0,
            files: 2,
            dirs_removed: 1,
            quarantined: 2,
            skipped: 1,
            failed: 0,
            items: vec![cleanup::CleanupItemResult {
                target_id: "npm-cache".into(),
                path: "C:\\cache\\file".into(),
                bytes: 2048,
                status: "quarantined".into(),
                reason: None,
                quarantine_path: Some("C:\\quarantine\\1-file".into()),
            }],
            errors: Vec::new(),
            elapsed_ms: 12,
            cancelled: false,
            quarantine_dir: Some("C:\\quarantine\\cleanup-1".into()),
            purge_at: 0,
        }
    }

    #[test]
    fn cleanup_target_ids_are_validated_and_deduped() {
        let ids = validate_target_ids(vec![
            " npm-cache ".into(),
            "npm-cache".into(),
            "user-temp".into(),
        ])
        .expect("valid ids");
        assert_eq!(ids, ["npm-cache", "user-temp"]);
    }

    #[test]
    fn cleanup_target_ids_reject_traversal_and_empty_lists() {
        assert!(validate_target_ids(Vec::new()).is_err());
        assert!(validate_target_ids(vec![" ".into()]).is_err());
        assert!(validate_target_ids(vec!["..\\Windows".into()]).is_err());
        assert!(validate_target_ids(vec!["C:\\Windows".into()]).is_err());
        assert!(validate_target_ids(vec!["a".repeat(65)]).is_err());
        let too_many: Vec<String> = (0..65).map(|index| format!("target-{index}")).collect();
        assert!(validate_target_ids(too_many).is_err());
    }

    #[test]
    fn read_only_mode_blocks_cleaning() {
        let error = ensure_cleanup_enabled(true).expect_err("read-only must refuse");
        assert!(error.contains("Read-only mode"), "{error}");
        assert!(ensure_cleanup_enabled(false).is_ok());
    }

    #[test]
    fn expired_plans_are_swept_and_cannot_be_reused() {
        let registry = std::sync::Mutex::new(HashMap::new());
        registry
            .lock()
            .expect("registry")
            .insert("plan-1".into(), plan(vec![spec("npm-cache")], 100));

        let error = take_plan(&registry, "plan-1", 101).expect_err("expired plan");
        assert!(error.contains("expired"), "{error}");
        assert!(registry.lock().expect("registry").is_empty());

        registry
            .lock()
            .expect("registry")
            .insert("plan-2".into(), plan(vec![spec("npm-cache")], 500));
        assert!(take_plan(&registry, "plan-2", 200).is_ok());
        assert!(
            take_plan(&registry, "plan-2", 200).is_err(),
            "a plan is single use"
        );
    }

    #[test]
    fn selection_must_match_the_previewed_plan() {
        let planned = plan(vec![spec("npm-cache"), spec("user-temp")], 100);
        assert!(check_plan_selection(&planned, &["user-temp".into(), "npm-cache".into()]).is_ok());
        let error = check_plan_selection(&planned, &["npm-cache".into()])
            .expect_err("a shortened selection must be rejected");
        assert!(error.contains("selection changed"), "{error}");
        assert!(check_plan_selection(&planned, &["npm-cache".into(), "wsl".into()]).is_err());
    }

    #[test]
    fn a_cleanup_run_id_cannot_be_reused_while_running() {
        let registry = std::sync::Mutex::new(HashMap::new());
        let original = Arc::new(AtomicBool::new(false));
        let replacement = Arc::new(AtomicBool::new(false));
        register_scan(&registry, "cleanup-run", Arc::clone(&original), "cleanup")
            .expect("first run registers");
        let error = register_scan(
            &registry,
            "cleanup-run",
            Arc::clone(&replacement),
            "cleanup",
        )
        .expect_err("duplicate run id");
        assert!(error.contains("already running"), "{error}");
        assert!(!replacement.load(Ordering::Relaxed));
    }

    #[test]
    fn cleanup_log_and_history_keep_the_report_numbers() {
        let report = report();
        assert_eq!(cleanup_status(&report), "completed");

        let log = cleanup_log_entry(&report, 1_700_000_000);
        assert_eq!(log.targets, ["npm-cache"]);
        assert_eq!(log.bytes, 2048);
        assert_eq!(log.files, 2);
        assert_eq!(log.quarantined, 2);
        assert_eq!(log.skipped, 1);
        assert_eq!(log.status, "completed");

        let history = cleanup_history_entry(&log);
        assert_eq!(history.kind, "cleanup");
        assert_eq!(history.status, "completed");
        assert_eq!(history.bytes, 2048);
        assert_eq!(history.items, 2);
    }

    #[test]
    fn cancelled_and_failed_cleanups_get_honest_statuses() {
        let mut cancelled = report();
        cancelled.quarantined = 0;
        cancelled.files = 0;
        cancelled.cancelled = true;
        assert_eq!(cleanup_status(&cancelled), "cancelled");

        let mut partial = report();
        partial.cancelled = true;
        assert_eq!(cleanup_status(&partial), "partial");

        let mut failed = report();
        failed.quarantined = 0;
        failed.files = 0;
        failed.failed = 3;
        assert_eq!(cleanup_status(&failed), "failed");

        let mut partly_failed = report();
        partly_failed.failed = 1;
        assert_eq!(cleanup_status(&partly_failed), "partial");
        assert_eq!(
            cleanup_history_entry(&cleanup_log_entry(&failed, 1)).status,
            "failed"
        );
    }

    #[test]
    fn failed_cleanup_logs_stay_visible() {
        let log = failed_cleanup_log("cleanup-9", vec!["npm-cache".into()], "disk full", 5);
        assert_eq!(log.status, "failed");
        assert!(log.detail.contains("disk full"));
        assert_eq!(cleanup_history_entry(&log).status, "failed");
    }

    #[test]
    fn cleanup_record_ids_are_restricted() {
        assert!(validate_cleanup_record_id("cleanup-1700000000-1-0").is_ok());
        assert!(validate_cleanup_record_id("..\\secrets").is_err());
        assert!(validate_cleanup_record_id("").is_err());
    }

    #[test]
    fn inspect_cleanable_directory_identifies_unrecognized_folders() {
        let dir = temp_dir();
        let inspection = inspect_cleanable_directory(dir.to_string_lossy().to_string())
            .expect("inspection succeeds");
        assert!(!inspection.is_recognized);
        assert!(!inspection.is_cleanable);
        assert_eq!(inspection.expected_reclaimable_bytes, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_cleanup_providers_returns_valid_catalog() {
        let providers = list_cleanup_providers().expect("returns providers");
        assert!(!providers.is_empty());
        assert!(providers.iter().any(|p| p.id == "npm-cache"));
        assert!(providers.iter().any(|p| p.id == "claude-code-projects"));
    }
}
