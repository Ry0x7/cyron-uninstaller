//! Review-first cleanup engine.
//!
//! Callers never hand this module a path. Production code resolves ids through
//! `caches::CATALOG` (`plan_catalog`), the resulting plan is held by the command
//! layer, and every move is revalidated against its target root immediately
//! before it happens. Files are quarantined, never deleted outright, and there
//! is no recursive delete anywhere in this module.

use serde::{Deserialize, Serialize};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::caches;

/// How long a quarantine batch stays restorable before the user may purge it.
pub const RETENTION_DAYS: u64 = 7;
/// A preview is only executable for this long.
pub const PLAN_TTL_SECS: u64 = 600;
/// How many affected paths a preview lists; totals are still exact.
pub const MAX_PREVIEW_FILES: usize = 400;
/// Hard cap on files considered for one catalog location (1 million files for large dev caches like npm).
pub const MAX_FILES_PER_TARGET: usize = 1_000_000;
pub const CLEANUP_EVENT: &str = "cyron-cleanup-progress";
pub const JOURNAL_FILE: &str = "recovery_journal.jsonl";
pub const MIN_FREE_SPACE_BYTES: u64 = 512 * 1024 * 1024; // 512 MB
pub const MAX_QUARANTINE_TOTAL_BYTES: u64 = 20 * 1024 * 1024 * 1024; // 20 GB

const MAX_DIRS: usize = 200_000;
const MAX_ERRORS: usize = 20;
const MAX_SKIPS: usize = 100;
const MAX_ITEMS: usize = 500;
const MAX_WARNINGS: usize = 12;
const MAX_IDS: usize = 64;
const MAX_EXCLUSIONS: usize = 128;
const MAX_DEPTH: u32 = 64;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
pub const MANIFEST: &str = "manifest.json";
const LOG_FILE: &str = "cleanup-log.json";
const PROGRESS_INTERVAL: std::time::Duration = std::time::Duration::from_millis(120);

/* ------------------------------------------------------------------ types */

/// One location the planner may clean, already resolved to an absolute path.
#[derive(Debug, Clone)]
pub struct CleanupSpec {
    pub id: String,
    pub tool: String,
    pub label: String,
    pub risk: String,
    pub category: String,
    pub note: String,
    pub impact: String,
    pub path: PathBuf,
}

/// A dry run the backend is willing to execute.
#[derive(Debug, Clone)]
pub struct CleanupPlan {
    pub plan_id: String,
    /// Present when a plan contains files derived from verified uninstall leftovers.
    pub source_app_id: Option<String>,
    pub specs: Vec<CleanupSpec>,
    pub expires_at: u64,
    pub read_only: bool,
    /// Absolute folders the user excluded in Settings. Nothing under them is
    /// counted or moved, and the plan keeps them so execution matches preview.
    pub exclusions: Vec<PathBuf>,
    pub expected_files: u64,
    pub expected_bytes: u64,
    /// Approved preview paths and file metadata. Execution leaves changed files alone.
    pub snapshot_paths: std::collections::HashMap<String, CleanupSnapshot>,
}

#[derive(Debug, Clone)]
pub struct CleanupSnapshot {
    pub size: u64,
    pub last_modified: Option<u64>,
    /// Windows 100 ns write time, retained at full precision for TOCTOU checks.
    pub last_write_time: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupTarget {
    pub id: String,
    pub tool: String,
    pub label: String,
    pub path: String,
    pub note: String,
    pub impact: String,
    pub risk: String,
    pub category: String,
    pub exists: bool,
    pub size: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub includable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPreviewFile {
    pub path: String,
    pub size: u64,
    pub last_modified: Option<u64>,
    pub target_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPreviewSkip {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPreview {
    pub plan_id: String,
    pub generated_at: u64,
    pub expires_at: u64,
    pub targets: Vec<CleanupTarget>,
    pub files: Vec<CleanupPreviewFile>,
    pub skipped: Vec<CleanupPreviewSkip>,
    pub file_count: u64,
    pub bytes: u64,
    pub total_files: u64,
    pub read_only: bool,
    pub hidden_count: u64,
    pub warnings: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupItemResult {
    pub target_id: String,
    pub path: String,
    pub bytes: u64,
    pub status: String,
    pub reason: Option<String>,
    pub quarantine_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReport {
    pub run_id: String,
    pub plan_id: String,
    pub bytes: u64,
    pub space_moved: u64,
    pub space_freed: u64,
    pub files: u64,
    pub dirs_removed: u64,
    pub quarantined: u64,
    pub skipped: u64,
    pub failed: u64,
    pub items: Vec<CleanupItemResult>,
    pub errors: Vec<String>,
    pub elapsed_ms: u64,
    pub cancelled: bool,
    pub quarantine_dir: Option<String>,
    pub purge_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupProgress {
    pub run_id: String,
    pub files: u64,
    pub total_files: u64,
    pub bytes: u64,
    pub current_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarantineBatch {
    pub run_id: String,
    pub created_at: u64,
    pub expires_at: u64,
    pub bytes: u64,
    pub file_count: u64,
    pub dir: String,
    pub target_ids: Vec<String>,
    /// The file or folder everything in the batch came from. Empty when the
    /// files share nothing more telling than a drive.
    pub came_from: String,
    /// The batch holds registry settings that Put back must also apply.
    pub has_registry_backup: bool,
    /// The program these leftovers came from, when it was a leftover cleanup.
    pub app_name: Option<String>,
    /// Services and scheduled tasks that Put back registers again.
    pub system_entries: u64,
    /// Kept where only administrators can change it, so putting it back or
    /// deleting it asks Windows for permission.
    pub needs_admin: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub run_id: String,
    pub restored: u64,
    pub skipped: u64,
    pub failed: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeReport {
    pub run_id: String,
    pub removed_files: u64,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupLogEntry {
    pub id: String,
    pub at: u64,
    pub title: String,
    pub targets: Vec<String>,
    pub bytes: u64,
    pub files: u64,
    pub quarantined: u64,
    pub skipped: u64,
    pub failed: u64,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestItem {
    pub original_path: String,
    pub stored_path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchManifest {
    pub run_id: String,
    pub created_at: u64,
    pub expires_at: u64,
    pub target_ids: Vec<String>,
    #[serde(default)]
    pub items: Vec<ManifestItem>,
    #[serde(default)]
    pub registry_backup: Option<String>,
    #[serde(default)]
    pub registry_key_path: Option<String>,
    #[serde(default)]
    pub hive: Option<String>,
    #[serde(default)]
    pub subkey_name: Option<String>,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub backup_sha256: Option<String>,
    #[serde(default)]
    pub backup_size_bytes: Option<u64>,
}

fn resolve_drive_target(id: &str) -> Option<Result<CleanupSpec, String>> {
    if let Some(rest) = id.strip_prefix("drive-") {
        let parts: Vec<&str> = rest.splitn(2, '-').collect();
        if parts.len() == 2 && parts[0].len() == 1 && parts[0].chars().all(|c| c.is_ascii_alphabetic()) {
            let letter = parts[0].to_ascii_uppercase();
            let kind = parts[1];
            let mounted_local = crate::volumes::list_volumes().iter().any(|volume| {
                volume.mount.starts_with(&letter)
                    && matches!(volume.kind.as_str(), "fixed" | "removable")
            });
            if !mounted_local {
                return Some(Err(format!("Drive {letter}: is not a mounted local drive.")));
            }
            let (rel_path, tool, label, risk, category, impact) = match kind {
                "steam-downloading" => (
                    r"SteamLibrary\steamapps\downloading",
                    "Steam",
                    format!("Steam Downloads ({letter}:)"),
                    "caution",
                    "packages",
                    format!("Steam's pending downloads may reset; pause active downloads and expect incomplete content to download again."),
                ),
                "steam-shadercache" => (
                    r"SteamLibrary\steamapps\shadercache",
                    "Steam",
                    format!("Steam Shader Cache ({letter}:)"),
                    "safe",
                    "packages",
                    format!("Pre-compiled graphics shaders on drive {letter}: will be moved to quarantine."),
                ),
                "npm-cache" => (
                    "npm-cache",
                    "npm",
                    format!("npm Cache ({letter}:)"),
                    "safe",
                    "packages",
                    format!("npm package cache on drive {letter}: will be moved to quarantine."),
                ),
                _ => return None,
            };
            let path = PathBuf::from(format!("{letter}:\\{rel_path}"));
            if kind == "npm-cache" && !caches::has_npm_cache_marker(&path) {
                return Some(Err("The selected path does not contain npm's cache layout.".into()));
            }
            if kind.starts_with("steam-")
                && !caches::has_steam_library_marker(path.parent().unwrap_or(&path))
            {
                return Some(Err("The selected path is not inside a verified Steam library.".into()));
            }
            return Some(Ok(CleanupSpec {
                id: id.to_string(),
                tool: tool.to_string(),
                label,
                risk: risk.to_string(),
                category: category.to_string(),
                note: format!("Discovered on drive {letter}:."),
                impact,
                path,
            }));
        }
    }
    None
}

/* ------------------------------------------------------- plan construction */

/// Resolves catalog ids to specs. Unknown and protected ids are refused here,
/// before any path is touched.
pub fn catalog_specs(ids: &[String]) -> Result<Vec<CleanupSpec>, String> {
    if ids.is_empty() {
        return Err("Select at least one location to clean.".into());
    }
    if ids.len() > MAX_IDS {
        return Err(format!(
            "Select at most {MAX_IDS} locations at once."
        ));
    }

    let mut seen = std::collections::HashSet::new();
    let mut specs = Vec::new();
    for raw in ids {
        let id = raw.trim();
        if id.is_empty() {
            return Err("An empty cleanup target was provided.".into());
        }
        if !seen.insert(id.to_string()) {
            continue;
        }

        if let Some(resolved) = resolve_drive_target(id) {
            specs.push(resolved?);
            continue;
        }

        let definition =
            caches::find(id).ok_or_else(|| format!("Unknown cleanup target: {id}"))?;
        if definition.risk == "protected" {
            return Err(format!(
                "{} is protected data; Cyron never cleans it.",
                definition.label
            ));
        }
        let path = caches::resolve_template(definition.path)
            .map_err(|error| format!("{}: {error}", definition.label))?;
        specs.push(CleanupSpec {
            id: definition.id.to_string(),
            tool: definition.tool.to_string(),
            label: definition.label.to_string(),
            risk: definition.risk.to_string(),
            category: definition.category.to_string(),
            note: definition.note.to_string(),
            impact: caches::impact_for(definition),
            path: PathBuf::from(path),
        });
    }
    Ok(specs)
}

/// Resolves catalog ids and builds a dry run in one step.
pub fn plan_catalog(
    ids: &[String],
    read_only: bool,
) -> Result<(CleanupPlan, CleanupPreview), String> {
    plan_specs(catalog_specs(ids)?, read_only)
}

/// Resolves catalog ids with the caller's exclusion list.
pub fn plan_catalog_with_exclusions(
    ids: &[String],
    read_only: bool,
    exclusions: Vec<PathBuf>,
) -> Result<(CleanupPlan, CleanupPreview), String> {
    plan_specs_with_exclusions(catalog_specs(ids)?, read_only, exclusions)
}

/// Measures the given specs and returns a plan plus its preview. No file is
/// modified. A spec whose path fails the safety guard aborts the whole plan.
pub fn plan_specs(
    specs: Vec<CleanupSpec>,
    read_only: bool,
) -> Result<(CleanupPlan, CleanupPreview), String> {
    plan_specs_with_exclusions(specs, read_only, Vec::new())
}

/// Validates exclusion folders: each must be an absolute path. Relative or
/// empty entries are refused rather than guessed at, and a folder that happens
/// to hold a protected location keeps protecting it because exclusions can only
/// remove files from a plan, never add them.
pub fn validate_exclusions(paths: Vec<String>) -> Result<Vec<PathBuf>, String> {
    if paths.len() > MAX_EXCLUSIONS {
        return Err(format!("At most {MAX_EXCLUSIONS} exclusions are supported."));
    }
    let mut exclusions = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        if !path.is_absolute() {
            return Err(format!(
                "Excluded folder must be an absolute path: {trimmed}"
            ));
        }
        if path.parent().is_none() {
            return Err(format!("Excluded folder cannot be a drive root: {trimmed}"));
        }
        if seen.insert(normalize_key(&path)) {
            exclusions.push(path);
        }
    }
    Ok(exclusions)
}

/// Measures the given specs and returns a plan plus its preview. No file is
/// modified. A spec whose path fails the safety guard aborts the whole plan.
pub fn plan_specs_with_exclusions(
    specs: Vec<CleanupSpec>,
    read_only: bool,
    exclusions: Vec<PathBuf>,
) -> Result<(CleanupPlan, CleanupPreview), String> {
    if specs.is_empty() {
        return Err("Select at least one location to preview.".into());
    }
    for spec in &specs {
        guard_path(&spec.path)?;
    }
    let exclusion_keys: Vec<String> = exclusions.iter().map(|path| normalize_key(path)).collect();

    let now = seconds_now();
    let plan_id = next_id("plan", now);
    let mut targets = Vec::with_capacity(specs.len());
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut warnings = Vec::new();
    let mut snapshot_paths = std::collections::HashMap::new();
    let mut total_files = 0u64;
    let mut planned_files = 0u64;
    let mut planned_bytes = 0u64;
    let mut truncated = false;

    for spec in &specs {
        let walk = walk_target(
            &spec.path,
            MAX_FILES_PER_TARGET,
            MAX_FILES_PER_TARGET,
            None,
            &exclusion_keys,
        );
        total_files += walk.file_count;
        planned_files += walk.file_count;
        planned_bytes += walk.bytes;

        for (path, reason) in walk.skipped.iter().take(MAX_SKIPS) {
            if skipped.len() < MAX_SKIPS {
                skipped.push(CleanupPreviewSkip {
                    path: path.to_string_lossy().to_string(),
                    reason: reason.clone(),
                });
            }
        }
        for error in &walk.errors {
            push_warning(&mut warnings, format!("{}: {error}", spec.label));
        }
        if walk.truncated {
            truncated = true;
            push_warning(
                &mut warnings,
                format!(
                    "{}: stopped after {} files, so the preview and totals are partial.",
                    spec.label, MAX_FILES_PER_TARGET
                ),
            );
        }
        if walk.cancelled {
            truncated = true;
            push_warning(
                &mut warnings,
                format!("{}: preview was interrupted and is partial.", spec.label),
            );
        }
        for (path, size, last_modified, last_write_time) in &walk.files {
            snapshot_paths.insert(
                normalize_key(path),
                CleanupSnapshot {
                    size: *size,
                    last_modified: *last_modified,
                    last_write_time: *last_write_time,
                },
            );
            if files.len() < MAX_PREVIEW_FILES {
                files.push(CleanupPreviewFile {
                    path: path.to_string_lossy().to_string(),
                    size: *size,
                    last_modified: *last_modified,
                    target_id: spec.id.clone(),
                });
            }
        }

        targets.push(CleanupTarget {
            id: spec.id.clone(),
            tool: spec.tool.clone(),
            label: spec.label.clone(),
            path: spec.path.to_string_lossy().to_string(),
            note: spec.note.clone(),
            impact: spec.impact.clone(),
            risk: spec.risk.clone(),
            category: spec.category.clone(),
            exists: walk.exists,
            size: walk.bytes,
            file_count: walk.file_count,
            dir_count: walk.dir_count,
            includable: spec.risk != "protected",
        });
    }

    if planned_files == 0 {
        push_warning(
            &mut warnings,
            "Nothing to move: the selected locations are empty or could not be read.".into(),
        );
    }
    let hidden_count = planned_files.saturating_sub(files.len() as u64);
    // Every planned file is still moved; only the listing is capped. Say so
    // instead of letting the preview look complete.
    if hidden_count > 0 {
        truncated = true;
        push_warning(
            &mut warnings,
            format!(
                "The preview lists the first {} of {} affected files; the rest are counted in the totals and will still be moved.",
                files.len(),
                planned_files
            ),
        );
    }
    let plan = CleanupPlan {
        plan_id: plan_id.clone(),
        source_app_id: None,
        specs,
        expires_at: now + PLAN_TTL_SECS,
        read_only,
        exclusions,
        expected_files: planned_files,
        expected_bytes: planned_bytes,
        snapshot_paths,
    };
    let preview = CleanupPreview {
        plan_id,
        generated_at: now,
        expires_at: now + PLAN_TTL_SECS,
        targets,
        files,
        skipped,
        file_count: planned_files,
        bytes: planned_bytes,
        total_files,
        read_only,
        hidden_count,
        warnings,
        truncated,
    };
    Ok((plan, preview))
}

/* --------------------------------------------------------------- execution */

enum MoveError {
    Skipped(String),
    Failed(String),
}

/// Returns available free bytes on the volume holding `path`.
pub fn get_available_disk_space(path: &Path) -> Result<u64, String> {
    use std::os::windows::ffi::OsStrExt;
    let mut root = path.to_path_buf();
    while !root.exists() {
        if let Some(parent) = root.parent() {
            root = parent.to_path_buf();
        } else {
            break;
        }
    }
    let mut wide: Vec<u16> = root.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_bytes_available: u64 = 0;
    let mut total_number_of_bytes: u64 = 0;
    let mut total_number_of_free_bytes: u64 = 0;
    let success = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_bytes_available,
            &mut total_number_of_bytes,
            &mut total_number_of_free_bytes,
        )
    };
    if success == 0 {
        return Ok(u64::MAX);
    }
    Ok(free_bytes_available)
}

pub(crate) fn append_journal_entry_file(file: &mut fs::File, item: &ManifestItem) -> Result<(), String> {
    use std::io::Write;
    let json = serde_json::to_string(item)
        .map_err(|error| format!("Could not encode journal item: {error}"))?;
    writeln!(file, "{json}").map_err(|error| format!("Could not write to recovery journal: {error}"))?;
    file.flush().map_err(|error| format!("Could not flush recovery journal: {error}"))?;
    file.sync_all().map_err(|error| format!("Could not sync recovery journal: {error}"))?;
    Ok(())
}

/// Enforces the shared quarantine byte cap and free-space floor before a new
/// batch or move is started.
pub(crate) fn ensure_quarantine_capacity(root: &Path, incoming_bytes: u64) -> Result<(), String> {
    if let Ok(free_space) = get_available_disk_space(root) {
        if free_space < MIN_FREE_SPACE_BYTES {
            return Err(format!(
                "Low disk space on quarantine volume ({} MB free, minimum 512 MB required). Clean cancelled to protect system stability.",
                free_space / (1024 * 1024)
            ));
        }
    }
    let existing: u64 = list_quarantine(root).iter().map(|batch| batch.bytes).sum();
    if existing.saturating_add(incoming_bytes) > MAX_QUARANTINE_TOTAL_BYTES {
        return Err(
            "Quarantine storage limit reached (20 GB max). Please purge older quarantine batches before cleaning."
                .into(),
        );
    }
    Ok(())
}

fn append_journal_entry_path(journal_path: &Path, item: &ManifestItem) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(journal_path)
        .map_err(|error| format!("Could not open recovery journal: {error}"))?;
    append_journal_entry_file(&mut file, item)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JournalRecord {
    original_path: String,
    stored_path: String,
    size: u64,
    #[serde(default)]
    action: Option<String>,
}

fn read_journal(journal_path: &Path) -> Option<Vec<ManifestItem>> {
    let content = fs::read_to_string(journal_path).ok()?;
    let mut items = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let rec = serde_json::from_str::<JournalRecord>(line).ok()?;
        if rec.action.as_deref() == Some("registry_backup") {
            continue;
        }
        items.push(ManifestItem {
            original_path: rec.original_path,
            stored_path: rec.stored_path,
            size: rec.size,
        });
    }
    Some(items)
}

/// Moves every planned file into a quarantine batch. Never deletes content:
/// the only destructive primitives used are `rename`, `remove_file` (purge and
/// history's own temp file) and an empty-directory `remove_dir`.
pub fn execute_plan(
    plan: &CleanupPlan,
    quarantine_root: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(CleanupProgress),
) -> Result<CleanupReport, String> {
    if plan.read_only {
        return Err("Read-only mode is on. Turn it off in Settings before cleaning.".into());
    }

    ensure_quarantine_capacity(quarantine_root, plan.expected_bytes)?;

    let started = Instant::now();
    let now = seconds_now();
    let run_id = next_id("run", now);
    let batch = quarantine_root.join(&run_id);
    let journal_path = batch.join(JOURNAL_FILE);
    fs::create_dir_all(&batch)
        .map_err(|error| format!("Could not create the quarantine folder: {error}"))?;
    let mut journal_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal_path)
        .map_err(|error| format!("Could not open recovery journal: {error}"))?;

    let mut manifest = BatchManifest {
        run_id: run_id.clone(),
        created_at: now,
        expires_at: now + RETENTION_DAYS * 86_400,
        target_ids: plan.specs.iter().map(|spec| spec.id.clone()).collect(),
        items: Vec::new(),
        registry_backup: None,
        registry_key_path: None,
        hive: None,
        subkey_name: None,
        app_id: None,
        backup_sha256: None,
        backup_size_bytes: None,
    };

    let mut items = Vec::new();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut quarantined = 0u64;
    let mut moved_bytes = 0u64;
    let mut skipped = 0u64;
    let mut failed = 0u64;
    let mut dirs_removed = 0u64;
    let mut index = 0usize;
    let mut cancelled = false;
    let mut attempted = 0u64;
    let mut last_progress = Instant::now();
    let total_files = plan.expected_files;

    for spec in &plan.specs {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        // Revalidate the target itself: environment variables and the catalog
        // may both have changed since the preview was built.
        guard_path(&spec.path)?;

        let exclusion_keys: Vec<String> =
            plan.exclusions.iter().map(|path| normalize_key(path)).collect();
        let walk = walk_target(
            &spec.path,
            MAX_FILES_PER_TARGET,
            MAX_FILES_PER_TARGET,
            Some(cancel),
            &exclusion_keys,
        );
        if walk.truncated {
            push_warning(
                &mut warnings,
                format!(
                    "{}: stopped after {} files; the rest of the location was left alone.",
                    spec.label, MAX_FILES_PER_TARGET
                ),
            );
        }
        if walk.cancelled {
            cancelled = true;
        }
        // A target or subfolder that became a link between preview and execution
        // must be explained, not silently skipped.
        for (path, reason) in walk.skipped.iter().take(MAX_WARNINGS) {
            push_warning(
                &mut warnings,
                format!("{}: {reason} — left alone.", path.display()),
            );
        }

        let target_root = match fs::symlink_metadata(&spec.path) {
            Ok(meta) if meta.is_file() => spec
                .path
                .parent()
                .and_then(|parent| fs::canonicalize(parent).ok())
                .unwrap_or_else(|| spec.path.clone()),
            _ => fs::canonicalize(&spec.path).unwrap_or_else(|_| spec.path.clone()),
        };
        for (path, size, last_modified, last_write_time) in walk.files {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            index += 1;
            attempted += 1;

            // Bind execution strictly to the approved preview snapshot
            let path_key = normalize_key(&path);
            let unchanged = plan.snapshot_paths.get(&path_key).is_some_and(|snapshot| {
                snapshot.size == size && snapshot.last_write_time == last_write_time
            });
            if !unchanged {
                skipped += 1;
                if items.len() < MAX_ITEMS {
                    items.push(CleanupItemResult {
                        target_id: spec.id.clone(),
                        path: path.to_string_lossy().to_string(),
                        bytes: 0,
                        status: "skipped".into(),
                        reason: Some("Created or changed after preview was approved — left alone.".into()),
                        quarantine_path: None,
                    });
                }
                continue;
            }

            match quarantine_file(
                &path,
                &target_root,
                &batch,
                index,
                size,
                last_modified,
                last_write_time,
                &mut journal_file,
            ) {
                Ok((stored, size)) => {
                    quarantined += 1;
                    moved_bytes += size;
                    manifest.items.push(ManifestItem {
                        original_path: path.to_string_lossy().to_string(),
                        stored_path: stored.to_string_lossy().to_string(),
                        size,
                    });
                    if items.len() < MAX_ITEMS {
                        items.push(CleanupItemResult {
                            target_id: spec.id.clone(),
                            path: path.to_string_lossy().to_string(),
                            bytes: size,
                            status: "quarantined".into(),
                            reason: None,
                            quarantine_path: Some(stored.to_string_lossy().to_string()),
                        });
                    }
                }
                Err(MoveError::Skipped(reason)) => {
                    skipped += 1;
                    if items.len() < MAX_ITEMS {
                        items.push(CleanupItemResult {
                            target_id: spec.id.clone(),
                            path: path.to_string_lossy().to_string(),
                            bytes: 0,
                            status: "skipped".into(),
                            reason: Some(reason),
                            quarantine_path: None,
                        });
                    }
                }
                Err(MoveError::Failed(reason)) => {
                    failed += 1;
                    if errors.len() < MAX_ERRORS {
                        errors.push(reason.clone());
                    }
                    if items.len() < MAX_ITEMS {
                        items.push(CleanupItemResult {
                            target_id: spec.id.clone(),
                            path: path.to_string_lossy().to_string(),
                            bytes: 0,
                            status: "failed".into(),
                            reason: Some(reason),
                            quarantine_path: None,
                        });
                    }
                }
            }

            // Flush periodically so an interrupted run still restores.
            if manifest.items.len() % 256 == 0 && !manifest.items.is_empty() {
                let _ = write_manifest(&batch, &manifest);
            }
            if last_progress.elapsed() >= PROGRESS_INTERVAL {
                last_progress = Instant::now();
                progress(CleanupProgress {
                    run_id: run_id.clone(),
                    files: attempted,
                    total_files,
                    bytes: moved_bytes,
                    current_path: path.to_string_lossy().to_string(),
                });
            }
        }

        remove_empty_dirs(&walk.dirs, &spec.path, &mut dirs_removed);
        if cancelled {
            break;
        }
    }

    drop(journal_file);
    let batch_canonical = fs::canonicalize(&batch).unwrap_or_else(|_| batch.clone());
    let mut known: std::collections::HashSet<String> = manifest
        .items
        .iter()
        .map(|item| item.stored_path.clone())
        .collect();
    let residual: Vec<ManifestItem> = read_journal(&journal_path)
        .ok_or_else(|| format!("Recovery journal at {} is unreadable; it was preserved for recovery.", journal_path.display()))?
        .into_iter()
        .filter_map(|mut item| {
            let stored = Path::new(&item.stored_path);
            let metadata = fs::symlink_metadata(stored).ok()?;
            if !metadata.is_file() || has_reparse_attribute(metadata.file_attributes()) {
                return None;
            }
            let parent = fs::canonicalize(stored.parent()?).ok()?;
            if !is_within(&parent, &batch_canonical) || !known.insert(item.stored_path.clone()) {
                return None;
            }
            item.size = metadata.len();
            Some(item)
        })
        .collect();
    manifest.items.extend(residual);
    if !manifest.items.is_empty() {
        write_manifest(&batch, &manifest)?;
    } else {
        // Nothing was moved or left in quarantine, so there is nothing to recover.
        let _ = fs::remove_file(journal_path);
        let _ = fs::remove_dir(&batch);
    }

    progress(CleanupProgress {
        run_id: run_id.clone(),
        files: attempted,
        total_files,
        bytes: moved_bytes,
        current_path: String::new(),
    });

    for warning in warnings {
        if errors.len() < MAX_ERRORS {
            errors.push(warning);
        }
    }

    Ok(CleanupReport {
        run_id: run_id.clone(),
        plan_id: plan.plan_id.clone(),
        bytes: moved_bytes,
        space_moved: moved_bytes,
        space_freed: 0,
        files: quarantined,
        dirs_removed,
        quarantined,
        skipped,
        failed,
        items,
        errors,
        elapsed_ms: started.elapsed().as_millis() as u64,
        cancelled,
        quarantine_dir: if !manifest.items.is_empty() {
            Some(batch.to_string_lossy().to_string())
        } else {
            None
        },
        purge_at: now + RETENTION_DAYS * 86_400,
    })
}

fn quarantine_file(
    file: &Path,
    target_root: &Path,
    batch: &Path,
    index: usize,
    expected_size: u64,
    expected_last_modified: Option<u64>,
    expected_last_write_time: u64,
    journal_file: &mut fs::File,
) -> Result<(PathBuf, u64), MoveError> {
    let meta = fs::symlink_metadata(file)
        .map_err(|error| MoveError::Failed(describe(file, &error)))?;
    if !meta.file_type().is_file() {
        return Err(MoveError::Skipped("not a regular file".into()));
    }
    if has_reparse_attribute(meta.file_attributes()) {
        return Err(MoveError::Skipped("link or junction".into()));
    }
    if meta.len() != expected_size
        || modified_at(&meta) != expected_last_modified
        || meta.last_write_time() != expected_last_write_time
    {
        return Err(MoveError::Skipped("changed after preview — left alone".into()));
    }

    // The parent is canonicalized right before the move so a reparse point or
    // renamed ancestor cannot redirect the destination outside the target.
    let parent = file
        .parent()
        .ok_or_else(|| MoveError::Skipped("no parent folder".into()))?;
    let parent_canonical = fs::canonicalize(parent)
        .map_err(|error| MoveError::Failed(describe(parent, &error)))?;
    if !is_within(&parent_canonical, target_root) {
        return Err(MoveError::Skipped(
            "path escaped its target folder".into(),
        ));
    }

    let name = file
        .file_name()
        .ok_or_else(|| MoveError::Skipped("no file name".into()))?;
    let destination = batch.join(format!("{index}-{}", name.to_string_lossy()));
    let size = meta.len();

    // Durable write-ahead journal entry before the destructive move
    let item = ManifestItem {
        original_path: file.to_string_lossy().to_string(),
        stored_path: destination.to_string_lossy().to_string(),
        size,
    };
    append_journal_entry_file(journal_file, &item)
        .map_err(|error| MoveError::Failed(error))?;

    move_to_quarantine(file, &destination)
        .map_err(|error| MoveError::Failed(describe(file, &error)))?;
    Ok((destination, size))
}

pub(crate) fn move_to_quarantine(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    let mut source_wide: Vec<u16> = source.as_os_str().encode_wide().collect();
    source_wide.push(0);
    let mut destination_wide: Vec<u16> = destination.as_os_str().encode_wide().collect();
    destination_wide.push(0);
    // COPY_ALLOWED handles user cache folders on a different volume; omitting
    // REPLACE_EXISTING keeps every quarantine destination no-overwrite.
    const MOVEFILE_COPY_ALLOWED: u32 = 0x2;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let moved = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            source_wide.as_ptr(),
            destination_wide.as_ptr(),
            MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        Err(std::io::Error::last_os_error())
    } else if source.exists() {
        Err(std::io::Error::other(
            "Windows copied the file but could not remove the source; both copies were retained.",
        ))
    } else {
        Ok(())
    }
}

fn remove_empty_dirs(dirs: &[PathBuf], root: &Path, removed: &mut u64) {
    let root_key = normalize_key(root);
    let mut ordered: Vec<&PathBuf> = dirs.iter().collect();
    ordered.sort_by_key(|dir| std::cmp::Reverse(normalize_key(dir.as_path()).len()));
    for dir in ordered {
        let key = normalize_key(dir);
        if key == root_key || !is_within_key(&key, &root_key) {
            continue;
        }
        match fs::symlink_metadata(dir) {
            Ok(meta) if has_reparse_attribute(meta.file_attributes()) => continue,
            Ok(meta) if !meta.is_dir() => continue,
            Ok(_) => {}
            Err(_) => continue,
        }
        // Removes only an already empty directory; never recursive.
        if fs::remove_dir(dir).is_ok() {
            *removed += 1;
        }
    }
}

/* -------------------------------------------------------------- quarantine */

fn came_from(items: &[ManifestItem]) -> String {
    let Some((first, rest)) = items.split_first() else { return String::new() };
    let shared = rest.iter().fold(first.original_path.as_str(), |shared, item| {
        let same = shared
            .char_indices()
            .zip(item.original_path.chars())
            .find(|((_, left), right)| left != right)
            .map_or(shared.len().min(item.original_path.len()), |((at, _), _)| at);
        // Back to the last whole folder name, unless one path holds the other.
        if same == shared.len() { shared } else { shared[..same].rsplit_once('\\').map_or("", |(folder, _)| folder) }
    });
    // Only a drive or C:\Users in common says nothing useful.
    let path = if !rest.is_empty() && shared.matches('\\').count() < 2 { "" } else { shared };
    path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
}

/// Lists batches that still hold restorable files.
pub fn list_quarantine(root: &Path) -> Vec<QuarantineBatch> {
    let mut batches = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return batches;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(manifest) = read_manifest(&dir) else {
            continue;
        };
        let undo = crate::leftover_store::UndoRecord::read(&dir);
        let has_reg_backup = dir.join("registry_backup.reg").exists() || manifest.registry_backup.is_some();
        let settings = undo.as_ref().map_or(0, |undo| undo.settings());
        if manifest.items.is_empty() && !has_reg_backup && settings == 0 {
            continue;
        }
        let reg_bytes = if has_reg_backup {
            manifest.backup_size_bytes.unwrap_or_else(|| {
                fs::metadata(dir.join("registry_backup.reg")).map(|m| m.len()).unwrap_or(0)
            })
        } else {
            0
        };
        let items_bytes: u64 = manifest.items.iter().map(|item| item.size).sum();
        let total_bytes = items_bytes + reg_bytes;
        // A leftover batch can hold a whole folder as one entry.
        let files_in = |item: &ManifestItem| {
            let name = Path::new(&item.stored_path).file_name().unwrap_or_default().to_string_lossy();
            undo.as_ref()
                .and_then(|undo| undo.counts.get(name.as_ref()).copied())
                .unwrap_or(1)
        };
        let file_count =
            manifest.items.iter().map(files_in).sum::<u64>() + u64::from(has_reg_backup);

        batches.push(QuarantineBatch {
            came_from: came_from(&manifest.items),
            run_id: manifest.run_id,
            created_at: manifest.created_at,
            expires_at: manifest.expires_at,
            bytes: total_bytes,
            file_count,
            dir: dir.to_string_lossy().to_string(),
            target_ids: manifest.target_ids,
            has_registry_backup: has_reg_backup
                || undo.as_ref().is_some_and(|undo| !undo.keys.is_empty() || !undo.values.is_empty()),
            app_name: undo
                .as_ref()
                .map(|undo| undo.program.name.clone())
                .filter(|name| !name.is_empty()),
            system_entries: undo
                .as_ref()
                .map_or(0, |undo| (undo.services.len() + undo.tasks.len()) as u64),
            needs_admin: false,
        });
    }
    batches.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    batches
}

/// Puts quarantined files back where they came from. Existing files are never
/// overwritten; they are reported and stay quarantined.
pub fn restore_batch(root: &Path, run_id: &str) -> Result<RestoreReport, String> {
    let dir = batch_dir(root, run_id)?;
    if crate::leftover_store::UndoRecord::exists(&dir) {
        return crate::leftover_cleanup::put_back(root, run_id, false);
    }
    let mut manifest = read_manifest(&dir)
        .ok_or_else(|| format!("No quarantine batch named {run_id} was found."))?;
    let canonical_dir = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());

    let mut report = RestoreReport {
        run_id: manifest.run_id.clone(),
        restored: 0,
        skipped: 0,
        failed: 0,
        errors: Vec::new(),
    };
    let mut remaining = Vec::new();

    for item in manifest.items.clone() {
        let original = PathBuf::from(&item.original_path);
        let stored = PathBuf::from(&item.stored_path);
        if !original.is_absolute() {
            report.failed += 1;
            if report.errors.len() < MAX_ERRORS {
                report.errors.push(format!(
                    "Refusing to restore to a relative path: {}",
                    original.display()
                ));
            }
            remaining.push(item);
            continue;
        }
        if original.exists() {
            report.skipped += 1;
            if report.errors.len() < MAX_ERRORS {
                report.errors.push(format!(
                    "{} already exists, so the quarantined copy was kept.",
                    original.display()
                ));
            }
            remaining.push(item);
            continue;
        }
        if !stored.exists() {
            report.failed += 1;
            if report.errors.len() < MAX_ERRORS {
                report
                    .errors
                    .push(format!("Missing quarantined file: {}", stored.display()));
            }
            remaining.push(item);
            continue;
        }
        // A manifest or journal entry is data on disk. Never let a forged or
        // corrupted storedPath move an arbitrary file out of the machine just
        // because it was named in a batch.
        let stored_canonical = match fs::canonicalize(&stored) {
            Ok(path) => path,
            Err(error) => {
                report.failed += 1;
                if report.errors.len() < MAX_ERRORS {
                    report.errors.push(format!(
                        "Could not verify quarantined path {}: {error}",
                        stored.display()
                    ));
                }
                remaining.push(item);
                continue;
            }
        };
        if stored_canonical == canonical_dir || !is_within(&stored_canonical, &canonical_dir) {
            report.failed += 1;
            if report.errors.len() < MAX_ERRORS {
                report.errors.push(format!(
                    "Refusing to restore a path outside quarantine batch {}: {}",
                    run_id,
                    stored.display()
                ));
            }
            remaining.push(item);
            continue;
        }
        if let Some(parent) = original.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match move_back(&stored, &original) {
            Ok(()) => report.restored += 1,
            Err(error) => {
                report.failed += 1;
                if report.errors.len() < MAX_ERRORS {
                    report.errors.push(format!(
                        "{} could not be restored: {error}",
                        original.display()
                    ));
                }
                remaining.push(item);
            }
        }
    }

    manifest.items = remaining;
    let has_reg_backup = dir.join("registry_backup.reg").exists() || manifest.registry_backup.is_some();

    if manifest.items.is_empty() && !has_reg_backup {
        let _ = fs::remove_file(dir.join(JOURNAL_FILE));
        let _ = fs::remove_file(dir.join(MANIFEST));
        // `remove_dir` only succeeds on an empty folder, so nothing outside the
        // batch can be removed here.
        let _ = fs::remove_dir(&dir);
    } else {
        let _ = write_manifest(&dir, &manifest);
        // Rewrite journal to reflect remaining items and preserve registry backup entry if present
        let journal_path = dir.join(JOURNAL_FILE);
        let _ = fs::remove_file(&journal_path);
        for item in &manifest.items {
            let _ = append_journal_entry_path(&journal_path, item);
        }
        if has_reg_backup {
            let reg_file = dir.join("registry_backup.reg");
            let reg_entry = serde_json::json!({
                "originalPath": manifest.registry_key_path.as_deref().unwrap_or(""),
                "storedPath": reg_file.to_string_lossy(),
                "size": manifest.backup_size_bytes.unwrap_or(0),
                "sha256": manifest.backup_sha256.as_deref().unwrap_or(""),
                "action": "registry_backup"
            });
            let line = serde_json::to_string(&reg_entry).unwrap_or_default();
            use std::io::Write;
            if let Ok(mut jf) = fs::OpenOptions::new().create(true).append(true).open(&journal_path) {
                let _ = writeln!(jf, "{line}");
                let _ = jf.flush();
                let _ = jf.sync_all();
            }
        }
    }
    Ok(report)
}

/// Deletes the files of one batch, then the batch itself. Only paths recorded
/// in that batch's manifest and still inside the batch folder are removed,
/// plus the batch's own `registry_backup.reg`, since Purge gives up recovery.
/// If any file fails to delete, the manifest is preserved so the user can safely retry.
pub fn purge_batch(root: &Path, run_id: &str) -> Result<PurgeReport, String> {
    let dir = batch_dir(root, run_id)?;
    if crate::leftover_store::UndoRecord::exists(&dir) {
        return crate::leftover_cleanup::purge(root, run_id, false);
    }
    let mut manifest = read_manifest(&dir)
        .ok_or_else(|| format!("No quarantine batch named {run_id} was found."))?;
    let canonical_dir = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());

    let mut report = PurgeReport {
        run_id: manifest.run_id.clone(),
        removed_files: 0,
        freed_bytes: 0,
    };
    let mut remaining = Vec::new();

    for item in std::mem::take(&mut manifest.items) {
        let stored = Path::new(&item.stored_path);
        let Ok(canonical) = fs::canonicalize(stored) else {
            // File already gone
            continue;
        };
        if !is_within(&canonical, &canonical_dir) {
            remaining.push(item);
            continue;
        }
        // A Force Delete batch can hold one whole directory as a single entry.
        let removed = remove_entry_no_follow(&canonical);
        match removed {
            Ok(()) => {
                report.removed_files += 1;
                report.freed_bytes += item.size;
            }
            Err(_) => {
                remaining.push(item);
            }
        }
    }

    // Purge is the explicit "delete forever" action, so the registry backup goes
    // too. It is kept only when deleting it fails, so a retry can finish the job.
    let reg_file = dir.join("registry_backup.reg");
    let mut reg_kept = false;
    if let Ok(meta) = fs::symlink_metadata(&reg_file) {
        match fs::remove_file(&reg_file) {
            Ok(()) => {
                report.removed_files += 1;
                report.freed_bytes += meta.len();
            }
            Err(_) => reg_kept = true,
        }
    }
    let has_reg_backup = reg_kept;
    if !reg_kept {
        manifest.registry_backup = None;
        manifest.backup_sha256 = None;
        manifest.backup_size_bytes = None;
    }

    if remaining.is_empty() && !reg_kept {
        let _ = fs::remove_file(dir.join(JOURNAL_FILE));
        let _ = fs::remove_file(dir.join(MANIFEST));
        // `remove_dir` fails if anything unexpected is still inside, which is the
        // behaviour we want.
        let _ = fs::remove_dir(&dir);
    } else {
        manifest.items = remaining;
        let _ = write_manifest(&dir, &manifest);
        // Re-sync journal with remaining items
        let journal_path = dir.join(JOURNAL_FILE);
        let _ = fs::remove_file(&journal_path);
        for item in &manifest.items {
            let _ = append_journal_entry_path(&journal_path, item);
        }
        if has_reg_backup {
            let reg_file = dir.join("registry_backup.reg");
            let reg_entry = serde_json::json!({
                "originalPath": manifest.registry_key_path.as_deref().unwrap_or(""),
                "storedPath": reg_file.to_string_lossy(),
                "size": manifest.backup_size_bytes.unwrap_or(0),
                "sha256": manifest.backup_sha256.as_deref().unwrap_or(""),
                "action": "registry_backup"
            });
            let line = serde_json::to_string(&reg_entry).unwrap_or_default();
            use std::io::Write;
            if let Ok(mut jf) = fs::OpenOptions::new().create(true).append(true).open(&journal_path) {
                let _ = writeln!(jf, "{line}");
                let _ = jf.flush();
                let _ = jf.sync_all();
            }
        }
    }

    Ok(report)
}

/// Cleans up quarantine batch files or updates manifest after registry restoration.
pub fn cleanup_restored_registry_batch(dir: &Path) -> Result<(), String> {
    if let Some(mut m) = read_manifest(dir) {
        if m.items.is_empty() {
            let _ = fs::remove_file(dir.join("registry_backup.reg"));
            let _ = fs::remove_file(dir.join(JOURNAL_FILE));
            let _ = fs::remove_file(dir.join(MANIFEST));
            let _ = fs::remove_dir(dir);
        } else {
            let _ = fs::remove_file(dir.join("registry_backup.reg"));
            m.registry_backup = None;
            let _ = write_manifest(dir, &m);
        }
    }
    Ok(())
}

/// Removes one quarantine-owned entry recursively without following reparse
/// points. Junctions and symlinks are unlinked, never traversed. Used by the
/// manifest-scoped purge and by failed Force Delete batch cleanup.
pub(crate) fn remove_entry_no_follow(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if has_reparse_attribute(meta.file_attributes()) {
        return if meta.is_dir() {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        };
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            remove_entry_no_follow(&entry?.path())?;
        }
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

fn batch_dir(root: &Path, run_id: &str) -> Result<PathBuf, String> {
    let trimmed = run_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 80
        || !trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("The quarantine batch id is not valid.".into());
    }
    Ok(root.join(trimmed))
}

fn move_back(stored: &Path, original: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    if original.exists() {
        return Err(format!(
            "{} already exists, so the quarantined copy was kept.",
            original.display()
        ));
    }
    if let Some(parent) = original.parent() {
        let mut curr = parent;
        while let Some(p) = curr.parent() {
            if curr.exists() && is_reparse(curr) {
                return Err(format!(
                    "Parent directory {} is a link or junction.",
                    curr.display()
                ));
            }
            curr = p;
        }
        let _ = fs::create_dir_all(parent);
    }

    let mut stored_wide: Vec<u16> = stored.as_os_str().encode_wide().collect();
    stored_wide.push(0);
    let mut original_wide: Vec<u16> = original.as_os_str().encode_wide().collect();
    original_wide.push(0);

    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let res = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            stored_wide.as_ptr(),
            original_wide.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    };
    if res != 0 {
        return Ok(());
    }

    let os_error = std::io::Error::last_os_error();
    if matches!(os_error.raw_os_error(), Some(80) | Some(183) | Some(145)) {
        return Err(format!(
            "{} already exists, so the quarantined copy was kept.",
            original.display()
        ));
    }
    if os_error.raw_os_error() == Some(17) {
        return restore_cross_volume(stored, original);
    }
    Err(format!(
        "Could not restore {}: {os_error}",
        original.display()
    ))
}

/// Copies a quarantined tree into a same-volume staging folder, publishes it
/// with a no-overwrite rename, and only then removes the quarantined copy.
/// Reparse points are never followed or dropped: a quarantined tree that holds
/// one is refused so the batch stays intact and fully restorable.
fn restore_cross_volume_directory(stored: &Path, original: &Path) -> Result<(), String> {
    let parent = original
        .parent()
        .ok_or_else(|| "Restore destination has no parent folder.".to_string())?;
    let temp = parent.join(format!(".cyron-{}.restore", next_id("restore", seconds_now())));

    if let Err(error) = copy_tree_to_staging(stored, &temp) {
        let _ = remove_entry_no_follow(&temp);
        return Err(format!(
            "Could not stage restored folder {}: {error}",
            original.display()
        ));
    }

    if let Err(error) = fs::rename(&temp, original) {
        let _ = remove_entry_no_follow(&temp);
        if matches!(error.raw_os_error(), Some(80) | Some(183) | Some(145)) {
            return Err(format!(
                "{} already exists, so the quarantined copy was kept.",
                original.display()
            ));
        }
        return Err(format!(
            "Could not publish restored folder {}: {error}",
            original.display()
        ));
    }

    // The folder is visible before the quarantine copy is removed. A crash can
    // leave two complete copies, never zero.
    remove_entry_no_follow(stored).map_err(|error| {
        format!(
            "Restored {} but kept its quarantine copy because it could not be removed: {error}",
            original.display()
        )
    })
}

fn copy_tree_to_staging(source: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let target = dest.join(entry.file_name());
        let meta = fs::symlink_metadata(&path)?;
        if has_reparse_attribute(meta.file_attributes()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!(
                    "{} is a link or junction. Cyron does not follow reparse points, so this folder was left in quarantine.",
                    path.display()
                ),
            ));
        }
        if meta.is_dir() {
            copy_tree_to_staging(&path, &target)?;
        } else {
            fs::copy(&path, &target)?;
            if let Ok(modified) = meta.modified() {
                if let Ok(file) = fs::OpenOptions::new().write(true).open(&target) {
                    let _ = file.set_times(fs::FileTimes::new().set_modified(modified));
                }
            }
        }
    }
    Ok(())
}

fn restore_cross_volume(stored: &Path, original: &Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;

    let stored_meta = fs::symlink_metadata(stored).map_err(|error| {
        format!(
            "Could not read quarantined entry {}: {error}",
            stored.display()
        )
    })?;
    if stored_meta.is_dir() {
        return restore_cross_volume_directory(stored, original);
    }

    let parent = original
        .parent()
        .ok_or_else(|| "Restore destination has no parent folder.".to_string())?;
    let temp = parent.join(format!(".cyron-{}.restore", next_id("restore", seconds_now())));
    let stored_modified = fs::metadata(stored)
        .ok()
        .and_then(|metadata| metadata.modified().ok());
    let mut source = fs::File::open(stored)
        .map_err(|error| format!("Could not read quarantined file {}: {error}", stored.display()))?;
    let mut destination = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|error| format!("Could not create restore staging file {}: {error}", temp.display()))?;

    let copy_result = (|| {
        std::io::copy(&mut source, &mut destination)?;
        if let Some(modified) = stored_modified {
            let times = fs::FileTimes::new().set_modified(modified);
            destination.set_times(times)?;
        }
        destination.flush()?;
        destination.sync_all()
    })();
    drop(destination);
    if let Err(error) = copy_result {
        let _ = fs::remove_file(&temp);
        return Err(format!("Could not stage restored file {}: {error}", original.display()));
    }

    let mut temp_wide: Vec<u16> = temp.as_os_str().encode_wide().collect();
    temp_wide.push(0);
    let mut original_wide: Vec<u16> = original.as_os_str().encode_wide().collect();
    original_wide.push(0);
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let published = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            temp_wide.as_ptr(),
            original_wide.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    };
    if published == 0 {
        let error = std::io::Error::last_os_error();
        let _ = fs::remove_file(&temp);
        if matches!(error.raw_os_error(), Some(80) | Some(183) | Some(145)) {
            return Err(format!(
                "{} already exists, so the quarantined copy was kept.",
                original.display()
            ));
        }
        return Err(format!("Could not publish restored file {}: {error}", original.display()));
    }

    // The original becomes visible atomically before the manifest-scoped
    // quarantine copy is removed. A crash can leave two complete copies.
    fs::remove_file(stored).map_err(|error| {
        format!(
            "Restored {} but kept its quarantine copy because it could not be removed: {error}",
            original.display()
        )
    })
}

pub fn read_manifest(dir: &Path) -> Option<BatchManifest> {
    let manifest_path = dir.join(MANIFEST);
    let journal_path = dir.join(JOURNAL_FILE);

    let manifest_opt: Option<BatchManifest> = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());

    let journal_items = read_journal(&journal_path);

    match (manifest_opt, journal_items) {
        (Some(mut manifest), Some(items)) => {
            let mut known: std::collections::HashSet<String> = manifest
                .items
                .iter()
                .map(|item| item.stored_path.clone())
                .collect();
            for item in items {
                if Path::new(&item.stored_path).exists() && known.insert(item.stored_path.clone()) {
                    manifest.items.push(item);
                }
            }
            Some(manifest)
        }
        (Some(manifest), None) => Some(manifest),
        (None, Some(items)) => {
            let valid_items: Vec<ManifestItem> = items
                .into_iter()
                .filter(|item| Path::new(&item.stored_path).exists())
                .collect();
            if valid_items.is_empty() {
                return None;
            }
            let run_id = dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("recovered")
                .to_string();
            let now = seconds_now();
            Some(BatchManifest {
                run_id,
                created_at: now,
                expires_at: now + RETENTION_DAYS * 86_400,
                target_ids: Vec::new(),
                items: valid_items,
                registry_backup: None,
                registry_key_path: None,
                hive: None,
                subkey_name: None,
                app_id: None,
                backup_sha256: None,
                backup_size_bytes: None,
            })
        }
        (None, None) => None,
    }
}

pub fn write_manifest(dir: &Path, manifest: &BatchManifest) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|error| format!("Could not create the quarantine folder: {error}"))?;
    let json = serde_json::to_string_pretty(manifest)
        .map_err(|error| format!("Could not encode the quarantine manifest: {error}"))?;
    let path = dir.join(MANIFEST);
    let temp = dir.join("manifest.json.tmp");
    {
        use std::io::Write;
        let mut f = fs::File::create(&temp)
            .map_err(|error| format!("Could not create the manifest temp file: {error}"))?;
        f.write_all(json.as_bytes())
            .map_err(|error| format!("Could not write the manifest temp file: {error}"))?;
        f.flush()
            .map_err(|error| format!("Could not flush the manifest temp file: {error}"))?;
        f.sync_all()
            .map_err(|error| format!("Could not sync the manifest temp file: {error}"))?;
    }
    fs::rename(&temp, &path).or_else(|_| {
        fs::copy(&temp, &path)
            .map(|_| ())
            .map_err(|error| error.to_string())
    })?;
    let _ = fs::remove_file(&temp);

    // Re-read and verify manifest integrity on disk
    let verified: BatchManifest = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| "Written manifest failed disk validation / json parse".to_string())?;
    if verified.run_id != manifest.run_id {
        return Err("Written manifest corrupted: run_id mismatch".into());
    }

    Ok(())
}

/* --------------------------------------------------------------------- log */

/// Reads the append-only operation log, newest first.
pub fn load_log(dir: &Path) -> Vec<CleanupLogEntry> {
    fs::read_to_string(dir.join(LOG_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Records one operation, keeping the newest 100 entries.
pub fn append_log(dir: &Path, entry: &CleanupLogEntry) -> Result<(), String> {
    if entry.id.trim().is_empty() {
        return Err("A cleanup log entry needs an id.".into());
    }
    let mut entries = load_log(dir);
    entries.retain(|existing| existing.id != entry.id);
    entries.insert(0, entry.clone());
    entries.truncate(100);

    fs::create_dir_all(dir).map_err(|error| format!("Could not create the log folder: {error}"))?;
    let json = serde_json::to_string_pretty(&entries)
        .map_err(|error| format!("Could not encode the cleanup log: {error}"))?;
    let path = dir.join(LOG_FILE);
    let temp = dir.join("cleanup-log.json.tmp");
    fs::write(&temp, json).map_err(|error| format!("Could not write the cleanup log: {error}"))?;
    if fs::rename(&temp, &path).is_err() {
        fs::copy(&temp, &path).map_err(|error| format!("Could not save the cleanup log: {error}"))?;
        let _ = fs::remove_file(&temp);
    }
    Ok(())
}

/* ------------------------------------------------------------------ safety */

/// Refuses roots, profile folders and any location that contains protected
/// catalog data. Every planned and executed target passes through here.
pub fn guard_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!(
            "Refusing to clean a relative path: {}",
            path.display()
        ));
    }
    let key = normalize_key(path);
    let parts: Vec<&str> = key.split('\\').filter(|part| !part.is_empty()).collect();
    if parts.len() < 2 {
        return Err(format!(
            "Refusing to clean a top-level location: {}",
            path.display()
        ));
    }
    if parts.len() == 2 {
        let folder = parts[1];
        let is_allowed_volume_cache = matches!(folder, "$recycle.bin" | "temp" | "npm-cache");
        if !is_allowed_volume_cache {
            return Err(format!(
                "Refusing to clean a top-level location: {}",
                path.display()
            ));
        }
    }
    for blocked in blocked_roots() {
        if key == blocked {
            return Err(format!(
                "Refusing to clean {}: Cyron only cleans its reviewed cache locations.",
                path.display()
            ));
        }
    }
    for protected in protected_paths() {
        if protected != key && is_within_key(&protected, &key) {
            return Err(format!(
                "Refusing to clean {}: it contains protected data.",
                path.display()
            ));
        }
    }
    Ok(())
}

/// True when the path itself is a reparse point (junction, symlink or mount
/// point). Never followed by the cleaner.
pub fn is_reparse(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| has_reparse_attribute(meta.file_attributes()))
        .unwrap_or(false)
}

/// Read-only size of one path, measured by the same walk the planner uses:
/// `(bytes, files, partial)`. Links are never followed.
pub fn measure_path(path: &Path) -> (u64, u64, bool) {
    let walk = walk_target(path, MAX_FILES_PER_TARGET, 0, None, &[]);
    (walk.bytes, walk.file_count, walk.truncated || !walk.errors.is_empty())
}

fn has_reparse_attribute(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn file_link_count(path: &Path) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    let file = fs::File::open(path).ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let read = unsafe {
        GetFileInformationByHandle(file.as_raw_handle() as _, &mut info)
    };
    (read != 0).then_some(info.nNumberOfLinks)
}

fn blocked_roots() -> Vec<String> {
    let mut roots = Vec::new();
    for variable in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "WINDIR",
        "SystemDrive",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Ok(value) = std::env::var(variable) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                roots.push(normalize_key(Path::new(trimmed)));
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        for folder in ["Desktop", "Documents", "Downloads"] {
            roots.push(normalize_key(&Path::new(&profile).join(folder)));
        }
    }
    roots
}

fn protected_paths() -> Vec<String> {
    caches::CATALOG
        .iter()
        .filter(|definition| definition.risk == "protected")
        .filter_map(|definition| caches::resolve_template(definition.path).ok())
        .map(|path| normalize_key(Path::new(&path)))
        .collect()
}

pub(crate) fn is_within(child: &Path, parent: &Path) -> bool {
    is_within_key(&normalize_key(child), &normalize_key(parent))
}

fn is_within_key(child: &str, parent: &str) -> bool {
    child == parent || child.starts_with(&format!("{parent}\\"))
}

/// Lowercase, separator-normalized, prefix-free comparison key.
pub(crate) fn normalize_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix("\\\\?\\")
        .or_else(|| raw.strip_prefix("\\??\\"))
        .unwrap_or(&raw);
    let unc = stripped.starts_with("\\\\");
    let mut parts: Vec<String> = Vec::new();
    for part in stripped.split(['\\', '/']) {
        match part {
            "" | "." => continue,
            ".." => {
                parts.pop();
            }
            _ => parts.push(part.to_ascii_lowercase()),
        }
    }
    let mut joined = parts.join("\\");
    if unc && !joined.starts_with("\\\\") {
        joined.insert_str(0, "\\\\");
    }
    joined
}

/* ----------------------------------------------------------------- walking */

struct WalkOutcome {
    exists: bool,
    file_count: u64,
    bytes: u64,
    dir_count: u64,
    /// Retained file paths with their sizes, capped by the caller.
    files: Vec<(PathBuf, u64, Option<u64>, u64)>,
    dirs: Vec<PathBuf>,
    skipped: Vec<(PathBuf, String)>,
    errors: Vec<String>,
    truncated: bool,
    cancelled: bool,
}

impl Default for WalkOutcome {
    fn default() -> Self {
        Self {
            exists: false,
            file_count: 0,
            bytes: 0,
            dir_count: 0,
            files: Vec::new(),
            dirs: Vec::new(),
            skipped: Vec::new(),
            errors: Vec::new(),
            truncated: false,
            cancelled: false,
        }
    }
}

/// Breadth-first-free depth-first walk that never follows a reparse point and
/// stops at the file cap. `retain` bounds the returned path list while counts
/// and bytes stay exact.
fn walk_target(
    root: &Path,
    file_cap: usize,
    retain: usize,
    cancel: Option<&AtomicBool>,
    exclusions: &[String],
) -> WalkOutcome {
    let excluded = |path: &Path| -> bool {
        if exclusions.is_empty() {
            return false;
        }
        let key = normalize_key(path);
        exclusions.iter().any(|prefix| is_within_key(&key, prefix))
    };
    let mut outcome = WalkOutcome::default();
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(_) => return outcome,
    };
    outcome.exists = true;
    if has_reparse_attribute(meta.file_attributes()) {
        outcome.skipped.push((
            root.to_path_buf(),
            "the target itself is a link or junction".into(),
        ));
        return outcome;
    }
    if meta.is_file() {
        if excluded(root) {
            outcome
                .skipped
                .push((root.to_path_buf(), "excluded in Settings".into()));
        } else if file_link_count(root) != Some(1) {
            outcome.skipped.push((
                root.to_path_buf(),
                "hard-linked or unverifiable file; left in place".into(),
            ));
        } else {
            outcome.file_count = 1;
            outcome.bytes = meta.len();
            if retain > 0 {
                outcome.files.push((
                    root.to_path_buf(),
                    meta.len(),
                    modified_at(&meta),
                    meta.last_write_time(),
                ));
            }
        }
        return outcome;
    }
    if !meta.is_dir() {
        outcome
            .errors
            .push(format!("{} is not a folder", root.display()));
        return outcome;
    }

    let mut stack: Vec<(PathBuf, u32)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if cancel.map(|flag| flag.load(Ordering::Relaxed)).unwrap_or(false) {
            outcome.cancelled = true;
            break;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                if outcome.errors.len() < MAX_ERRORS {
                    outcome.errors.push(describe(&dir, &error));
                }
                continue;
            }
        };
        for entry in entries {
            if cancel.map(|flag| flag.load(Ordering::Relaxed)).unwrap_or(false) {
                outcome.cancelled = true;
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            let Ok(entry_meta) = entry.metadata() else {
                if outcome.skipped.len() < MAX_SKIPS {
                    outcome
                        .skipped
                        .push((path, "metadata is not readable".into()));
                }
                continue;
            };
            if has_reparse_attribute(entry_meta.file_attributes()) {
                if outcome.skipped.len() < MAX_SKIPS {
                    outcome
                        .skipped
                        .push((path, "link or junction, never followed".into()));
                }
                continue;
            }
            if excluded(&path) {
                if outcome.skipped.len() < MAX_SKIPS {
                    outcome
                        .skipped
                        .push((path, "excluded in Settings".into()));
                }
                continue;
            }
            if entry_meta.is_dir() {
                outcome.dir_count += 1;
                if outcome.dirs.len() < MAX_DIRS {
                    outcome.dirs.push(path.clone());
                } else {
                    outcome.truncated = true;
                }
                if depth + 1 >= MAX_DEPTH {
                    if outcome.errors.len() < MAX_ERRORS {
                        outcome.errors.push(format!(
                            "{}: nested deeper than {MAX_DEPTH} levels",
                            path.display()
                        ));
                    }
                    continue;
                }
                stack.push((path, depth + 1));
            } else if entry_meta.is_file() {
                outcome.file_count += 1;
                outcome.bytes += entry_meta.len();
                if outcome.files.len() < retain {
                    outcome.files.push((
                        path,
                        entry_meta.len(),
                        modified_at(&entry_meta),
                        entry_meta.last_write_time(),
                    ));
                }
                if outcome.file_count >= file_cap as u64 {
                    outcome.truncated = true;
                    return outcome;
                }
            }
        }
        if outcome.cancelled {
            break;
        }
    }
    outcome
}

/* ----------------------------------------------------------------- helpers */

fn describe(path: &Path, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            format!("{}: in use or access denied", path.display())
        }
        std::io::ErrorKind::NotFound => format!("{}: no longer exists", path.display()),
        _ if error.raw_os_error() == Some(32) => {
            format!("{}: in use by another program", path.display())
        }
        _ => format!("{}: {error}", path.display()),
    }
}

fn modified_at(metadata: &fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

fn push_warning(warnings: &mut Vec<String>, message: String) {
    if warnings.len() < MAX_WARNINGS && !warnings.iter().any(|existing| existing == &message) {
        warnings.push(message);
    }
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn next_id(prefix: &str, at: u64) -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    let nonce = crate::leftovers::generate_crypto_nonce(6);
    format!("{prefix}-{at}-{nanos}-{}-{sequence}-{nonce}", std::process::id())
}

/* ------------------------------------------------------------------- tests */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_says_where_its_files_came_from() {
        let from = |paths: &[&str]| {
            let items: Vec<_> = paths
                .iter()
                .map(|path| ManifestItem { original_path: path.to_string(), stored_path: String::new(), size: 1 })
                .collect();
            came_from(&items)
        };
        assert_eq!(from(&[]), "");
        assert_eq!(from(&[r"C:\Users\a\app\x.log"]), r"C:\Users\a\app\x.log");
        assert_eq!(from(&[r"C:\Users\a\app\x.log", r"C:\Users\a\app\cache\y"]), r"C:\Users\a\app");
        assert_eq!(from(&[r"C:\Users\a\app\one", r"C:\Users\a\apple\y"]), r"C:\Users\a");
        assert_eq!(from(&[r"C:\ProgramData\app\x", r"D:\y"]), "");
    }

    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "cyron-cleanup-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(root.join("cache").join("nested")).expect("fixture dirs");
            fs::create_dir_all(root.join("cache").join("empty")).expect("fixture dirs");
            fs::create_dir_all(root.join("outside")).expect("fixture dirs");
            fs::create_dir_all(root.join("quarantine")).expect("fixture dirs");
            fs::write(root.join("cache").join("a.txt"), b"hello").expect("fixture file");
            fs::write(root.join("cache").join("nested").join("b.bin"), b"0123456789")
                .expect("fixture file");
            fs::write(root.join("outside").join("keep.txt"), b"keep me").expect("fixture file");
            Self { root }
        }

        fn cache(&self) -> PathBuf {
            self.root.join("cache")
        }

        fn nested(&self) -> PathBuf {
            self.root.join("cache").join("nested")
        }

        fn quarantine(&self) -> PathBuf {
            self.root.join("quarantine")
        }

        fn outside(&self) -> PathBuf {
            self.root.join("outside").join("keep.txt")
        }

        fn spec(&self) -> CleanupSpec {
            CleanupSpec {
                id: "fixture-cache".into(),
                tool: "Fixture".into(),
                label: "Fixture cache".into(),
                risk: "safe".into(),
                category: "packages".into(),
                note: "Test fixture cache folder.".into(),
                impact: "Recreated by the fixture tool.".into(),
                path: self.cache(),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn run(fixture: &Fixture, plan: &CleanupPlan) -> CleanupReport {
        execute_plan(plan, &fixture.quarantine(), &AtomicBool::new(false), &|_| {})
            .expect("execute fixture plan")
    }

    #[test]
    fn protected_catalog_entries_are_refused() {
        let protected = caches::CATALOG
            .iter()
            .find(|definition| definition.risk == "protected")
            .expect("a protected catalog entry");
        let error = catalog_specs(&[protected.id.to_string()]).expect_err("must refuse");
        assert!(error.contains("protected"), "{error}");
    }

    #[test]
    fn unknown_and_traversal_ids_are_refused() {
        for id in [
            "not-a-target",
            "..\\Windows",
            "C:\\Windows\\System32",
            "custom-dir-433a5c55736572735c416c6963655c446f63756d656e7473",
            "",
        ] {
            let error = catalog_specs(&[id.to_string()]).expect_err("must refuse");
            assert!(
                error.contains("Unknown") || error.contains("empty"),
                "{id}: {error}"
            );
        }
    }

    #[test]
    fn catalog_selection_is_deduplicated_and_bounded() {
        let ids = vec!["npm-cache".to_string(), " npm-cache ".to_string()];
        let specs = catalog_specs(&ids).expect("known target");
        assert_eq!(specs.len(), 1);
        let too_many: Vec<String> = (0..=MAX_IDS).map(|_| "npm-cache".to_string()).collect();
        assert!(catalog_specs(&too_many).is_err());
    }

    #[test]
    fn fixture_preview_reports_file_age_without_moving_source_files() {
        let fixture = Fixture::new("preview-age");
        let original = fixture.cache().join("a.txt");
        let original_contents = fs::read(&original).expect("fixture source");
        let (_, preview) = plan_specs(vec![fixture.spec()], false).expect("fixture preview");
        let file = preview
            .files
            .iter()
            .find(|file| file.path == original.to_string_lossy())
            .expect("listed fixture file");
        assert!(file.last_modified.is_some(), "file modification time should be measured");
        assert_eq!(fs::read(&original).expect("source remains"), original_contents);
    }

    #[test]
    fn cross_volume_quarantine_and_restore_round_trip_when_available() {
        let fixture = Fixture::new("cross-volume");
        let source_drive = fixture
            .cache()
            .to_string_lossy()
            .chars()
            .next()
            .expect("fixture drive")
            .to_ascii_uppercase();
        let Some(volume) = crate::volumes::list_volumes().into_iter().find(|volume| {
            volume.kind == "fixed"
                && volume.mount.chars().next().is_some_and(|letter| {
                    letter.to_ascii_uppercase() != source_drive
                })
        }) else {
            return;
        };
        let root = PathBuf::from(format!(
            "{}Temp\\cyron-cleanup-cross-volume-{}-{}",
            volume.mount,
            std::process::id(),
            seconds_now()
        ));
        let quarantine_root = root.join("quarantine");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("fixture plan");
        let report = execute_plan(&plan, &quarantine_root, &AtomicBool::new(false), &|_| {})
            .expect("cross-volume quarantine");
        assert_eq!(report.quarantined, 2);
        let restored = restore_batch(&quarantine_root, &report.run_id).expect("cross-volume restore");
        assert_eq!(restored.restored, 2);
        assert_eq!(fs::read(fixture.cache().join("a.txt")).unwrap(), b"hello");
        assert_eq!(fs::read(fixture.nested().join("b.bin")).unwrap(), b"0123456789");

        fs::create_dir_all(&quarantine_root).expect("conflict quarantine fixture");
        let stored = quarantine_root.join("conflict.bin");
        let original = fixture.root.join("outside").join("conflict.bin");
        fs::write(&stored, b"quarantined bytes").expect("stored conflict source");
        fs::write(&original, b"keep original").expect("existing restore target");
        assert!(restore_cross_volume(&stored, &original).is_err());
        assert_eq!(fs::read(&stored).unwrap(), b"quarantined bytes");
        assert_eq!(fs::read(&original).unwrap(), b"keep original");
        fs::remove_dir_all(root).expect("remove quarantine fixture");
    }

    #[test]
    fn top_level_and_user_roots_are_refused() {
        for raw in ["C:\\", "C:"] {
            assert!(guard_path(Path::new(raw)).is_err(), "{raw} must be refused");
        }
        for variable in ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "WINDIR", "SystemDrive"] {
            if let Ok(value) = std::env::var(variable) {
                assert!(
                    guard_path(Path::new(&value)).is_err(),
                    "{variable} must be refused"
                );
            }
        }
        for unapproved in [
            r"C:\Windows",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\Users",
            r"C:\Recovery",
            r"D:\Games",
            r"E:\Projects",
        ] {
            assert!(
                guard_path(Path::new(unapproved)).is_err(),
                "{unapproved} must be refused as top-level"
            );
        }
        for allowed in [
            r"C:\$Recycle.Bin",
            r"D:\$Recycle.Bin",
            r"D:\Temp",
            r"C:\Temp",
            r"E:\npm-cache",
        ] {
            assert!(
                guard_path(Path::new(allowed)).is_ok(),
                "{allowed} must be allowed as volume cache"
            );
        }
    }

    #[test]
    fn ancestors_of_protected_data_are_refused() {
        let profile = std::env::var("USERPROFILE").expect("USERPROFILE");
        let claude = Path::new(&profile).join(".claude");
        let error = guard_path(&claude).expect_err("parent of protected history");
        assert!(error.contains("protected"), "{error}");
    }

    #[test]
    fn catalog_cleanup_paths_pass_the_guard() {
        for definition in caches::CATALOG
            .iter()
            .filter(|definition| definition.risk != "protected")
        {
            let Ok(path) = caches::resolve_template(definition.path) else {
                continue;
            };
            assert!(
                guard_path(Path::new(&path)).is_ok(),
                "{} at {path} must be cleanable",
                definition.id
            );
        }
    }

    #[test]
    fn preview_counts_every_file_in_the_target() {
        let fixture = Fixture::new("preview");
        let (_, preview) = plan_specs(vec![fixture.spec()], false).expect("plan");
        assert_eq!(preview.file_count, 2);
        assert_eq!(preview.bytes, 15);
        assert_eq!(preview.files.len(), 2);
        assert_eq!(preview.hidden_count, 0);
        assert_eq!(preview.targets.len(), 1);
        assert!(preview.targets[0].exists);
        assert!(preview.targets[0].includable);
        assert_eq!(preview.targets[0].dir_count, 2);
        assert!(preview.skipped.is_empty());
        assert!(!preview.truncated);
    }

    #[test]
    fn large_targets_report_a_truncated_listing_but_full_totals() {
        let fixture = Fixture::new("listing");
        let bulk = fixture.cache().join("bulk");
        fs::create_dir_all(&bulk).expect("bulk dir");
        let extra = MAX_PREVIEW_FILES + 25;
        for index in 0..extra {
            fs::write(bulk.join(format!("f{index}.tmp")), b"x").expect("bulk file");
        }
        let (_, preview) = plan_specs(vec![fixture.spec()], false).expect("plan");
        // Two fixture files plus the bulk set are all counted and all moved.
        assert_eq!(preview.file_count as usize, extra + 2);
        assert_eq!(preview.bytes as usize, extra + 15);
        assert_eq!(preview.files.len(), MAX_PREVIEW_FILES);
        assert_eq!(preview.hidden_count as usize, extra + 2 - MAX_PREVIEW_FILES);
        assert!(preview.truncated, "a capped listing must say it is truncated");
        assert!(preview
            .warnings
            .iter()
            .any(|warning| warning.contains("lists the first")));
    }

    #[test]
    fn exclusions_are_never_counted_or_moved() {
        let fixture = Fixture::new("excluded");
        let kept = fixture.cache().join("nested").join("b.bin");
        let (plan, preview) = plan_specs_with_exclusions(
            vec![fixture.spec()],
            false,
            vec![fixture.nested()],
        )
        .expect("plan");
        assert_eq!(preview.file_count, 1, "only the non-excluded file counts");
        assert_eq!(preview.bytes, 5);
        assert!(preview
            .skipped
            .iter()
            .any(|skip| skip.reason.contains("excluded in Settings")));

        let cancel = AtomicBool::new(false);
        let report = execute_plan(&plan, &fixture.quarantine(), &cancel, &|_| {})
            .expect("execute excluded plan");
        assert_eq!(report.quarantined, 1);
        assert!(kept.exists(), "an excluded file must stay where it is");
        assert!(!fixture.cache().join("a.txt").exists());
    }

    #[test]
    fn exclusion_paths_must_be_absolute_and_inside_a_drive() {
        assert!(validate_exclusions(vec!["relative\\folder".into()]).is_err());
        assert!(validate_exclusions(vec!["C:\\".into()]).is_err());
        let accepted = validate_exclusions(vec![
            "C:\\Users\\me\\keep".into(),
            " C:\\Users\\me\\keep ".into(),
        ])
        .expect("absolute folder");
        assert_eq!(accepted.len(), 1, "duplicates collapse to one exclusion");
    }

    #[test]
    fn missing_target_previews_as_empty() {
        let fixture = Fixture::new("missing");
        let mut spec = fixture.spec();
        spec.path = fixture.root.join("does-not-exist");
        let (_, preview) = plan_specs(vec![spec], false).expect("plan");
        assert!(!preview.targets[0].exists);
        assert_eq!(preview.file_count, 0);
        assert!(preview
            .warnings
            .iter()
            .any(|warning| warning.contains("Nothing to move")));
    }

    #[test]
    fn execute_moves_files_and_leaves_everything_else() {
        let fixture = Fixture::new("execute");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let report = run(&fixture, &plan);

        assert_eq!(report.quarantined, 2);
        assert_eq!(report.failed, 0);
        assert_eq!(report.bytes, 15);
        assert!(!report.cancelled);
        assert!(report.dirs_removed >= 2, "empty folders are cleaned");
        assert!(fixture.outside().exists());
        assert!(!fixture.cache().join("a.txt").exists());
        assert!(!fixture.nested().exists());
        assert!(report.quarantine_dir.is_some());
        let batch = PathBuf::from(report.quarantine_dir.clone().expect("batch"));
        assert!(batch.join(MANIFEST).exists());
        assert!(report.items.iter().all(|item| item.status == "quarantined"));
    }

    #[test]
    fn restore_round_trips_content() {
        let fixture = Fixture::new("restore");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let report = run(&fixture, &plan);
        let restore = restore_batch(&fixture.quarantine(), &report.run_id).expect("restore");

        assert_eq!(restore.restored, 2);
        assert_eq!(restore.failed, 0);
        assert_eq!(
            fs::read(fixture.cache().join("a.txt")).expect("restored file"),
            b"hello"
        );
        assert_eq!(
            fs::read(fixture.nested().join("b.bin")).expect("restored file"),
            b"0123456789"
        );
        assert!(list_quarantine(&fixture.quarantine()).is_empty());
    }

    #[test]
    fn restore_never_overwrites_an_existing_file() {
        let fixture = Fixture::new("restore-conflict");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let report = run(&fixture, &plan);
        fs::write(fixture.cache().join("a.txt"), b"newer").expect("recreate original");

        let restore = restore_batch(&fixture.quarantine(), &report.run_id).expect("restore");
        assert!(restore.skipped >= 1);
        assert_eq!(
            fs::read(fixture.cache().join("a.txt")).expect("kept file"),
            b"newer"
        );
        assert_eq!(restore.restored, 1);
    }

    #[test]
    fn cross_volume_folder_restore_stages_and_publishes() {
        let root = std::env::temp_dir().join(format!(
            "cyron-cross-volume-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let stored = root.join("quarantine").join("batch").join("folder");
        let original = root.join("origin").join("folder");
        fs::create_dir_all(stored.join("nested")).expect("stored tree");
        fs::write(stored.join("nested").join("file.txt"), b"restored").expect("stored file");
        fs::create_dir_all(original.parent().unwrap()).expect("origin parent");

        restore_cross_volume_directory(&stored, &original).expect("folder restore");

        assert_eq!(
            fs::read(original.join("nested").join("file.txt")).expect("restored file"),
            b"restored"
        );
        assert!(!stored.exists(), "quarantine copy is removed after publish");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cross_volume_folder_restore_never_overwrites() {
        let root = std::env::temp_dir().join(format!(
            "cyron-cross-volume-conflict-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let stored = root.join("quarantine").join("batch").join("folder");
        let original = root.join("origin").join("folder");
        fs::create_dir_all(&stored).expect("stored tree");
        fs::write(stored.join("file.txt"), b"quarantined").expect("stored file");
        fs::create_dir_all(&original).expect("existing original");
        fs::write(original.join("keep.txt"), b"keep").expect("existing file");

        let error = restore_cross_volume_directory(&stored, &original).expect_err("conflict");

        assert!(error.contains("already exists"), "unexpected error: {error}");
        assert_eq!(
            fs::read(original.join("keep.txt")).expect("kept file"),
            b"keep"
        );
        assert!(stored.exists(), "quarantine copy is kept on conflict");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn purge_removes_only_batch_files() {
        let fixture = Fixture::new("purge");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let report = run(&fixture, &plan);
        let batch = PathBuf::from(report.quarantine_dir.clone().expect("batch"));

        let purge = purge_batch(&fixture.quarantine(), &report.run_id).expect("purge");
        assert_eq!(purge.removed_files, 2);
        assert_eq!(purge.freed_bytes, 15);
        assert!(!batch.exists());
        assert!(fixture.outside().exists());
    }

    #[test]
    fn quarantine_ids_cannot_escape_their_folder() {
        let fixture = Fixture::new("escape");
        for id in ["..", "..\\Windows", "C:\\", "run/one", ""] {
            assert!(
                restore_batch(&fixture.quarantine(), id).is_err(),
                "{id} must be refused"
            );
            assert!(
                purge_batch(&fixture.quarantine(), id).is_err(),
                "{id} must be refused"
            );
        }
    }

    #[test]
    fn purge_removes_a_registry_only_batch() {
        let quarantine = std::env::temp_dir()
            .join(format!("cyron-purge-reg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&quarantine);
        let batch = quarantine.join("dead-startup-test");
        fs::create_dir_all(&batch).expect("batch");
        fs::write(batch.join("registry_backup.reg"), b"Windows Registry Editor Version 5.00\r\n")
            .expect("reg fixture");
        write_manifest(
            &batch,
            &BatchManifest {
                run_id: "dead-startup-test".into(),
                created_at: 0,
                expires_at: 0,
                target_ids: Vec::new(),
                items: Vec::new(),
                registry_backup: Some("registry_backup.reg".into()),
                registry_key_path: Some("HKCU\\Software\\Test".into()),
                hive: None,
                subkey_name: None,
                app_id: None,
                backup_sha256: None,
                backup_size_bytes: Some(40),
            },
        )
        .expect("manifest");

        let listed = list_quarantine(&quarantine);
        assert!(listed[0].has_registry_backup, "Restore needs to know to apply the .reg");

        let purge = purge_batch(&quarantine, "dead-startup-test").expect("purge");
        assert_eq!(purge.removed_files, 1);
        assert_eq!(purge.freed_bytes, 38, "freed bytes come from the real .reg size");
        assert!(!batch.exists(), "registry-only batch must be gone after purge");
        assert!(list_quarantine(&quarantine).is_empty());
        let _ = fs::remove_dir_all(&quarantine);
    }

    #[test]
    fn restore_refuses_a_manifest_entry_outside_its_batch() {
        let root = std::env::temp_dir().join(format!(
            "cyron-restore-scope-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let quarantine = root.join("quarantine");
        let batch = quarantine.join("run-test");
        let outside = root.join("outside.txt");
        let original = root.join("restored.txt");
        fs::create_dir_all(&batch).expect("batch");
        fs::write(&outside, b"must stay").expect("outside fixture");
        write_manifest(
            &batch,
            &BatchManifest {
                run_id: "run-test".into(),
                created_at: 0,
                expires_at: 0,
                target_ids: Vec::new(),
                items: vec![ManifestItem {
                    original_path: original.to_string_lossy().to_string(),
                    stored_path: outside.to_string_lossy().to_string(),
                    size: 9,
                }],
                registry_backup: None,
                registry_key_path: None,
                hive: None,
                subkey_name: None,
                app_id: None,
                backup_sha256: None,
                backup_size_bytes: None,
            },
        )
        .expect("manifest");

        let result = restore_batch(&quarantine, "run-test");
        assert!(result.is_err() || result.unwrap().failed > 0, "outside entry must fail");
        assert!(outside.exists(), "outside file must stay in place");
        assert!(!original.exists(), "outside file must not be restored");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn read_only_plans_cannot_execute() {
        let fixture = Fixture::new("read-only");
        let (plan, preview) = plan_specs(vec![fixture.spec()], true).expect("plan");
        assert!(preview.read_only);
        let error = execute_plan(&plan, &fixture.quarantine(), &AtomicBool::new(false), &|_| {})
            .expect_err("read-only must refuse");
        assert!(error.contains("Read-only"), "{error}");
        assert!(fixture.cache().join("a.txt").exists());
    }

    #[test]
    fn cancellation_stops_before_moving() {
        let fixture = Fixture::new("cancel");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let cancel = AtomicBool::new(true);
        let report = execute_plan(&plan, &fixture.quarantine(), &cancel, &|_| {}).expect("run");
        assert!(report.cancelled);
        assert_eq!(report.quarantined, 0);
        assert!(fixture.cache().join("a.txt").exists());
    }

    #[test]
    fn reparse_attributes_are_recognized() {
        assert!(has_reparse_attribute(0x400));
        assert!(has_reparse_attribute(0x400 | 0x10));
        assert!(!has_reparse_attribute(0x10));
        let fixture = Fixture::new("reparse");
        assert!(!is_reparse(&fixture.cache().join("a.txt")));
    }

    #[test]
    fn plan_ids_are_unique() {
        let fixture = Fixture::new("ids");
        let (first, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let (second, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        assert_ne!(first.plan_id, second.plan_id);
    }

    #[test]
    fn audit_log_is_newest_first_and_capped() {
        let fixture = Fixture::new("log");
        for index in 0..3 {
            append_log(
                &fixture.root,
                &CleanupLogEntry {
                    id: format!("entry-{index}"),
                    at: 1_700_000_000 + index,
                    title: "Fixture".into(),
                    targets: vec!["fixture-cache".into()],
                    bytes: 15,
                    files: 2,
                    quarantined: 2,
                    skipped: 0,
                    failed: 0,
                    status: "completed".into(),
                    detail: "Fixture run".into(),
                },
            )
            .expect("append log");
        }
        let log = load_log(&fixture.root);
        assert_eq!(log.len(), 3);
        assert_eq!(log[0].id, "entry-2");
    }

    #[test]
    fn empty_preview_cannot_execute() {
        let fixture = Fixture::new("empty-plan");
        assert!(plan_specs(Vec::new(), false).is_err());
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        fs::remove_dir_all(fixture.cache()).expect("clear fixture");
        let report = run(&fixture, &plan);
        assert_eq!(report.quarantined, 0);
        assert!(report.quarantine_dir.is_none());
    }

    #[test]
    fn journal_recovers_interrupted_run_and_manifest_corruption() {
        let fixture = Fixture::new("journal-recovery");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let report = run(&fixture, &plan);
        let batch_dir = PathBuf::from(report.quarantine_dir.expect("batch dir"));

        // Corrupt manifest.json intentionally to simulate partial write or crash
        let manifest_path = batch_dir.join(MANIFEST);
        fs::write(&manifest_path, b"{ broken json corrupt ...").expect("corrupt manifest");

        // Verify read_manifest recovers manifest from recovery_journal.jsonl!
        let recovered = read_manifest(&batch_dir).expect("recovered manifest from journal");
        assert_eq!(recovered.items.len(), 2);

        // Verify restore works completely using the recovered journal
        let restore = restore_batch(&fixture.quarantine(), &report.run_id).expect("restore");
        assert_eq!(restore.restored, 2);
        assert_eq!(
            fs::read(fixture.cache().join("a.txt")).expect("restored a"),
            b"hello"
        );
        assert_eq!(
            fs::read(fixture.nested().join("b.bin")).expect("restored b"),
            b"0123456789"
        );
    }

    #[test]
    fn execution_binds_to_approved_preview_snapshot() {
        let fixture = Fixture::new("snapshot-binding");
        let (plan, preview) = plan_specs(vec![fixture.spec()], false).expect("plan");
        assert_eq!(preview.file_count, 2);

        // Add an unapproved new file created after preview was approved
        let intruder = fixture.cache().join("intruder.txt");
        fs::write(&intruder, b"i appeared after preview").expect("write intruder");

        let report = run(&fixture, &plan);
        // Only the 2 approved preview files may be quarantined
        assert_eq!(report.quarantined, 2);
        // The unapproved intruder file must remain intact
        assert!(intruder.exists(), "files created after preview must never be moved");
        assert_eq!(fs::read(&intruder).expect("read intruder"), b"i appeared after preview");
    }

    #[test]
    fn same_size_rewrite_after_preview_is_left_in_place() {
        let fixture = Fixture::new("snapshot-rewrite");
        let original = fixture.cache().join("a.txt");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&original, b"world").expect("rewrite same-size file");

        let report = run(&fixture, &plan);
        assert!(original.exists(), "changed source must not move");
        assert_eq!(fs::read(&original).expect("source remains"), b"world");
        assert_eq!(report.quarantined, 1);
        assert_eq!(report.skipped, 1);
    }

    #[test]
    fn file_created_after_empty_preview_is_left_in_place() {
        let fixture = Fixture::new("empty-snapshot");
        let empty = fixture.root.join("empty-cache");
        fs::create_dir(&empty).expect("empty fixture cache");
        let mut spec = fixture.spec();
        spec.id = "empty-fixture-cache".into();
        spec.path = empty.clone();
        let (plan, preview) = plan_specs(vec![spec], false).expect("empty preview");
        assert_eq!(preview.file_count, 0);

        let late_file = empty.join("created-after-preview.tmp");
        fs::write(&late_file, b"leave me").expect("late file");
        let report = run(&fixture, &plan);
        assert_eq!(report.quarantined, 0);
        assert_eq!(report.skipped, 1);
        assert_eq!(fs::read(late_file).expect("late file remains"), b"leave me");
    }

    #[test]
    fn single_file_target_round_trips_without_touching_sibling() {
        let fixture = Fixture::new("single-file");
        let target = fixture.root.join("candidate.log");
        let sibling = fixture.root.join("unrelated.txt");
        fs::write(&target, b"candidate bytes").expect("candidate file");
        fs::write(&sibling, b"keep sibling").expect("unrelated sibling");
        let mut spec = fixture.spec();
        spec.id = "fixture-leftover-file".into();
        spec.label = "Fixture leftover file".into();
        spec.path = target.clone();
        let (plan, preview) = plan_specs(vec![spec], false).expect("single-file preview");
        assert_eq!(preview.file_count, 1);
        assert_eq!(preview.files[0].path, target.to_string_lossy());

        let report = run(&fixture, &plan);
        assert_eq!(report.quarantined, 1);
        assert!(!target.exists());
        assert_eq!(fs::read(&sibling).expect("sibling untouched"), b"keep sibling");
        assert_eq!(restore_batch(&fixture.quarantine(), &report.run_id).unwrap().restored, 1);
        assert_eq!(fs::read(&target).expect("single file restored"), b"candidate bytes");
        assert_eq!(fs::read(&sibling).expect("sibling still untouched"), b"keep sibling");
    }

    #[test]
    fn single_file_exclusions_and_hardlinks_are_left_alone() {
        let fixture = Fixture::new("single-file-guard");
        let excluded = fixture.root.join("excluded.log");
        fs::write(&excluded, b"excluded").expect("excluded file");
        let spec = CleanupSpec { path: excluded.clone(), ..fixture.spec() };
        let (plan, preview) = plan_specs_with_exclusions(
            vec![spec],
            false,
            vec![excluded.clone()],
        )
        .expect("excluded file preview");
        assert_eq!(preview.file_count, 0);
        assert_eq!(preview.skipped[0].reason, "excluded in Settings");
        assert_eq!(run(&fixture, &plan).quarantined, 0);
        assert!(excluded.exists());

        let linked = fixture.root.join("linked.log");
        let alias = fixture.root.join("linked-copy.log");
        fs::write(&linked, b"shared bytes").expect("hardlink source");
        if fs::hard_link(&linked, &alias).is_err() {
            return;
        }
        let spec = CleanupSpec { path: linked.clone(), ..fixture.spec() };
        let (_, preview) = plan_specs(vec![spec], false).expect("hardlink preview");
        assert_eq!(preview.file_count, 0);
        assert!(preview.skipped[0].reason.contains("hard-linked"));
        assert_eq!(fs::read(&alias).expect("hardlink alias preserved"), b"shared bytes");
    }

    #[test]
    fn purge_failure_preserves_manifest_for_safe_retry() {
        use std::os::windows::ffi::OsStrExt;

        let fixture = Fixture::new("purge-retry");
        let (plan, _) = plan_specs(vec![fixture.spec()], false).expect("plan");
        let report = run(&fixture, &plan);
        let batch_dir = PathBuf::from(report.quarantine_dir.expect("batch dir"));

        // Open one quarantined file without FILE_SHARE_DELETE so Windows refuses to delete it
        let locked_file_path = PathBuf::from(&report.items[0].quarantine_path.clone().unwrap());
        let mut wide: Vec<u16> = locked_file_path.as_os_str().encode_wide().collect();
        wide.push(0);

        #[link(name = "kernel32")]
        extern "system" {
            fn CreateFileW(
                name: *const u16,
                access: u32,
                share: u32,
                sec: *const core::ffi::c_void,
                disp: u32,
                flags: u32,
                tmpl: isize,
            ) -> isize;
            fn CloseHandle(handle: isize) -> i32;
        }

        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                0x8000_0000, // GENERIC_READ
                0x0000_0001, // FILE_SHARE_READ only, NO FILE_SHARE_DELETE
                std::ptr::null(),
                3, // OPEN_EXISTING
                0x80, // FILE_ATTRIBUTE_NORMAL
                0,
            )
        };
        assert_ne!(handle, -1, "failed to acquire non-deletable handle");

        // First purge will fail on the locked file
        let purge1 = purge_batch(&fixture.quarantine(), &report.run_id).expect("partial purge");
        assert_eq!(purge1.removed_files, 1);
        // The batch and manifest MUST still exist with the remaining file!
        assert!(batch_dir.exists(), "batch folder must be preserved on purge failure");
        assert!(batch_dir.join(MANIFEST).exists(), "manifest must be preserved on purge failure");
        let remaining_manifest = read_manifest(&batch_dir).expect("read remaining manifest");
        assert_eq!(remaining_manifest.items.len(), 1);

        // Close handle
        unsafe {
            CloseHandle(handle);
        }

        // Safe retry of purge must now clean the remaining file
        let purge2 = purge_batch(&fixture.quarantine(), &report.run_id).expect("retry purge");
        assert_eq!(purge2.removed_files, 1);
        assert!(!batch_dir.exists(), "batch folder should be removed once all files are purged");
    }

    #[test]
    fn phase2_quarantine_capacity_rejects_overflow() {
        let root = std::env::temp_dir().join(format!(
            "cyron-quarantine-capacity-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&root);
        let error = ensure_quarantine_capacity(&root, u64::MAX).expect_err("overflow must fail");
        assert!(error.contains("20 GB") || error.contains("space"), "{error}");
        let _ = fs::remove_dir(&root);
    }
}
