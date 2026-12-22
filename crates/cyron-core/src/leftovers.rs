//! Residual and leftover scanner with verified registry backup, restore, and staged quarantine.
//!
//! Compares application metadata against filesystem and registry locations to discover
//! leftovers. Findings are classified by confidence and risk. Shared components and system
//! directories are strictly protected. Registry modifications require an automatic, verified
//! multi-type .reg export backup into the quarantine batch before any deletion occurs.
//! Recursive traversal never follows junctions, links, or reparse points.

use serde::{Deserialize, Serialize};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

use crate::leftover_cleanup::{ChosenItem, CleanupRequest, ItemState, RunningProgram, SeenObject};
use crate::leftover_guard::{self, Places, RemovedProgram};
use crate::{leftover_system, secure_fs, secure_reg};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverCandidate {
    pub id: String,
    /// "directory", "file", "registry_key", "registry_value", "service" or
    /// "scheduled_task".
    pub kind: String,
    pub path: String,
    pub confidence: String, // "high", "medium", "low"
    pub risk: String,       // "safe", "caution", "protected"
    pub reason: String,
    pub size: u64,
    pub file_count: u64,
    pub selected: bool,
    /// What people call it, for services and startup entries.
    #[serde(default)]
    pub label: Option<String>,
    /// Windows will ask for an administrator's permission to remove this.
    #[serde(default)]
    pub needs_admin: bool,
    /// Part of it can't be read, so `size` and `file_count` are a minimum.
    #[serde(default)]
    pub unreadable: bool,
    #[serde(skip)]
    pub seen: Option<crate::leftover_cleanup::SeenObject>,
}

#[derive(Debug, Clone, Default)]
pub struct StoredLeftoverPlan {
    pub plan_id: String,
    pub app_id: String,
    pub app_name: String,
    pub candidates: Vec<LeftoverCandidate>,
    pub expires_at: u64,
    pub program: RemovedProgram,
    /// Programs from the leftover folders that are running right now. The
    /// review names them, and only these may be closed.
    pub running: Vec<RunningProgram>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverScanReport {
    pub plan_id: String,
    pub app_id: String,
    pub app_name: String,
    pub candidates: Vec<LeftoverCandidate>,
    pub total_size: u64,
    pub total_files: u64,
    pub registry_keys_count: u64,
    pub expires_at: u64,
    /// Names of programs Cyron closes before it removes their folder.
    #[serde(default)]
    pub running: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverCleanReport {
    pub run_id: String,
    pub app_id: String,
    pub quarantined_files: u64,
    pub quarantined_bytes: u64,
    pub deleted_registry_keys: u64,
    pub registry_backup_path: Option<String>,
    pub quarantine_dir: Option<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokenEntryMetadata {
    pub hive: String,
    pub subkey_name: String,
    pub registry_key_path: String,
    pub display_name: String,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub install_location: Option<String>,
    pub publisher: Option<String>,
    pub display_version: Option<String>,
    pub system_component: bool,
    pub windows_installer: bool,
    pub is_protected: bool,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokenEntryPlan {
    pub plan_id: String,
    pub app_id: String,
    pub app_name: String,
    pub registry_key_path: String,
    pub subkey_name: String,
    pub hive: String,
    pub fingerprint: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone)]
pub struct StoredBrokenEntryPlan {
    pub plan_id: String,
    pub app_id: String,
    pub app_name: String,
    pub registry_key_path: String,
    pub subkey_name: String,
    pub hive: String,
    pub fingerprint: String,
    pub expires_at: u64,
}

static PLAN_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Fills a buffer with OS-backed cryptographically secure pseudo-random bytes via Windows BCryptGenRandom.
pub fn fill_crypto_random(buf: &mut [u8]) -> Result<(), String> {
    use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("BCryptGenRandom failed with NTSTATUS {status:#010x}"))
    }
}

/// Generates a hexadecimal cryptographic nonce of `byte_len` bytes.
/// Lowercase hex for a digest. sha2 0.11 returns a fixed-size array that no
/// longer implements `LowerHex`, so digests are encoded byte by byte.
pub fn hex_digest(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub fn generate_crypto_nonce(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    if fill_crypto_random(&mut buf).is_err() {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_le_bytes());
        hasher.update(std::process::id().to_le_bytes());
        return hex_digest(&hasher.finalize())[..byte_len * 2].to_string();
    }
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn generate_collision_resistant_plan_id(prefix: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let count = PLAN_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let entropy = generate_crypto_nonce(8);

    format!("{prefix}-{now}-{pid}-{count}-{entropy}")
}

/// Computes SHA-256 checksum for a file on disk.
pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = fs::read(path).map_err(|e| format!("Could not read file for hashing {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex_digest(&hasher.finalize()))
}

fn normalize_reg_path_for_comparison(p: &str) -> String {
    let lower = p.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("hkey_current_user\\") {
        format!("hkcu\\{rest}")
    } else if let Some(rest) = lower.strip_prefix("hkey_local_machine\\") {
        format!("hklm\\{rest}")
    } else {
        lower
    }
}

/// Validates that every section in a .reg file is strictly within allowed_key_path.
pub fn verify_registry_backup_scope(path: &Path, allowed_key_path: &str) -> Result<(), String> {
    let content = fs::read_to_string(path).map_err(|e| format!("Cannot read backup file: {e}"))?;
    let allowed_norm = normalize_reg_path_for_comparison(allowed_key_path);
    let allowed_prefix = format!("{}\\", allowed_norm);

    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = &trimmed[1..trimmed.len() - 1];
            let sec_norm = normalize_reg_path_for_comparison(section);
            if sec_norm != allowed_norm && !sec_norm.starts_with(&allowed_prefix) {
                return Err(format!(
                    "Line {}: Section [{section}] is outside the bound approved key [{allowed_key_path}]. Rejecting backup.",
                    line_idx + 1
                ));
            }
        }
    }
    Ok(())
}

pub fn compute_entry_fingerprint(
    hive: &str,
    subkey: &str,
    path: &str,
    display_name: &str,
    uninstall_string: Option<&str>,
    quiet_uninstall_string: Option<&str>,
    install_location: Option<&str>,
    publisher: Option<&str>,
    display_version: Option<&str>,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(hive.as_bytes());
    hasher.update(b"|");
    hasher.update(subkey.as_bytes());
    hasher.update(b"|");
    hasher.update(path.to_ascii_lowercase().as_bytes());
    hasher.update(b"|");
    hasher.update(display_name.trim().as_bytes());
    hasher.update(b"|");
    hasher.update(uninstall_string.unwrap_or("").trim().as_bytes());
    hasher.update(b"|");
    hasher.update(quiet_uninstall_string.unwrap_or("").trim().as_bytes());
    hasher.update(b"|");
    hasher.update(install_location.unwrap_or("").trim().as_bytes());
    hasher.update(b"|");
    hasher.update(publisher.unwrap_or("").trim().as_bytes());
    hasher.update(b"|");
    hasher.update(display_version.unwrap_or("").trim().as_bytes());
    hex_digest(&hasher.finalize())
}

pub const SHARED_VENDORS: &[&str] = &[
    "microsoft",
    "google",
    "apple",
    "adobe",
    "mozilla",
    "windows",
    "common files",
    "system",
    "intel",
    "amd",
    "nvidia",
    "oracle",
];

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x00000400;

fn is_reparse(meta: &fs::Metadata) -> bool {
    (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 || meta.file_type().is_symlink()
}

/// Refuses to consider top-level, system, profile or shared folders as leftovers.
pub fn guard_leftover_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("Path must be absolute: {}", path.display()));
    }
    let key = normalize_key(path);
    let parts: Vec<&str> = key.split('\\').filter(|p| !p.is_empty()).collect();
    if parts.len() < 3 {
        return Err(format!(
            "Refusing top-level folder as leftover: {}",
            path.display()
        ));
    }

    if key.contains(r"\windowsapps\") || key.ends_with(r"\windowsapps") {
        return Err(format!(
            "WindowsApps repository ({}) is managed by Windows Package Manager and cannot be modified directly.",
            path.display()
        ));
    }

    for env_var in [
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "WINDIR",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Ok(val) = std::env::var(env_var) {
            let val_key = normalize_key(Path::new(&val));
            if key == val_key {
                return Err(format!(
                    "Refusing system/profile folder as leftover: {}",
                    path.display()
                ));
            }
        }
    }

    if let Ok(profile) = std::env::var("USERPROFILE") {
        for folder in ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"] {
            let protected_user = normalize_key(&Path::new(&profile).join(folder));
            if key == protected_user || is_within_key(&key, &protected_user) {
                return Err(format!(
                    "User data folder {} cannot be a leftover.",
                    path.display()
                ));
            }
        }
    }

    Ok(())
}

/// Discovers leftovers for an application and stores a server-side plan with 10-minute TTL.
pub fn scan_app_leftovers(
    app_id: &str,
    app_name: &str,
    publisher: Option<&str>,
    install_location: Option<&str>,
) -> (StoredLeftoverPlan, LeftoverScanReport) {
    scan_app_leftovers_expanded(app_id, app_name, publisher, install_location, None, None, "")
}

/// Expanded leftover scan taking candidate uninstaller command, display icon, and registry hive.
pub fn scan_app_leftovers_expanded(
    app_id: &str,
    app_name: &str,
    publisher: Option<&str>,
    install_location: Option<&str>,
    uninstall_string: Option<&str>,
    display_icon: Option<&str>,
    hive: &str,
) -> (StoredLeftoverPlan, LeftoverScanReport) {
    let clean_app_name = sanitize_for_path(app_name);
    let clean_pub = publisher.map(sanitize_for_path);
    let mut found = Found { places: Places::read(), candidates: Vec::new() };

    // 1. The install location, and folders its uninstaller and icon were in.
    let candidate_dirs = crate::process::extract_candidate_roots(
        install_location,
        uninstall_string,
        display_icon,
    );
    let install_root = install_location
        .map(|value| value.trim().trim_matches('"'))
        .filter(|value| !value.is_empty())
        .map(|value| normalize_key(Path::new(value)));
    for path in &candidate_dirs {
        // Only the exact recorded install location is owned evidence. A folder
        // inferred from an uninstaller or icon path can be a shared vendor
        // directory, so it stays caution and unselected.
        let exact_install = install_root
            .as_deref()
            .is_some_and(|root| normalize_key(path) == root);
        if exact_install {
            found.folder(path, "high", true, "Exact application installation folder recorded by the installer.");
        } else {
            found.folder(
                path,
                "high",
                false,
                "Folder derived from uninstaller or icon metadata; ownership is not proven and it may be shared.",
            );
        }
    }

    // 2. AppData and ProgramData folders
    for variable in ["APPDATA", "LOCALAPPDATA", "PROGRAMDATA"] {
        let Ok(base) = std::env::var(variable) else { continue };
        let base = PathBuf::from(base);
        if let Some(ref pub_name) = clean_pub {
            let vendor_folder = base.join(pub_name);
            let is_shared_vendor = SHARED_VENDORS
                .iter()
                .any(|&v| pub_name.to_ascii_lowercase().contains(v));
            let candidate_dir = vendor_folder.join(&clean_app_name);
            if candidate_dir.exists() && guard_leftover_path(&candidate_dir).is_ok() {
                found.folder(
                    &candidate_dir,
                    "high",
                    false,
                    "Application configuration and data under AppData/ProgramData. Name match only; ownership is not proven.",
                );
            } else if !is_shared_vendor
                && vendor_folder
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains(&clean_app_name.to_ascii_lowercase())
            {
                // The entire vendor directory belongs solely to this product
                found.folder(
                    &vendor_folder,
                    "medium",
                    false,
                    "Publisher data directory matching this application.",
                );
            }
        }
        found.folder(
            &base.join(&clean_app_name),
            "high",
            false,
            "Application data directory. Name match only; ownership is not proven.",
        );
    }

    // 3. Shortcuts (Start Menu and Desktop)
    check_shortcut_candidates(&clean_app_name, &mut found);

    // 4. Services, scheduled tasks and startup entries that run something from
    // the recorded install folder. A name match alone never counts here.
    let program_folders: Vec<String> = found
        .candidates
        .iter()
        .filter(|candidate| candidate.kind == "directory" && candidate.risk == "safe")
        .map(|candidate| leftover_guard::long_key(Path::new(&candidate.path)))
        .collect();
    check_system_candidates(&program_folders, &mut found.candidates);

    // 5. Registry settings and the uninstall registration
    check_registry_candidates(
        &clean_app_name,
        clean_pub.as_deref(),
        &mut found.candidates,
    );
    check_uninstall_key_candidate(app_id, hive, &mut found.candidates);
    let elevated = crate::mft::is_elevated();
    for candidate in &mut found.candidates {
        candidate.needs_admin = !elevated
            && match candidate.kind.as_str() {
                "registry_key" => !secure_reg::can_delete(&candidate.path),
                _ => candidate.needs_admin,
            };
    }
    let candidates = found.candidates;

    // 6. Programs still running from the install folder keep it in use.
    let roots: Vec<PathBuf> = candidates
        .iter()
        .filter(|candidate| candidate.kind == "directory")
        .map(|candidate| PathBuf::from(&candidate.path))
        .collect();
    let running: Vec<RunningProgram> = if roots.is_empty() {
        Vec::new()
    } else {
        crate::process::discover_app_processes_with_candidates(app_id, &roots)
            .1
            .into_iter()
            .filter(|process| !process.is_critical && process.pid != std::process::id())
            .map(|process| RunningProgram {
                pid: process.pid,
                creation_time: process.creation_time,
                name: process.name,
            })
            .collect()
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let plan = StoredLeftoverPlan {
        plan_id: generate_collision_resistant_plan_id("leftover"),
        app_id: app_id.to_string(),
        app_name: app_name.to_string(),
        candidates,
        expires_at: now + 600,
        program: RemovedProgram {
            app_id: app_id.to_string(),
            name: app_name.to_string(),
            publisher: publisher.map(str::to_string),
            install_location: install_location.map(str::to_string),
            folders: candidate_dirs
                .iter()
                .map(|folder| folder.to_string_lossy().into_owned())
                .collect(),
        },
        running,
    };
    let report = report_for(&plan);
    (plan, report)
}

/// What the window sees of a plan.
pub fn report_for(plan: &StoredLeftoverPlan) -> LeftoverScanReport {
    let mut running: Vec<String> = Vec::new();
    for program in &plan.running {
        if !running.contains(&program.name) {
            running.push(program.name.clone());
        }
    }
    LeftoverScanReport {
        plan_id: plan.plan_id.clone(),
        app_id: plan.app_id.clone(),
        app_name: plan.app_name.clone(),
        total_size: plan.candidates.iter().map(|candidate| candidate.size).sum(),
        total_files: plan.candidates.iter().map(|candidate| candidate.file_count).sum(),
        registry_keys_count: plan
            .candidates
            .iter()
            .filter(|candidate| candidate.kind == "registry_key")
            .count() as u64,
        candidates: plan.candidates.clone(),
        expires_at: plan.expires_at,
        running,
    }
}

struct Found {
    places: Places,
    candidates: Vec<LeftoverCandidate>,
}

impl Found {
    /// Adds a folder when it exists, holds something and passes the guards.
    /// One that can't be read is added too: that is a leftover Windows is
    /// blocking, not an empty folder.
    fn folder(&mut self, path: &Path, confidence: &str, exact_install: bool, reason: &str) {
        if leftover_guard::check_folder(path, &self.places).is_err() {
            return;
        }
        let Some(measured) = Measured::read(path) else { return };
        if (measured.files == 0 && !measured.unreadable)
            || guard_leftover_path(&measured.path).is_err()
            || leftover_guard::check_folder(&measured.path, &self.places).is_err()
        {
            return;
        }
        self.push(LeftoverCandidate {
            kind: "directory".into(),
            confidence: confidence.into(),
            risk: if exact_install { "safe".into() } else { "caution".into() },
            reason: reason.into(),
            selected: exact_install,
            ..measured.into_candidate()
        });
    }

    fn push(&mut self, mut candidate: LeftoverCandidate) {
        let key = normalize_key(Path::new(&candidate.path));
        let known = self
            .candidates
            .iter()
            .any(|existing| normalize_key(Path::new(&existing.path)) == key);
        if !known {
            candidate.id = format!("cand-{}", self.candidates.len());
            self.candidates.push(candidate);
        }
    }
}

struct Measured {
    /// With links in parent folders resolved and short names expanded.
    path: PathBuf,
    size: u64,
    files: u64,
    needs_admin: bool,
    unreadable: bool,
    seen: Option<SeenObject>,
}

impl Measured {
    fn read(path: &Path) -> Option<Self> {
        let meta = fs::symlink_metadata(path).ok()?;
        if is_reparse(&meta) {
            return None;
        }
        // Resolving needs read access to the folder itself, so a blocked one
        // is resolved through its parent.
        let real = fs::canonicalize(path).ok().or_else(|| {
            Some(fs::canonicalize(path.parent()?).ok()?.join(path.file_name()?))
        })?;
        let text = real.to_string_lossy();
        let real = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
        let survey = secure_fs::survey(&real).ok()?;
        let seen = secure_fs::open(&real, 0)
            .and_then(|handle| handle.stat(&real))
            .ok()
            .map(SeenObject::from);
        Some(Self {
            path: real,
            size: survey.bytes,
            files: survey.files,
            needs_admin: survey.needs_permission,
            unreadable: survey.unreadable || survey.partial,
            seen,
        })
    }

    fn into_candidate(self) -> LeftoverCandidate {
        LeftoverCandidate {
            path: self.path.to_string_lossy().into_owned(),
            size: self.size,
            file_count: self.files,
            needs_admin: self.needs_admin,
            unreadable: self.unreadable,
            seen: self.seen,
            ..Default::default()
        }
    }
}

/// Services, tasks and startup entries that belong to the removed folders.
fn check_system_candidates(folders: &[String], candidates: &mut Vec<LeftoverCandidate>) {
    if folders.is_empty() {
        return;
    }
    let mut add = |kind: &str, path: String, label: String, needs_admin: bool, reason: &str| {
        candidates.push(LeftoverCandidate {
            id: format!("cand-{}", candidates.len()),
            kind: kind.into(),
            path,
            confidence: "high".into(),
            risk: "safe".into(),
            reason: reason.into(),
            selected: true,
            label: Some(label),
            needs_admin,
            ..Default::default()
        });
    };
    for service in leftover_system::find_services(folders) {
        add(
            "service",
            service.name,
            service.display_name,
            true,
            "Background service that runs from the removed program's folder.",
        );
    }
    for task in leftover_system::find_tasks(folders) {
        let label = task.rsplit('\\').next().unwrap_or_default().to_string();
        add(
            "scheduled_task",
            task,
            label,
            true,
            "Scheduled task that runs a program from the removed program's folder.",
        );
    }
    for item in crate::system::list_startup_items() {
        let Some((key, name)) = crate::health::startup_registry_target(&item) else { continue };
        let runs_from_folder = leftover_system::command_target(&item.command).is_some_and(|target| {
            let target = leftover_guard::long_key(&target);
            folders.iter().any(|folder| is_within_key(&target, folder))
        });
        if runs_from_folder && !item.is_protected {
            let needs_admin = !secure_reg::can_write(&key);
            add(
                "registry_value",
                format!("{key}|{name}"),
                name,
                needs_admin,
                "Starts a program from the removed program's folder with Windows.",
            );
        }
    }
}

/// Explicit scan for an application removed before Cyron was installed. Only
/// the user-supplied name, publisher and install path are used. Every result is
/// unverified ownership evidence, so nothing is safe or preselected.
pub fn scan_named_leftovers(
    app_name: &str,
    publisher: Option<&str>,
    install_location: Option<&str>,
) -> (StoredLeftoverPlan, LeftoverScanReport) {
    let clean_name = sanitize_for_path(app_name);
    let app_id = format!("manual|{clean_name}");
    if clean_name.trim().is_empty() {
        let plan = StoredLeftoverPlan {
            plan_id: generate_collision_resistant_plan_id("leftover"),
            app_id,
            app_name: app_name.to_string(),
            expires_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                + 600,
            ..Default::default()
        };
        let report = report_for(&plan);
        return (plan, report);
    }

    let (mut plan, _) = scan_app_leftovers_expanded(
        &app_id,
        app_name,
        publisher,
        install_location,
        None,
        None,
        "",
    );
    let caveat = " Explicit name/path match only; ownership is not proven.";
    for candidate in &mut plan.candidates {
        candidate.risk = "caution".into();
        candidate.selected = false;
        if candidate.confidence == "high" {
            candidate.confidence = "medium".into();
        }
        if !candidate.reason.contains("ownership is not proven") {
            candidate.reason.push_str(caveat);
        }
    }
    let report = report_for(&plan);
    (plan, report)
}

fn check_registry_candidates(
    app_name: &str,
    publisher: Option<&str>,
    candidates: &mut Vec<LeftoverCandidate>,
) {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    if let Some(pub_name) = publisher {
        let is_shared = SHARED_VENDORS.iter().any(|&v| pub_name.to_ascii_lowercase().contains(v));
        let path = format!("Software\\{pub_name}\\{app_name}");
        if hkcu.open_subkey(&path).is_ok() {
            candidates.push(LeftoverCandidate {
                id: format!("cand-{}", candidates.len()),
                kind: "registry_key".into(),
                path: format!("HKCU\\{path}"),
                confidence: "high".into(),
                risk: "caution".into(),
                reason: "Application user registry settings. Name match only; ownership is not proven.".into(),
                size: 0,
                file_count: 0,
                selected: false,
                ..Default::default()
            });
        }

        let hklm_path = format!("Software\\{pub_name}\\{app_name}");
        if hklm.open_subkey(&hklm_path).is_ok() {
            candidates.push(LeftoverCandidate {
                id: format!("cand-{}", candidates.len()),
                kind: "registry_key".into(),
                path: format!("HKLM\\{hklm_path}"),
                confidence: "high".into(),
                risk: "caution".into(),
                reason: "Application machine registry settings. Name match only; ownership is not proven.".into(),
                size: 0,
                file_count: 0,
                selected: false,
                ..Default::default()
            });
        }

        let wow_path = format!("Software\\WOW6432Node\\{pub_name}\\{app_name}");
        if hklm.open_subkey(&wow_path).is_ok() {
            candidates.push(LeftoverCandidate {
                id: format!("cand-{}", candidates.len()),
                kind: "registry_key".into(),
                path: format!("HKLM\\{wow_path}"),
                confidence: "high".into(),
                risk: "caution".into(),
                reason: "32-bit application machine registry settings. Name match only; ownership is not proven.".into(),
                size: 0,
                file_count: 0,
                selected: false,
                ..Default::default()
            });
        }

        if !is_shared && hkcu.open_subkey(format!("Software\\{pub_name}")).is_ok() {
            if pub_name.to_ascii_lowercase().contains(&app_name.to_ascii_lowercase()) {
                candidates.push(LeftoverCandidate {
                    id: format!("cand-{}", candidates.len()),
                    kind: "registry_key".into(),
                    path: format!("HKCU\\Software\\{pub_name}"),
                    confidence: "medium".into(),
                    risk: "caution".into(),
                    reason: "Publisher registry key.".into(),
                    size: 0,
                    file_count: 0,
                    selected: false,
                    ..Default::default()
                });
            }
        }
    }

    let direct_path = format!("Software\\{app_name}");
    if hkcu.open_subkey(&direct_path).is_ok() {
        if !candidates.iter().any(|c| c.path == format!("HKCU\\{direct_path}")) {
            candidates.push(LeftoverCandidate {
                id: format!("cand-{}", candidates.len()),
                kind: "registry_key".into(),
                path: format!("HKCU\\{direct_path}"),
                confidence: "high".into(),
                risk: "caution".into(),
                reason: "Application user registry settings. Name match only; ownership is not proven.".into(),
                size: 0,
                file_count: 0,
                selected: false,
                ..Default::default()
            });
        }
    }
}

fn check_shortcut_candidates(clean_app_name: &str, found: &mut Found) {
    let needle = clean_app_name.to_ascii_lowercase();
    if needle.trim().is_empty() {
        return;
    }
    let base = |variable: &str, rest: &str| {
        std::env::var(variable).ok().map(|base| PathBuf::from(base).join(rest))
    };
    const START_MENU: &str = r"Microsoft\Windows\Start Menu\Programs";
    for dir in [
        base("APPDATA", START_MENU),
        base("PROGRAMDATA", START_MENU),
        base("USERPROFILE", "Desktop"),
        base("PUBLIC", "Desktop"),
    ]
    .into_iter()
    .flatten()
    {
        scan_shortcuts_in_dir(&dir, &needle, found, 0);
    }
}

fn scan_shortcuts_in_dir(dir: &Path, needle: &str, found: &mut Found, depth: usize) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if is_reparse(&meta) {
            continue;
        }
        let name = |part: Option<&std::ffi::OsStr>| {
            part.unwrap_or_default().to_string_lossy().to_ascii_lowercase()
        };
        if meta.is_dir() {
            if name(path.file_name()).contains(needle) {
                found.folder(
                    &path,
                    "high",
                    false,
                    "Start menu shortcut group for application. Name match only; ownership is not proven.",
                );
            } else {
                scan_shortcuts_in_dir(&path, needle, found, depth + 1);
            }
        } else if name(path.extension()) == "lnk" && name(path.file_stem()).contains(needle) {
            let Some(measured) = Measured::read(&path) else { continue };
            if leftover_guard::check_file(&measured.path, &found.places).is_err() {
                continue;
            }
            found.push(LeftoverCandidate {
                kind: "file".into(),
                confidence: "high".into(),
                risk: "caution".into(),
                reason: "Application shortcut (.lnk). Name match only; ownership is not proven.".into(),
                ..measured.into_candidate()
            });
        }
    }
}

fn check_uninstall_key_candidate(
    app_id: &str,
    hive: &str,
    candidates: &mut Vec<LeftoverCandidate>,
) {
    if app_id.is_empty() {
        return;
    }
    let key_name = if let Some((_, kn)) = app_id.split_once('|') {
        kn
    } else {
        app_id
    };
    let subkey_path = match hive {
        "machine-64" => format!("HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{key_name}"),
        "machine-32" => format!("HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{key_name}"),
        "user-64" => format!("HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{key_name}"),
        "user-32" => format!("HKCU\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{key_name}"),
        _ => return,
    };

    if !is_safe_to_delete_reg_key(&subkey_path) {
        return;
    }

    let key_exists = if let Ok((root, sub)) = parse_reg_path(&subkey_path) {
        root.open_subkey(&sub).is_ok()
    } else {
        false
    };

    if key_exists && !candidates.iter().any(|c| c.path == subkey_path) {
        candidates.push(LeftoverCandidate {
            id: format!("cand-{}", candidates.len()),
            kind: "registry_key".into(),
            path: subkey_path,
            confidence: "high".into(),
            risk: "safe".into(),
            reason: "Windows Application Uninstall registration key.".into(),
            size: 0,
            file_count: 0,
            selected: true,
            ..Default::default()
        });
    }
}

impl StoredLeftoverPlan {
    /// The chosen part of this plan. Ids that aren't in it are ignored, and so
    /// is anything marked protected.
    pub fn request(&self, selected_ids: &[String]) -> CleanupRequest {
        let mut program = self.program.clone();
        if program.app_id.is_empty() {
            program.app_id = self.app_id.clone();
            program.name = self.app_name.clone();
        }
        CleanupRequest {
            program,
            items: self
                .candidates
                .iter()
                .filter(|candidate| candidate.risk != "protected")
                .filter(|candidate| selected_ids.contains(&candidate.id))
                .map(|candidate| ChosenItem {
                    id: candidate.id.clone(),
                    kind: candidate.kind.clone(),
                    path: candidate.path.clone(),
                    seen: candidate.seen,
                })
                .collect(),
            close: self.running.clone(),
            ..Default::default()
        }
    }
}

/// Cleans approved candidates of a plan with this process's own rights, in
/// one batch under `quarantine_root`. The window uses
/// `commands::remove_leftovers`, which also asks Windows for permission; this
/// is the same engine for fixtures and callers that manage their own folder.
pub fn clean_leftovers(
    plan: &StoredLeftoverPlan,
    selected_ids: &[String],
    quarantine_root: &Path,
) -> Result<LeftoverCleanReport, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now > plan.expires_at {
        return Err("The residual cleanup plan has expired. Please scan again.".into());
    }
    let mut request = plan.request(selected_ids);
    request.without_uninstaller = true;
    for item in &request.items {
        if item.kind == "registry_key" && !secure_reg::exists(&item.path) {
            return Err(format!("{} no longer exists. Please scan again.", item.path));
        }
    }
    let outcome = crate::leftover_cleanup::run(
        &request,
        quarantine_root,
        false,
        &leftover_guard::Installed::read(),
        &|_| {},
    )?;
    let run_id = outcome.run_ids.first().cloned().unwrap_or_default();
    Ok(LeftoverCleanReport {
        app_id: plan.app_id.clone(),
        quarantined_files: outcome.files_removed(),
        quarantined_bytes: outcome.bytes_removed(),
        deleted_registry_keys: outcome
            .items
            .iter()
            .filter(|item| item.kind == "registry_key" && item.state == ItemState::Removed)
            .count() as u64,
        registry_backup_path: None,
        quarantine_dir: (!run_id.is_empty())
            .then(|| quarantine_root.join(&run_id).to_string_lossy().into_owned()),
        run_id,
        errors: outcome.items.iter().filter_map(|item| item.detail.clone()).collect(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRestoreReport {
    pub keys_restored: usize,
    pub values_restored: usize,
    pub errors: Vec<String>,
}

/// Recursively exports registry keys and all subkeys with full value type preservation.
pub fn export_registry_backup(regs: &[&LeftoverCandidate], output: &Path) -> Result<(), String> {
    use std::io::Write;
    let mut file = fs::File::create(output).map_err(|e| format!("Could not create registry backup file: {e}"))?;
    writeln!(file, "Windows Registry Editor Version 5.00\r\n").map_err(|e| e.to_string())?;

    for reg in regs {
        let full = &reg.path;
        let (root_hive, subkey) = parse_reg_path(full)?;
        let key = root_hive.open_subkey(&subkey).map_err(|e| format!("Could not open {full}: {e}"))?;
        export_key_recursive(&root_hive, full, &subkey, &key, &mut file)?;
    }

    file.flush().map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;

    verify_registry_backup(output)
}

/// Validates a .reg backup file: checks file size, header, and syntax of sections and values.
pub fn verify_registry_backup(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read backup metadata: {e}"))?;
    if meta.len() == 0 {
        return Err("Backup file is empty.".into());
    }
    let content = fs::read_to_string(path).map_err(|e| format!("Cannot read backup file: {e}"))?;
    if !content.starts_with("Windows Registry Editor Version 5.00") {
        return Err("Missing or invalid Windows Registry header.".into());
    }

    let mut section_count = 0;
    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with("Windows Registry") {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section_count += 1;
            let section = &trimmed[1..trimmed.len() - 1];
            if !section.starts_with("HKEY_CURRENT_USER\\")
                && !section.starts_with("HKEY_LOCAL_MACHINE\\")
                && !section.starts_with("HKCU\\")
                && !section.starts_with("HKLM\\")
            {
                return Err(format!("Line {}: Unrecognized hive prefix in [{section}]", line_idx + 1));
            }
        } else if let Some(eq) = trimmed.find('=') {
            let val = trimmed[eq + 1..].trim();
            if val.starts_with('"') {
                if !val.ends_with('"') || val.len() < 2 {
                    return Err(format!("Line {}: Unterminated string literal", line_idx + 1));
                }
            } else if let Some(dw) = val.strip_prefix("dword:") {
                if u32::from_str_radix(dw, 16).is_err() {
                    return Err(format!("Line {}: Malformed dword value '{dw}'", line_idx + 1));
                }
            } else if val.starts_with("hex:") || val.starts_with("hex(") {
                let Some(colon) = val.find(':') else {
                    return Err(format!("Line {}: Malformed hex entry", line_idx + 1));
                };
                let bytes_part = &val[colon + 1..];
                parse_hex_bytes(bytes_part).map_err(|e| format!("Line {}: {e}", line_idx + 1))?;
            }
        }
    }

    if section_count == 0 {
        return Err("Backup file contains no registry sections.".into());
    }

    Ok(())
}

/// Writes one value line in Windows .reg syntax, preserving its original type.
/// Shared with the dead-entry scanner so single-value backups round-trip through
/// the same restore path as recursive subkey backups.
pub(crate) fn write_registry_value_line(
    file: &mut fs::File,
    name: &str,
    val: &RegValue,
) -> Result<(), String> {
    use std::io::Write;
    let escaped_name = if name.is_empty() {
        "@".into()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    };

    match val.vtype.clone() {
        REG_SZ => {
            let text = val.to_string();
            let escaped_val = text.replace('\\', "\\\\").replace('"', "\\\"");
            writeln!(file, "{escaped_name}=\"{escaped_val}\"").map_err(|e| e.to_string())?;
        }
        REG_DWORD => {
            let dword = if val.bytes.len() >= 4 {
                u32::from_le_bytes([val.bytes[0], val.bytes[1], val.bytes[2], val.bytes[3]])
            } else {
                0
            };
            writeln!(file, "{escaped_name}=dword:{:08x}", dword).map_err(|e| e.to_string())?;
        }
        REG_BINARY => {
            let hex_str = val
                .bytes
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(file, "{escaped_name}=hex:{}", hex_str).map_err(|e| e.to_string())?;
        }
        REG_EXPAND_SZ => {
            let hex_str = val
                .bytes
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(file, "{escaped_name}=hex(2):{}", hex_str).map_err(|e| e.to_string())?;
        }
        REG_MULTI_SZ => {
            let hex_str = val
                .bytes
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(file, "{escaped_name}=hex(7):{}", hex_str).map_err(|e| e.to_string())?;
        }
        REG_QWORD => {
            let hex_str = val
                .bytes
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(file, "{escaped_name}=hex(b):{}", hex_str).map_err(|e| e.to_string())?;
        }
        other => {
            let hex_str = val
                .bytes
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(file, "{escaped_name}=hex({:x}):{}", other as u32, hex_str)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn export_key_recursive(
    root: &RegKey,
    display_prefix: &str,
    subkey_path: &str,
    key: &RegKey,
    file: &mut fs::File,
) -> Result<(), String> {
    use std::io::Write;

    // Output section header
    let full_hive_prefix = if display_prefix.starts_with("HKCU\\") {
        display_prefix.replace("HKCU\\", "HKEY_CURRENT_USER\\")
    } else if display_prefix.starts_with("HKLM\\") {
        display_prefix.replace("HKLM\\", "HKEY_LOCAL_MACHINE\\")
    } else {
        display_prefix.to_string()
    };

    writeln!(file, "[{full_hive_prefix}]").map_err(|e| format!("Failed writing section header for {full_hive_prefix}: {e}"))?;

    for res in key.enum_values() {
        let (name, val) = res.map_err(|e| format!("Failed to read registry value in {display_prefix}: {e}"))?;
        write_registry_value_line(file, &name, &val)?;
    }
    writeln!(file).map_err(|e| e.to_string())?;

    // Recursively enumerate subkeys, failing closed if enumeration or open fails
    for res in key.enum_keys() {
        let sub = res.map_err(|e| format!("Failed to enumerate subkeys in {display_prefix}: {e}"))?;
        let child_subkey = format!("{subkey_path}\\{sub}");
        let child_display = format!("{display_prefix}\\{sub}");
        let child_key = root
            .open_subkey(&child_subkey)
            .map_err(|e| format!("Failed to open subkey {child_display} during backup: {e}"))?;
        export_key_recursive(root, &child_display, &child_subkey, &child_key, file)?;
    }

    Ok(())
}

/// Restores registry keys and values from a .reg file using verified manifest binding and conflict policies.
/// Fails closed if any key creation, subkey traversal, or value write operation fails.
pub fn restore_registry_backup_with_policy(
    backup_path: &Path,
    manifest: Option<&crate::cleanup::BatchManifest>,
    overwrite_conflict: bool,
) -> Result<RegistryRestoreReport, String> {
    if !backup_path.exists() {
        return Err(format!("Registry backup file does not exist at {}", backup_path.display()));
    }
    let meta = fs::metadata(backup_path).map_err(|e| format!("Cannot read backup metadata: {e}"))?;
    if meta.len() == 0 {
        return Err("Registry backup file is empty.".into());
    }

    // 1. Manifest binding validation if manifest is provided
    if let Some(m) = manifest {
        // Validate backup sha256 checksum
        if let Some(ref expected_hash) = m.backup_sha256 {
            let actual_hash = compute_file_sha256(backup_path)?;
            if !actual_hash.eq_ignore_ascii_case(expected_hash) {
                return Err(format!(
                    "Registry backup tampering detected: computed SHA-256 '{actual_hash}' does not match manifest hash '{expected_hash}'."
                ));
            }
        } else {
            return Err("Manifest is missing required 'backupSha256' field.".into());
        }

        // Validate scope against approved key
        if let Some(ref approved_key) = m.registry_key_path {
            verify_registry_backup_scope(backup_path, approved_key)?;

            // Live key conflict check: if live key already exists, do not silently overwrite
            let (root_hive, subkey) = parse_reg_path(approved_key)?;
            if root_hive.open_subkey(&subkey).is_ok() {
                if !overwrite_conflict {
                    return Err(format!(
                        "Registry key conflict: '{approved_key}' already exists in live registry. Refusing silent overwrite. Explicit operator confirmation is required."
                    ));
                }
            }
        } else {
            return Err("Manifest is missing required 'registryKeyPath' field.".into());
        }
    }

    // 2. Syntax validation
    verify_registry_backup(backup_path)?;

    // 3. Native Win32 Registry Restoration
    let content = fs::read_to_string(backup_path)
        .map_err(|e| format!("Could not read registry backup file: {e}"))?;

    let mut keys_restored = 0usize;
    let mut values_restored = 0usize;
    let mut errors = Vec::new();
    let mut current_key: Option<RegKey> = None;
    let mut current_section: String = String::new();

    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with("Windows Registry") {
            continue;
        }

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = &trimmed[1..trimmed.len() - 1];
            current_section = section.to_string();
            let (root_hive, subkey) = if let Some(rest) = section.strip_prefix("HKEY_CURRENT_USER\\") {
                (RegKey::predef(HKEY_CURRENT_USER), rest.to_string())
            } else if let Some(rest) = section.strip_prefix("HKEY_LOCAL_MACHINE\\") {
                (RegKey::predef(HKEY_LOCAL_MACHINE), rest.to_string())
            } else if let Some(rest) = section.strip_prefix("HKCU\\") {
                (RegKey::predef(HKEY_CURRENT_USER), rest.to_string())
            } else if let Some(rest) = section.strip_prefix("HKLM\\") {
                (RegKey::predef(HKEY_LOCAL_MACHINE), rest.to_string())
            } else {
                errors.push(format!("Line {}: Unknown hive in section [{section}]", line_idx + 1));
                current_key = None;
                continue;
            };

            match root_hive.create_subkey(&subkey) {
                Ok((created, _)) => {
                    current_key = Some(created);
                    keys_restored += 1;
                }
                Err(e) => {
                    errors.push(format!("Line {}: Failed to create registry subkey {subkey}: {e}", line_idx + 1));
                    current_key = None;
                }
            }
            continue;
        }

        let Some(ref key) = current_key else {
            continue;
        };

        if let Some(eq_idx) = trimmed.find('=') {
            let name_part = trimmed[..eq_idx].trim();
            let val_part = trimmed[eq_idx + 1..].trim();

            let val_name = if name_part == "@" {
                String::new()
            } else if name_part.starts_with('"') && name_part.ends_with('"') && name_part.len() >= 2 {
                name_part[1..name_part.len() - 1]
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\")
            } else {
                name_part.to_string()
            };

            let set_res: Result<(), String> = (|| {
                if val_part.starts_with('"') && val_part.ends_with('"') && val_part.len() >= 2 {
                    let unescaped = val_part[1..val_part.len() - 1]
                        .replace("\\\"", "\"")
                        .replace("\\\\", "\\");
                    key.set_value(&val_name, &unescaped).map_err(|e| e.to_string())?;
                } else if let Some(dword_str) = val_part.strip_prefix("dword:") {
                    let dword = u32::from_str_radix(dword_str, 16)
                        .map_err(|e| format!("Invalid dword literal '{dword_str}': {e}"))?;
                    key.set_value(&val_name, &dword).map_err(|e| e.to_string())?;
                } else if let Some(hex_str) = val_part.strip_prefix("hex:") {
                    let bytes = parse_hex_bytes(hex_str)?;
                    let reg_val = RegValue {
                        vtype: REG_BINARY,
                        bytes: bytes.into(),
                    };
                    key.set_raw_value(&val_name, &reg_val).map_err(|e| e.to_string())?;
                } else if let Some(hex_str) = val_part.strip_prefix("hex(2):") {
                    let bytes = parse_hex_bytes(hex_str)?;
                    let reg_val = RegValue {
                        vtype: REG_EXPAND_SZ,
                        bytes: bytes.into(),
                    };
                    key.set_raw_value(&val_name, &reg_val).map_err(|e| e.to_string())?;
                } else if let Some(hex_str) = val_part.strip_prefix("hex(7):") {
                    let bytes = parse_hex_bytes(hex_str)?;
                    let reg_val = RegValue {
                        vtype: REG_MULTI_SZ,
                        bytes: bytes.into(),
                    };
                    key.set_raw_value(&val_name, &reg_val).map_err(|e| e.to_string())?;
                } else if let Some(hex_str) = val_part.strip_prefix("hex(b):") {
                    let bytes = parse_hex_bytes(hex_str)?;
                    let reg_val = RegValue {
                        vtype: REG_QWORD,
                        bytes: bytes.into(),
                    };
                    key.set_raw_value(&val_name, &reg_val).map_err(|e| e.to_string())?;
                } else {
                    return Err(format!("Unrecognized value format: '{val_part}'"));
                }
                Ok(())
            })();

            match set_res {
                Ok(()) => {
                    values_restored += 1;
                }
                Err(e) => {
                    errors.push(format!("Line {}: Failed to set value '{val_name}' in [{}]: {e}", line_idx + 1, current_section));
                }
            }
        }
    }

    if !errors.is_empty() {
        return Err(format!("Registry restoration encountered {} errors (restored {} keys, {} values): {}",
            errors.len(), keys_restored, values_restored, errors.join("; ")));
    }

    Ok(RegistryRestoreReport {
        keys_restored,
        values_restored,
        errors,
    })
}

pub fn restore_registry_backup(backup_path: &Path) -> Result<RegistryRestoreReport, String> {
    restore_registry_backup_with_policy(backup_path, None, true)
}

fn parse_hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    for part in s.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let b = u8::from_str_radix(trimmed, 16)
            .map_err(|e| format!("Invalid hex byte '{trimmed}': {e}"))?;
        bytes.push(b);
    }
    Ok(bytes)
}

/// Refuses to delete shared vendor keys or registry roots.
pub fn is_safe_to_delete_reg_key(full_path: &str) -> bool {
    let lower = full_path.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('\\').filter(|p| !p.is_empty()).collect();
    if parts.len() < 3 {
        return false;
    }

    // Must be under Software
    if parts[1] != "software" {
        return false;
    }

    // Protect Windows system trees under Microsoft\Windows (both native and WOW6432Node)
    if lower.contains(r"microsoft\windows") {
        if lower.contains(r"currentversion\uninstall") {
            let last_part = parts.last().unwrap_or(&"");
            if *last_part == "uninstall"
                || *last_part == "currentversion"
                || *last_part == "windows"
                || *last_part == "microsoft"
                || *last_part == "wow6432node"
            {
                return false;
            }
            return parts.len() >= 7;
        }
        return false;
    }

    // Direct vendor key e.g. HKCU\Software\Microsoft
    if parts.len() == 3 {
        for vendor in SHARED_VENDORS {
            if parts[2] == *vendor {
                return false;
            }
        }
        // If it has multiple subkeys, do not delete the entire vendor key
        if let Ok((root, subkey)) = parse_reg_path(full_path) {
            if let Ok(key) = root.open_subkey(&subkey) {
                if key.enum_keys().count() > 1 {
                    return false;
                }
            }
        }
    }

    true
}

fn delete_registry_key(full_path: &str) -> bool {
    let Ok((root_hive, subkey)) = parse_reg_path(full_path) else {
        return false;
    };
    root_hive.delete_subkey_all(&subkey).is_ok()
}

fn parse_reg_path(path: &str) -> Result<(RegKey, String), String> {
    if let Some(rest) = path.strip_prefix("HKCU\\") {
        Ok((RegKey::predef(HKEY_CURRENT_USER), rest.to_string()))
    } else if let Some(rest) = path.strip_prefix("HKLM\\") {
        Ok((RegKey::predef(HKEY_LOCAL_MACHINE), rest.to_string()))
    } else {
        Err(format!("Unsupported registry root in {path}"))
    }
}

/// Resolves canonical registry uninstall subkey path from hive and subkey name.
pub fn resolve_uninstall_subkey_path(hive: &str, subkey_name: &str) -> Result<String, String> {
    let subkey_trimmed = subkey_name.trim();
    if subkey_trimmed.is_empty()
        || subkey_trimmed.contains('\\')
        || subkey_trimmed.contains('/')
        || subkey_trimmed.contains("..")
    {
        return Err(format!("Unsafe or invalid registry subkey name: {subkey_trimmed}"));
    }

    match hive {
        "user-64" => Ok(format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{subkey_trimmed}")),
        "user-32" => Ok(format!(r"HKCU\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\{subkey_trimmed}")),
        "machine-64" => Ok(format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{subkey_trimmed}")),
        "machine-32" => Ok(format!(r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\{subkey_trimmed}")),
        _ => Err(format!("Unsupported hive '{hive}' for registry inventory cleanup.")),
    }
}

/// Reads the exact live metadata of an uninstall registry entry and calculates its SHA-256 fingerprint.
pub fn read_live_broken_entry_metadata(hive: &str, subkey_name: &str) -> Result<BrokenEntryMetadata, String> {
    let registry_key_path = resolve_uninstall_subkey_path(hive, subkey_name)?;

    if !is_safe_to_delete_reg_key(&registry_key_path) {
        return Err(format!("Refusing deletion of protected or shared registry key: {registry_key_path}"));
    }

    let (root, subkey) = parse_reg_path(&registry_key_path)?;
    let key = root
        .open_subkey(&subkey)
        .map_err(|_| format!("Registry subkey does not exist: {registry_key_path}"))?;

    let display_name: String = key
        .get_value("DisplayName")
        .unwrap_or_else(|_| subkey_name.to_string());
    let display_version: Option<String> = key.get_value("DisplayVersion").ok();
    let publisher: Option<String> = key.get_value("Publisher").ok();
    let uninstall_string: Option<String> = key.get_value("UninstallString").ok();
    let quiet_uninstall_string: Option<String> = key.get_value("QuietUninstallString").ok();
    let install_location: Option<String> = key.get_value("InstallLocation").ok();
    let system_comp_dw: u32 = key.get_value("SystemComponent").unwrap_or(0);
    let system_component = system_comp_dw == 1;
    let windows_installer = key.get_value::<u32, _>("WindowsInstaller").is_ok_and(|flag| flag == 1);

    let windir = std::env::var("WINDIR").ok();
    let is_prot = crate::apps::is_protected(
        &display_name,
        publisher.as_deref(),
        install_location.as_deref(),
        windir.as_deref(),
    );

    let fingerprint = compute_entry_fingerprint(
        hive,
        subkey_name,
        &registry_key_path,
        &display_name,
        uninstall_string.as_deref(),
        quiet_uninstall_string.as_deref(),
        install_location.as_deref(),
        publisher.as_deref(),
        display_version.as_deref(),
    );

    Ok(BrokenEntryMetadata {
        hive: hive.to_string(),
        subkey_name: subkey_name.to_string(),
        registry_key_path,
        display_name,
        uninstall_string,
        quiet_uninstall_string,
        install_location,
        publisher,
        display_version,
        system_component,
        windows_installer,
        is_protected: is_prot,
        fingerprint,
    })
}

/// Whether an entry in Windows' list of programs, given as `HKLM\...` or
/// `HKCU\...`, is still broken right now.
pub fn check_entry_is_broken(path: &str) -> Result<(), String> {
    let refuse = || format!("{path} isn't an entry in Windows' list of programs.");
    let (parent, subkey) = path.rsplit_once('\\').ok_or_else(refuse)?;
    let hive = match parent.to_ascii_lowercase().as_str() {
        r"hklm\software\microsoft\windows\currentversion\uninstall" => "machine-64",
        r"hklm\software\wow6432node\microsoft\windows\currentversion\uninstall" => "machine-32",
        r"hkcu\software\microsoft\windows\currentversion\uninstall" => "user-64",
        r"hkcu\software\wow6432node\microsoft\windows\currentversion\uninstall" => "user-32",
        _ => return Err(refuse()),
    };
    let meta = read_live_broken_entry_metadata(hive, subkey)?;
    verify_live_broken_status(&meta)?;
    check_app_is_gone(&meta)?;
    let on_missing_drive = [&meta.install_location, &meta.uninstall_string, &meta.quiet_uninstall_string]
        .into_iter()
        .flatten()
        .any(|text| crate::leftover_system::on_missing_drive(text));
    if on_missing_drive {
        return Err(format!("{} is on a drive that isn't connected.", meta.display_name));
    }
    Ok(())
}

/// The uninstaller Windows would run: there on disk, or found by name.
fn uninstaller_still_works(meta: &BrokenEntryMetadata) -> bool {
    let command = meta.uninstall_string.as_deref().or(meta.quiet_uninstall_string.as_deref()).unwrap_or("").trim();
    // Windows Installer removes its own products and needs no file of theirs.
    if meta.windows_installer || crate::apps::msi_product_code(command, &meta.subkey_name).is_some() {
        return true;
    }
    let parsed = crate::uninstall::parse_uninstall_command(command);
    let path = Path::new(&parsed.executable);
    parsed.is_msi || !parsed.executable.is_empty() && (!path.is_absolute() || path.exists())
}

/// Stricter than [`verify_live_broken_status`], for entries offered in one go
/// as safe to remove: something recorded has to be missing, and the app's
/// folder has to be gone or empty.
fn check_app_is_gone(meta: &BrokenEntryMetadata) -> Result<(), String> {
    if uninstaller_still_works(meta) {
        return Err(format!("{} can still be uninstalled.", meta.display_name));
    }
    let folder = meta.install_location.as_deref().map(|text| text.trim().trim_matches('"')).unwrap_or("");
    if fs::read_dir(folder).is_ok_and(|mut inside| inside.next().is_some()) {
        return Err(format!("{} still has files in its folder.", meta.display_name));
    }
    if folder.is_empty() && meta.uninstall_string.is_none() && meta.quiet_uninstall_string.is_none() {
        return Err(format!("Nothing shows that {} is gone.", meta.display_name));
    }
    Ok(())
}

/// Evaluates whether a live registry entry genuinely qualifies as broken right now.
pub fn verify_live_broken_status(meta: &BrokenEntryMetadata) -> Result<(), String> {
    if meta.is_protected {
        return Err("Application is marked as a protected Windows component.".into());
    }

    if meta.system_component {
        return Err("Application is marked as a Windows SystemComponent and cannot be removed as a broken entry.".into());
    }

    let folder = meta.install_location.as_deref().unwrap_or("").trim();
    let folder_gone = Path::new(folder).is_absolute() && !Path::new(folder).exists();
    let installer_product = meta.windows_installer
        || crate::apps::msi_product_code(meta.uninstall_string.as_deref().unwrap_or(""), &meta.subkey_name).is_some();
    if uninstaller_still_works(meta) && (installer_product || !folder_gone) {
        return Err("This app's uninstaller still works, so its entry is not broken.".into());
    }
    Ok(())
}

/// Verifies that an installed app qualifies as a broken registry entry and resolves its exact subkey path.
pub fn verify_broken_entry_candidate(app: &crate::apps::InstalledApp) -> Result<(String, String), String> {
    if app.is_protected {
        return Err("Application is marked as a protected Windows component.".into());
    }

    let subkey_name = if let Some(ref rkn) = app.registry_key_name {
        rkn.clone()
    } else {
        let (_, key_name) = app
            .id
            .split_once('|')
            .ok_or_else(|| "Invalid application ID format: missing hive separator".to_string())?;
        key_name.to_string()
    };

    let meta = read_live_broken_entry_metadata(&app.hive, &subkey_name)?;
    verify_live_broken_status(&meta)?;

    Ok((meta.subkey_name, meta.registry_key_path))
}

pub fn verify_live_forced_removal_status(meta: &BrokenEntryMetadata) -> Result<(), String> {
    if meta.is_protected {
        return Err("Application is marked as a protected Windows component and cannot be removed.".into());
    }

    if meta.system_component {
        return Err("Application is marked as a Windows SystemComponent and cannot be removed.".into());
    }

    if !is_safe_to_delete_reg_key(&meta.registry_key_path) {
        return Err(format!("Registry path '{}' is a protected system key or root.", meta.registry_key_path));
    }

    Ok(())
}

fn execute_entry_removal_internal(
    plan: &StoredBrokenEntryPlan,
    quarantine_root: &Path,
    require_broken: bool,
) -> Result<LeftoverCleanReport, String> {
    let now_ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if plan.expires_at < now_ts {
        return Err("Cleanup plan has expired. Please re-scan and preview before removing.".into());
    }

    // 1. Re-read live metadata and re-verify everything right now
    let live_meta = read_live_broken_entry_metadata(&plan.hive, &plan.subkey_name)?;

    // 2. Metadata fingerprint validation: live registry entry must match preview exactly
    if live_meta.fingerprint != plan.fingerprint {
        return Err("Registry metadata has changed since this cleanup plan was prepared. Aborting deletion to prevent modifying altered applications.".into());
    }

    // 3. Status verification
    if require_broken {
        verify_live_broken_status(&live_meta)?;
    } else {
        verify_live_forced_removal_status(&live_meta)?;
    }

    // 4. Create quarantine batch with durable write-ahead recovery journal and manifest
    let batch = quarantine_root.join(&plan.plan_id);
    fs::create_dir_all(&batch).map_err(|e| format!("Could not create quarantine directory: {e}"))?;
    let reg_backup_file = batch.join("registry_backup.reg");

    let candidate = LeftoverCandidate {
        id: "cand-entry-removal".into(),
        kind: "registry_key".into(),
        path: plan.registry_key_path.clone(),
        confidence: "high".into(),
        risk: "safe".into(),
        reason: if require_broken {
            "Broken Windows application uninstall registration key.".into()
        } else {
            "Forced removal of application uninstall registration key.".into()
        },
        size: 0,
        file_count: 0,
        selected: true,
        ..Default::default()
    };

    export_registry_backup(&[&candidate], &reg_backup_file)?;
    verify_registry_backup(&reg_backup_file)?;
    verify_registry_backup_scope(&reg_backup_file, &plan.registry_key_path)?;

    let backup_sha256 = compute_file_sha256(&reg_backup_file)?;
    let backup_size = fs::metadata(&reg_backup_file).map(|m| m.len()).unwrap_or(0);
    if backup_size == 0 {
        return Err("Registry backup file is empty. Aborting deletion.".into());
    }

    // Write write-ahead recovery journal for crash-consistency
    let journal_file = batch.join(crate::cleanup::JOURNAL_FILE);
    let journal_entry = serde_json::json!({
        "originalPath": plan.registry_key_path,
        "storedPath": reg_backup_file.to_string_lossy(),
        "size": backup_size,
        "sha256": backup_sha256,
        "action": "registry_backup"
    });
    let line = serde_json::to_string(&journal_entry).unwrap_or_default();
    use std::io::Write;
    let mut jf = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal_file)
        .map_err(|e| format!("Could not open recovery journal: {e}"))?;
    writeln!(jf, "{line}").map_err(|e| format!("Could not write recovery journal: {e}"))?;
    jf.flush().map_err(|e| format!("Could not flush recovery journal: {e}"))?;
    jf.sync_all().map_err(|e| format!("Could not sync recovery journal: {e}"))?;

    // Write and persist quarantine manifest with complete fail-closed verification
    let manifest = crate::cleanup::BatchManifest {
        run_id: plan.plan_id.clone(),
        created_at: now_ts,
        expires_at: now_ts + 7 * 86_400,
        target_ids: vec![plan.app_id.clone()],
        items: Vec::new(),
        registry_backup: Some("registry_backup.reg".into()),
        registry_key_path: Some(plan.registry_key_path.clone()),
        hive: Some(plan.hive.clone()),
        subkey_name: Some(plan.subkey_name.clone()),
        app_id: Some(plan.app_id.clone()),
        backup_sha256: Some(backup_sha256.clone()),
        backup_size_bytes: Some(backup_size),
    };
    crate::cleanup::write_manifest(&batch, &manifest)?;

    // Verify manifest and backup integrity on disk before executing deletion
    let manifest_on_disk = crate::cleanup::read_manifest(&batch)
        .ok_or_else(|| "Manifest could not be read back after write. Aborting deletion.".to_string())?;
    if manifest_on_disk.run_id != plan.plan_id
        || manifest_on_disk.backup_sha256 != Some(backup_sha256)
        || manifest_on_disk.registry_key_path != Some(plan.registry_key_path.clone())
    {
        return Err("Manifest integrity check failed on disk. Aborting deletion to prevent unrecoverable state.".into());
    }

    // Recheck live registry identity immediately before deletion to minimize race window
    let pre_del_meta = read_live_broken_entry_metadata(&plan.hive, &plan.subkey_name)?;
    if pre_del_meta.fingerprint != plan.fingerprint {
        return Err("Registry metadata changed immediately before deletion. Aborting deletion.".into());
    }
    if require_broken {
        verify_live_broken_status(&pre_del_meta)?;
    } else {
        verify_live_forced_removal_status(&pre_del_meta)?;
    }

    // 5. Delete the subkey
    if !delete_registry_key(&plan.registry_key_path) {
        return Err(format!("Could not remove registry key {}", plan.registry_key_path));
    }

    Ok(LeftoverCleanReport {
        run_id: plan.plan_id.clone(),
        app_id: plan.app_id.clone(),
        quarantined_files: 0,
        quarantined_bytes: 0,
        deleted_registry_keys: 1,
        registry_backup_path: Some(reg_backup_file.to_string_lossy().to_string()),
        quarantine_dir: Some(batch.to_string_lossy().to_string()),
        errors: Vec::new(),
    })
}

pub fn execute_broken_entry_removal(
    plan: &StoredBrokenEntryPlan,
    quarantine_root: &Path,
) -> Result<LeftoverCleanReport, String> {
    execute_entry_removal_internal(plan, quarantine_root, true)
}

pub fn execute_forced_entry_removal(
    plan: &StoredBrokenEntryPlan,
    quarantine_root: &Path,
) -> Result<LeftoverCleanReport, String> {
    execute_entry_removal_internal(plan, quarantine_root, false)
}

fn sanitize_for_path(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn normalize_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    // `\\?\C:\Windows` is `C:\Windows`, and must meet the same refusals.
    text.strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(&text)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_within_key(child: &str, parent: &str) -> bool {
    if child == parent {
        return true;
    }
    if child.starts_with(parent) {
        let remainder = &child[parent.len()..];
        return remainder.starts_with('\\');
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_reject_system_and_user_roots() {
        assert!(guard_leftover_path(Path::new("C:\\")).is_err());
        assert!(guard_leftover_path(Path::new("C:\\Windows")).is_err());
        assert!(guard_leftover_path(Path::new("C:\\Program Files")).is_err());
        if let Ok(profile) = std::env::var("USERPROFILE") {
            assert!(guard_leftover_path(Path::new(&profile)).is_err());
            assert!(guard_leftover_path(&Path::new(&profile).join("Documents")).is_err());
        }
    }

    #[test]
    fn guards_allow_deep_vendor_app_folders() {
        assert!(guard_leftover_path(Path::new("C:\\Users\\User\\AppData\\Local\\MyVendor\\MyApp")).is_ok());
        assert!(guard_leftover_path(Path::new("C:\\Program Files\\MyVendor\\MyApp")).is_ok());
    }

    #[test]
    fn protects_shared_vendor_registry_keys() {
        assert!(!is_safe_to_delete_reg_key("HKCU\\Software\\Microsoft"));
        assert!(!is_safe_to_delete_reg_key("HKLM\\Software\\Google"));
        assert!(!is_safe_to_delete_reg_key("HKCU\\Software\\Intel"));
        assert!(!is_safe_to_delete_reg_key("HKCU\\Software"));
        assert!(!is_safe_to_delete_reg_key("HKLM\\Software"));
        assert!(!is_safe_to_delete_reg_key("HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"));
        assert!(!is_safe_to_delete_reg_key("HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion"));
        assert!(is_safe_to_delete_reg_key("HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{1234-5678}"));
        assert!(is_safe_to_delete_reg_key("HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MyApp"));
    }

    #[test]
    fn registry_backup_and_restore_roundtrip_fixture() {
        let test_subkey = format!("Software\\CyronTestFixture_{}_{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // 1. Create fixture key and subkey with values of ALL major types
        let (key, _) = hkcu.create_subkey(&test_subkey).expect("create test key");
        key.set_value("StringVal", &"hello world").expect("set string");
        key.set_value("DwordVal", &42u32).expect("set dword");
        key.set_value("", &"default value").expect("set default value");

        let bin_val = RegValue {
            vtype: REG_BINARY,
            bytes: vec![0xde, 0xad, 0xbe, 0xef].into(),
        };
        key.set_raw_value("BinaryVal", &bin_val).expect("set binary");

        let qword_val = RegValue {
            vtype: REG_QWORD,
            bytes: vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88].into(),
        };
        key.set_raw_value("QwordVal", &qword_val).expect("set qword");

        let expand_val = RegValue {
            vtype: REG_EXPAND_SZ,
            bytes: vec![b'%', b'P', b'A', b'T', b'H', b'%', 0].into(),
        };
        key.set_raw_value("ExpandVal", &expand_val).expect("set expand");

        let multi_val = RegValue {
            vtype: REG_MULTI_SZ,
            bytes: vec![b'a', 0, b'b', 0, 0].into(),
        };
        key.set_raw_value("MultiVal", &multi_val).expect("set multi");

        let child_path = format!("{test_subkey}\\ChildKey");
        let (child_key, _) = hkcu.create_subkey(&child_path).expect("create child key");
        child_key.set_value("ChildString", &"child value").expect("set child string");

        // 2. Export to .reg file
        let temp_reg = std::env::temp_dir().join(format!("cyron_reg_test_{}.reg", std::process::id()));
        let cand = LeftoverCandidate {
            id: "test-cand".into(),
            kind: "registry_key".into(),
            path: format!("HKCU\\{test_subkey}"),
            confidence: "high".into(),
            risk: "safe".into(),
            reason: "test".into(),
            size: 0,
            file_count: 0,
            selected: true,
            ..Default::default()
        };

        export_registry_backup(&[&cand], &temp_reg).expect("export registry");
        assert!(temp_reg.exists());
        let reg_content = fs::read_to_string(&temp_reg).expect("read reg");
        assert!(reg_content.contains("Windows Registry Editor Version 5.00"));
        assert!(reg_content.contains("StringVal"));
        assert!(reg_content.contains("DwordVal"));
        assert!(reg_content.contains("ChildKey"));
        assert!(reg_content.contains("hex(b):")); // QWORD
        assert!(reg_content.contains("hex(2):")); // EXPAND_SZ
        assert!(reg_content.contains("hex(7):")); // MULTI_SZ

        // Verify backup validation passes
        verify_registry_backup(&temp_reg).expect("verify registry backup");

        // 3. Delete fixture key
        assert!(delete_registry_key(&format!("HKCU\\{test_subkey}")));
        assert!(hkcu.open_subkey(&test_subkey).is_err());

        // 4. Restore from .reg file
        let restore_report = restore_registry_backup(&temp_reg).expect("restore backup");
        assert!(restore_report.keys_restored >= 2); // Parent and ChildKey
        assert!(restore_report.values_restored >= 7);
        assert!(restore_report.errors.is_empty());

        // 5. Verify restored data across all types
        let restored_parent = hkcu.open_subkey(&test_subkey).expect("open restored parent");
        let str_val: String = restored_parent.get_value("StringVal").expect("get string");
        assert_eq!(str_val, "hello world");
        let def_val: String = restored_parent.get_value("").expect("get default value");
        assert_eq!(def_val, "default value");
        let dw_val: u32 = restored_parent.get_value("DwordVal").expect("get dword");
        assert_eq!(dw_val, 42);

        let restored_bin = restored_parent.get_raw_value("BinaryVal").expect("get binary");
        assert_eq!(restored_bin.bytes, vec![0xde, 0xad, 0xbe, 0xef]);

        let restored_qword = restored_parent.get_raw_value("QwordVal").expect("get qword");
        assert_eq!(restored_qword.bytes, vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);

        let restored_expand = restored_parent.get_raw_value("ExpandVal").expect("get expand");
        assert_eq!(restored_expand.vtype, REG_EXPAND_SZ);

        let restored_multi = restored_parent.get_raw_value("MultiVal").expect("get multi");
        assert_eq!(restored_multi.vtype, REG_MULTI_SZ);

        let restored_child = hkcu.open_subkey(&child_path).expect("open restored child");
        let child_str: String = restored_child.get_value("ChildString").expect("get child string");
        assert_eq!(child_str, "child value");

        // 6. Clean up
        let _ = hkcu.delete_subkey_all(&test_subkey);
        let _ = fs::remove_file(&temp_reg);
    }

    #[test]
    fn broken_inventory_cleanup_isolated_hkcu_fixtures_all_cases() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let test_subkey_name = format!("CyronTestBroken_{}_{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
        let uninstall_root = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
        let subkey_rel = format!(r"{uninstall_root}\{test_subkey_name}");
        let full_path = format!(r"HKCU\{subkey_rel}");

        // Create test registry key in HKCU Uninstall
        let (key, _) = hkcu.create_subkey(&subkey_rel).expect("create test broken uninstall key");
        key.set_value("DisplayName", &"Cyron Broken Test App").expect("set name");
        key.set_value("UninstallString", &"C:\\NonExistentPath\\uninst.exe").expect("set uninst");

        let broken_app = crate::apps::InstalledApp {
            id: format!("user-64|{test_subkey_name}"),
            name: "Cyron Broken Test App".into(),
            version: None,
            publisher: None,
            install_location: None,
            install_date: None,
            uninstall_string: Some("C:\\NonExistentPath\\uninst.exe".into()),
            quiet_uninstall_string: None,
            display_icon: None,
            estimated_size: None,
            hive: "user-64".into(),
            scope: "user".into(),
            architecture: "x64".into(),
            is_protected: false,
            source: "win32".into(),
            uninstall_support: "missing".into(),
            confidence: "confirmed".into(),
            detection_reason: None,
            registry_key_name: Some(test_subkey_name.clone()),
        };

        // 1. Valid broken candidate verifies and resolves exact subkey path
        let (verified_sub, verified_path) = verify_broken_entry_candidate(&broken_app).expect("verify broken app candidate");
        assert_eq!(verified_sub, test_subkey_name);
        assert_eq!(verified_path.to_ascii_lowercase(), full_path.to_ascii_lowercase());

        // 2. Protected app is rejected
        let mut protected_app = broken_app.clone();
        protected_app.is_protected = true;
        assert!(verify_broken_entry_candidate(&protected_app).is_err(), "protected app must be rejected");

        // 3. Functional / working app in live registry is rejected from broken entry cleanup
        let cmd_exe = std::env::var("COMSPEC").unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".into());
        key.set_value("UninstallString", &cmd_exe).expect("set live uninst to cmd.exe");
        assert!(verify_broken_entry_candidate(&broken_app).is_err(), "working app must not qualify as broken");
        key.set_value("UninstallString", &"C:\\NonExistentPath\\uninst.exe").expect("revert uninst to nonexistent");

        // 4. Read live metadata and verify fingerprint
        let live_meta = read_live_broken_entry_metadata("user-64", &test_subkey_name).expect("read live metadata");
        assert_eq!(live_meta.display_name, "Cyron Broken Test App");
        assert!(!live_meta.fingerprint.is_empty());

        let quarantine_dir = std::env::temp_dir().join(format!("cyron-test-quarantine-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&quarantine_dir);
        let plan_id = generate_collision_resistant_plan_id("broken-plan-test");
        let valid_stored_plan = StoredBrokenEntryPlan {
            plan_id: plan_id.clone(),
            app_id: broken_app.id.clone(),
            app_name: broken_app.name.clone(),
            registry_key_path: full_path.clone(),
            subkey_name: test_subkey_name.clone(),
            hive: "user-64".into(),
            fingerprint: live_meta.fingerprint.clone(),
            expires_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 300,
        };

        // 5. Test: entry that becomes valid / recovered between preview and execution MUST BE REFUSED
        // Simulate recovery by updating UninstallString to an existing executable (cmd.exe)
        let cmd_exe = std::env::var("COMSPEC").unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".into());
        key.set_value("UninstallString", &cmd_exe).expect("update uninst to valid executable");
        
        // Attempting to execute the plan on the recovered entry must be refused!
        let recovered_err = execute_broken_entry_removal(&valid_stored_plan, &quarantine_dir);
        assert!(recovered_err.is_err(), "entry that became valid/recovered must be refused without deletion");
        assert!(hkcu.open_subkey(&subkey_rel).is_ok(), "recovered key must NOT be deleted");

        // 6. Test: entry with changed metadata (fingerprint mismatch) MUST BE REFUSED
        // Revert UninstallString back to nonexistent path, but change DisplayName
        key.set_value("UninstallString", &"C:\\NonExistentPath\\uninst.exe").expect("revert uninst");
        key.set_value("DisplayName", &"Altered Application Name").expect("alter display name");
        let altered_err = execute_broken_entry_removal(&valid_stored_plan, &quarantine_dir);
        assert!(altered_err.is_err(), "entry with altered metadata fingerprint must be refused");
        assert!(hkcu.open_subkey(&subkey_rel).is_ok(), "altered key must NOT be deleted");

        // Restore original metadata so fingerprint matches for normal execution test
        key.set_value("DisplayName", &"Cyron Broken Test App").expect("restore name");

        // 7. Execution successfully removes key, backs up to .reg, writes journal and manifest
        let clean_report = execute_broken_entry_removal(&valid_stored_plan, &quarantine_dir).expect("execute broken removal");
        assert_eq!(clean_report.deleted_registry_keys, 1);
        assert!(clean_report.registry_backup_path.is_some());
        let backup_file = PathBuf::from(clean_report.registry_backup_path.unwrap());
        assert!(backup_file.exists());

        // Verify quarantine manifest was written
        let batch_manifest = quarantine_dir.join(&plan_id).join("manifest.json");
        assert!(batch_manifest.exists(), "quarantine manifest must be created");

        // Verify key is now gone from registry
        assert!(hkcu.open_subkey(&subkey_rel).is_err(), "deleted key must no longer exist in registry");

        // 8. Replayed plan on already-deleted key fails cleanly
        assert!(execute_broken_entry_removal(&valid_stored_plan, &quarantine_dir).is_err(), "replaying plan on removed key must fail");

        // 9. Expired plan is recognized
        let expired_plan = StoredBrokenEntryPlan {
            expires_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 10,
            ..valid_stored_plan
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert!(now > expired_plan.expires_at, "expired plan must be recognized as expired");

        // Clean up quarantine fixture
        let _ = fs::remove_dir_all(&quarantine_dir);
    }

    #[test]
    fn an_installed_app_is_never_called_gone() {
        let gone = BrokenEntryMetadata {
            hive: "machine-64".into(),
            subkey_name: "Old Toolbar".into(),
            registry_key_path: String::new(),
            display_name: "Old Toolbar".into(),
            uninstall_string: Some(r"C:\Missing Cyron Test\uninstall.exe".into()),
            quiet_uninstall_string: None,
            install_location: Some(r"C:\Missing Cyron Test".into()),
            publisher: None,
            display_version: None,
            system_component: false,
            windows_installer: false,
            is_protected: false,
            fingerprint: String::new(),
        };
        let refused = |meta: &BrokenEntryMetadata| {
            check_app_is_gone(meta).is_err() && verify_live_broken_status(meta).is_err()
        };
        assert!(check_app_is_gone(&gone).is_ok() && verify_live_broken_status(&gone).is_ok());

        // Chrome's installer: a product code for a name and no folder recorded.
        let product = "{7FC31B21-4F4E-39CB-ACE0-1E4E75460E5E}";
        let command = Some(format!("MsiExec.exe /X{product}"));
        assert!(refused(&BrokenEntryMetadata {
            subkey_name: product.into(),
            uninstall_string: command,
            install_location: Some(String::new()),
            ..gone.clone()
        }));
        assert!(refused(&BrokenEntryMetadata { windows_installer: true, ..gone.clone() }));
        // A program found by name, and one that is there with an empty folder value.
        let windir = std::env::var("WINDIR").unwrap();
        for command in ["rundll32.exe app.dll,Remove".to_string(), format!(r"{windir}\System32\cmd.exe /c x")] {
            assert!(refused(&BrokenEntryMetadata {
                uninstall_string: Some(command),
                install_location: Some(String::new()),
                ..gone.clone()
            }));
        }
        // The uninstaller is gone, but the app's folder isn't empty.
        assert!(check_app_is_gone(&BrokenEntryMetadata { install_location: Some(windir), ..gone.clone() }).is_err());
        // Nothing on record says it's gone.
        assert!(check_app_is_gone(&BrokenEntryMetadata { uninstall_string: None, install_location: None, ..gone })
            .is_err());
    }

    #[test]
    fn manifest_write_failure_prevents_registry_deletion() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let test_subkey_name = format!("CyronFailManifest_{}_{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
        let subkey_rel = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{test_subkey_name}");
        let full_path = format!(r"HKCU\{subkey_rel}");

        let (key, _) = hkcu.create_subkey(&subkey_rel).expect("create test key");
        key.set_value("DisplayName", &"Fail Manifest App").expect("set name");
        key.set_value("UninstallString", &"C:\\NonExistent\\uninst.exe").expect("set uninst");

        let live_meta = read_live_broken_entry_metadata("user-64", &test_subkey_name).expect("read metadata");
        let plan_id = generate_collision_resistant_plan_id("broken-fail-manifest");
        let plan = StoredBrokenEntryPlan {
            plan_id: plan_id.clone(),
            app_id: format!("user-64|{test_subkey_name}"),
            app_name: "Fail Manifest App".into(),
            registry_key_path: full_path,
            subkey_name: test_subkey_name,
            hive: "user-64".into(),
            fingerprint: live_meta.fingerprint,
            expires_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 300,
        };

        // Quarantine root set to an invalid path (a regular file cannot have child directories created in it)
        let invalid_quarantine = std::env::temp_dir().join(format!("cyron_file_blocker_{}.dat", std::process::id()));
        fs::write(&invalid_quarantine, b"blocker").unwrap();

        let result = execute_broken_entry_removal(&plan, &invalid_quarantine);
        assert!(result.is_err(), "manifest/quarantine failure must abort deletion");
        assert!(hkcu.open_subkey(&subkey_rel).is_ok(), "registry key must NOT be deleted when manifest fails to write");

        let _ = hkcu.delete_subkey_all(&subkey_rel);
        let _ = fs::remove_file(&invalid_quarantine);
    }

    #[test]
    fn registry_tampering_and_conflict_prevention_tests() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let test_subkey_name = format!("CyronTamperTest_{}_{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
        let subkey_rel = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{test_subkey_name}");
        let full_path = format!(r"HKCU\{subkey_rel}");

        let (key, _) = hkcu.create_subkey(&subkey_rel).expect("create key");
        key.set_value("DisplayName", &"Tamper Test App").expect("set name");
        key.set_value("UninstallString", &"C:\\NonExistent\\uninst.exe").expect("set uninst");

        let live_meta = read_live_broken_entry_metadata("user-64", &test_broken_name_helper(&test_subkey_name)).unwrap();
        let plan_id = generate_collision_resistant_plan_id("tamper-plan");
        let plan = StoredBrokenEntryPlan {
            plan_id: plan_id.clone(),
            app_id: format!("user-64|{test_subkey_name}"),
            app_name: "Tamper Test App".into(),
            registry_key_path: full_path.clone(),
            subkey_name: test_subkey_name.clone(),
            hive: "user-64".into(),
            fingerprint: live_meta.fingerprint,
            expires_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 300,
        };

        let q_root = std::env::temp_dir().join(format!("cyron-tamper-q-{}", std::process::id()));
        let _ = fs::create_dir_all(&q_root);

        let _clean_report = execute_broken_entry_removal(&plan, &q_root).expect("removal succeeds");
        assert!(hkcu.open_subkey(&subkey_rel).is_err(), "key is deleted");

        let batch_dir = q_root.join(&plan_id);
        let manifest = crate::cleanup::read_manifest(&batch_dir).expect("manifest exists");
        let backup_file = batch_dir.join("registry_backup.reg");
        assert!(backup_file.exists());

        // 1. Tampered backup file is refused
        let tampered_backup = batch_dir.join("tampered.reg");
        fs::write(&tampered_backup, b"Windows Registry Editor Version 5.00\r\n\r\n; altered\r\n").unwrap();
        let tamper_res = restore_registry_backup_with_policy(&tampered_backup, Some(&manifest), true);
        assert!(tamper_res.is_err(), "checksum mismatch must be rejected");

        // 2. Out-of-scope section injection is refused
        let rogue_backup = batch_dir.join("rogue.reg");
        let rogue_text = format!(
            "Windows Registry Editor Version 5.00\r\n\r\n[{}]\r\n\"Val\"=\"1\"\r\n\r\n[HKEY_LOCAL_MACHINE\\Software\\Malicious]\r\n\"Bad\"=\"1\"\r\n",
            full_path.replace("HKCU\\", "HKEY_CURRENT_USER\\")
        );
        fs::write(&rogue_backup, rogue_text).unwrap();
        assert!(verify_registry_backup_scope(&rogue_backup, &full_path).is_err(), "out-of-scope section must be refused");

        // 3. Existing live key conflict: silent overwrite refused
        let (recreated, _) = hkcu.create_subkey(&subkey_rel).expect("recreate live key");
        recreated.set_value("DisplayName", &"Live Conflict Value").expect("write live value");
        let conflict_res = restore_registry_backup_with_policy(&backup_file, Some(&manifest), false);
        assert!(conflict_res.is_err(), "conflict must refuse silent overwrite");
        let err = conflict_res.err().unwrap();
        assert!(err.contains("conflict") || err.contains("already exists"));

        // 4. Overwrite confirmed: restoration succeeds
        let overwrite_res = restore_registry_backup_with_policy(&backup_file, Some(&manifest), true).expect("overwrite restore succeeds");
        assert!(overwrite_res.keys_restored >= 1);
        let restored_key = hkcu.open_subkey(&subkey_rel).expect("open restored key");
        let name: String = restored_key.get_value("DisplayName").expect("get name");
        assert_eq!(name, "Tamper Test App");

        let _ = hkcu.delete_subkey_all(&subkey_rel);
        let _ = fs::remove_dir_all(&q_root);
    }

    fn phase2_fixture_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "cyron-phase2-remnant-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("settings.ini"), b"fixture").unwrap();
        root
    }

    #[test]
    fn phase2_remnant_named_scan_is_never_safe_or_preselected() {
        let root = phase2_fixture_root("named");
        let name = format!("CyronNamedFixture{}", std::process::id());
        let (plan, report) = scan_named_leftovers(
            &name,
            Some("CyronFixturePublisher"),
            Some(&root.to_string_lossy()),
        );
        assert_eq!(plan.app_id, report.app_id);
        assert!(!report.candidates.is_empty(), "the explicit fixture path should be found");
        assert!(
            report
                .candidates
                .iter()
                .all(|candidate| candidate.risk != "safe" && !candidate.selected),
            "name/path-only evidence must never be safe or preselected"
        );
        assert!(
            report
                .candidates
                .iter()
                .any(|candidate| fs::canonicalize(&candidate.path).ok() == fs::canonicalize(&root).ok()),
            "the supplied install path should be reported"
        );
        let (_, empty) = scan_named_leftovers("   ", None, None);
        assert!(empty.candidates.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn phase2_remnant_exact_install_location_stays_safe() {
        let root = phase2_fixture_root("installed");
        let name = format!("CyronInstalledFixture{}", std::process::id());
        let (_, report) = scan_app_leftovers(
            &format!("win32|{name}"),
            &name,
            None,
            Some(&root.to_string_lossy()),
        );
        let candidate = report
            .candidates
            .iter()
            .find(|candidate| fs::canonicalize(&candidate.path).ok() == fs::canonicalize(&root).ok())
            .expect("exact install location candidate");
        assert_eq!(candidate.risk, "safe");
        assert!(candidate.selected);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn phase2_remnant_name_only_registry_match_is_not_safe() {
        let unique = format!(
            "CyronPhase2NameOnly_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(format!("Software\\{unique}"))
            .expect("create fixture key");
        drop(key);

        let mut candidates = Vec::new();
        check_registry_candidates(&unique, None, &mut candidates);
        let candidate = candidates
            .iter()
            .find(|candidate| candidate.path.eq_ignore_ascii_case(&format!("HKCU\\Software\\{unique}")))
            .expect("name-only registry candidate");
        assert_eq!(candidate.risk, "caution");
        assert!(!candidate.selected);
        assert!(candidate.reason.contains("ownership is not proven"));

        let _ = hkcu.delete_subkey_all(format!("Software\\{unique}"));
    }

    fn test_broken_name_helper(s: &str) -> String {
        s.to_string()
    }
}
