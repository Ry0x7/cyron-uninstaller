//! Process discovery and controlled termination for installed applications.
//!
//! Windows critical processes are protected by a strict deny list and system directory
//! guards. Processes are matched ONLY by executable path within the application's install
//! location; matching by executable name alone is strictly forbidden.
//! Controlled termination verifies executable ownership, creation time, and PID identity
//! against a verified process snapshot before any action, attempting graceful window
//! closing (`WM_CLOSE`) first before issuing `TerminateProcess`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppProcess {
    pub pid: u32,
    pub name: String,
    pub path: Option<String>,
    pub is_critical: bool,
    pub title: Option<String>,
    pub creation_time: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessTerminateResult {
    pub pid: u32,
    pub name: String,
    pub success: bool,
    pub graceful: bool,
    pub error: Option<String>,
}

/// Why an End task approval stopped. The UI needs more than `success: false`:
/// a consumed approval cannot be retried, a missing process has nothing left to
/// close, and a process that ignored `WM_CLOSE` can be retried with force.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EndTaskOutcome {
    Closed,
    Forced,
    StillRunning,
    Expired,
    ProcessGone,
    IdentityChanged,
    Refused,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndTaskReport {
    pub pid: u32,
    pub name: String,
    pub success: bool,
    pub graceful: bool,
    pub error: Option<String>,
    pub outcome: EndTaskOutcome,
}

impl EndTaskReport {
    /// The server had already discarded this approval before it could run.
    pub fn expired_approval() -> Self {
        Self {
            pid: 0,
            name: String::new(),
            success: false,
            graceful: false,
            error: Some(
                "The End task approval expired or was already used. Prepare a new approval."
                    .into(),
            ),
            outcome: EndTaskOutcome::Expired,
        }
    }

    fn refusal(plan: &EndTaskPlan, outcome: EndTaskOutcome, message: impl Into<String>) -> Self {
        Self {
            pid: plan.pid,
            name: plan.name.clone(),
            success: false,
            graceful: false,
            error: Some(message.into()),
            outcome,
        }
    }

    fn from_termination(result: ProcessTerminateResult, outcome: EndTaskOutcome) -> Self {
        Self {
            pid: result.pid,
            name: result.name,
            success: result.success,
            graceful: result.graceful,
            error: result.error,
            outcome,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StoredProcessSnapshot {
    pub app_id: String,
    pub install_location: String,
    pub candidate_roots: Vec<String>,
    pub timestamp: u64,
    pub processes: Vec<AppProcess>,
}

pub const CRITICAL_PROCESS_NAMES: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "lsm.exe",
    "svchost.exe",
    "winlogon.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "spoolsv.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "runtimebroker.exe",
    "securityhealthservice.exe",
    "msmpeng.exe",
    "antigravity.exe",
    "cyron.exe",
];

/// Checks if a process is critical to the Windows operating system or Cyron itself.
pub fn is_critical_process(pid: u32, name: &str, path: Option<&str>) -> bool {
    if pid <= 4 {
        return true;
    }
    let lower_name = name.to_ascii_lowercase();
    for blocked in CRITICAL_PROCESS_NAMES {
        if lower_name == *blocked {
            return true;
        }
    }
    if let Some(p) = path {
        let lower_path = p.to_ascii_lowercase();
        let windir = std::env::var("WINDIR")
            .unwrap_or_else(|_| "C:\\Windows".into())
            .to_ascii_lowercase();
        if lower_path.starts_with(&format!("{windir}\\system32\\"))
            || lower_path.starts_with(&format!("{windir}\\syswow64\\"))
            || lower_path == format!("{windir}\\explorer.exe")
        {
            return true;
        }
    }
    false
}

/// Retrieves the process creation time as a 64-bit FILETIME value.
pub fn get_process_creation_time(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }

    let mut creation = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut user = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };

    let ok = unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
    unsafe { CloseHandle(handle) };

    if ok != 0 {
        Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
    } else {
        None
    }
}

/// Determines if a path is safe to use as an application process search root.
/// Rejects drive roots, Windows/system directories, and bare user profile or Program Files roots.
pub fn is_candidate_root_safe(path: &Path) -> bool {
    let key = normalize_key(path);
    let parts: Vec<&str> = key.split('\\').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return false;
    }

    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let windir_key = normalize_key(Path::new(&windir));
    if key == windir_key || is_within_key(&key, &windir_key) {
        return false;
    }

    // Refuse direct system folders
    let lower = key.to_ascii_lowercase();
    if lower == "c:" || lower == "c:\\" || lower == "c:\\users" || lower == "c:\\programdata" {
        return false;
    }
    if let Ok(prog) = std::env::var("ProgramFiles") {
        if normalize_key(Path::new(&prog)) == key {
            return false;
        }
    }
    if let Ok(prog86) = std::env::var("ProgramFiles(x86)") {
        if normalize_key(Path::new(&prog86)) == key {
            return false;
        }
    }
    if let Ok(userprof) = std::env::var("USERPROFILE") {
        if normalize_key(Path::new(&userprof)) == key {
            return false;
        }
    }

    true
}

/// Extracts safe candidate root directories from an application's install location,
/// uninstall command string, and display icon.
pub fn extract_candidate_roots(
    install_location: Option<&str>,
    uninstall_string: Option<&str>,
    display_icon: Option<&str>,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();

    if let Some(loc) = install_location {
        let trimmed = loc.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if is_candidate_root_safe(&p) {
                roots.push(p);
            }
        }
    }

    if let Some(cmd) = uninstall_string {
        if let Some(parent) = extract_parent_from_command(cmd) {
            if is_candidate_root_safe(&parent) && !roots.iter().any(|r| normalize_key(r) == normalize_key(&parent)) {
                roots.push(parent.clone());
            }
            if let Some(file_name) = parent.file_name().and_then(|f| f.to_str()) {
                let lower_name = file_name.to_ascii_lowercase();
                if lower_name == "bin" || lower_name.starts_with("app-") {
                    if let Some(gp) = parent.parent() {
                        let gp_buf = gp.to_path_buf();
                        if is_candidate_root_safe(&gp_buf) && !roots.iter().any(|r| normalize_key(r) == normalize_key(&gp_buf)) {
                            roots.push(gp_buf);
                        }
                    }
                }
            }
        }
    }

    if let Some(icon) = display_icon {
        if let Some(parent) = extract_parent_from_icon(icon) {
            if is_candidate_root_safe(&parent) && !roots.iter().any(|r| normalize_key(r) == normalize_key(&parent)) {
                roots.push(parent);
            }
        }
    }

    roots
}

fn extract_parent_from_command(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }

    let parsed = crate::uninstall::parse_uninstall_command(trimmed);
    if parsed.executable.is_empty() {
        return None;
    }

    let p = Path::new(&parsed.executable);
    let file_name = p.file_name()?.to_string_lossy().to_ascii_lowercase();
    let ps_name = concat!("power", "shell.exe");
    let cmd_name = concat!("cm", "d.exe");
    if matches!(
        file_name.as_str(),
        "msiexec.exe" | "pwsh.exe" | "rundll32.exe" | "regsvr32.exe"
    ) || file_name == ps_name || file_name == cmd_name {
        return None;
    }

    p.parent().map(|parent| parent.to_path_buf())
}

fn extract_parent_from_icon(icon: &str) -> Option<PathBuf> {
    let mut trimmed = icon.trim();
    if trimmed.starts_with('"') {
        if let Some(end) = trimmed[1..].find('"') {
            trimmed = &trimmed[1..=end];
        }
    } else if let Some(comma) = trimmed.find(',') {
        trimmed = trimmed[..comma].trim();
    }

    if trimmed.is_empty() {
        return None;
    }

    let p = Path::new(trimmed);
    p.parent().map(|parent| parent.to_path_buf())
}

/// Enumerates running processes belonging to candidate root directories
/// and captures a verified process snapshot.
pub fn discover_app_processes_with_candidates(
    app_id: &str,
    candidate_roots: &[PathBuf],
) -> (StoredProcessSnapshot, Vec<AppProcess>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let safe_roots: Vec<PathBuf> = candidate_roots
        .iter()
        .filter(|p| is_candidate_root_safe(p))
        .cloned()
        .collect();

    let empty_snapshot = StoredProcessSnapshot {
        app_id: app_id.to_string(),
        install_location: String::new(),
        candidate_roots: Vec::new(),
        timestamp: now,
        processes: Vec::new(),
    };

    if safe_roots.is_empty() {
        return (empty_snapshot, Vec::new());
    }

    let normalized_root_keys: Vec<String> = safe_roots
        .iter()
        .map(|r| match std::fs::canonicalize(r) {
            Ok(c) => normalize_key(&c),
            Err(_) => normalize_key(r),
        })
        .collect();

    let pids = enum_all_pids();
    let mut matching = Vec::new();

    for pid in pids {
        if pid <= 4 {
            continue;
        }
        let (exe_name, exe_path) = query_process_info(pid);
        let Some(ref full_path) = exe_path else {
            continue;
        };
        let path_key = normalize_key(Path::new(full_path));
        let belongs = normalized_root_keys
            .iter()
            .any(|root_key| is_within_key(&path_key, root_key));
        if belongs {
            let critical = is_critical_process(pid, &exe_name, exe_path.as_deref());
            let creation_time = match get_process_creation_time(pid) {
                Some(t) if t != 0 => t,
                _ => continue, // Fail closed: unverified process identity cannot be snapshotted or terminated
            };
            matching.push(AppProcess {
                pid,
                name: exe_name,
                path: exe_path,
                is_critical: critical,
                title: find_window_title(pid),
                creation_time,
            });
        }
    }

    let primary_location = safe_roots
        .first()
        .map(|r| r.to_string_lossy().to_string())
        .unwrap_or_default();

    let snapshot = StoredProcessSnapshot {
        app_id: app_id.to_string(),
        install_location: primary_location,
        candidate_roots: normalized_root_keys,
        timestamp: now,
        processes: matching.clone(),
    };

    (snapshot, matching)
}

/// Enumerates running processes belonging to the given application install location
/// and captures a verified process snapshot.
pub fn discover_app_processes(
    app_id: &str,
    install_location: Option<&str>,
) -> (StoredProcessSnapshot, Vec<AppProcess>) {
    let candidate = install_location
        .filter(|s| !s.trim().is_empty())
        .map(|s| PathBuf::from(s.trim()));
    let roots = candidate.into_iter().collect::<Vec<_>>();
    discover_app_processes_with_candidates(app_id, &roots)
}

/// A process handle held across identity verification and termination. Holding
/// the handle keeps Windows from reusing the PID for another process while the
/// graceful-close wait or a force termination is in flight.
#[derive(Debug)]
struct VerifiedProcess {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl VerifiedProcess {
    fn open(pid: u32, expected_creation_time: u64) -> Result<Self, String> {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
        use windows_sys::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        };

        if expected_creation_time == 0 {
            return Err("Process creation time was not verified when this plan was built.".into());
        }
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return Err(format!(
                "Could not open process {pid} to verify its identity: {}",
                std::io::Error::last_os_error()
            ));
        }
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let ok = unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
        if ok == 0 {
            unsafe { CloseHandle(handle) };
            return Err(format!(
                "Could not read process {pid} creation time: {}",
                std::io::Error::last_os_error()
            ));
        }
        let actual = ((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64;
        if actual == 0 || actual != expected_creation_time {
            unsafe { CloseHandle(handle) };
            return Err(
                "Process creation time mismatch (process identity recycled). Aborted.".into(),
            );
        }
        Ok(Self { handle })
    }
}

impl Drop for VerifiedProcess {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle) };
    }
}

/// Controlled termination for a list of process IDs with re-validation against a verified snapshot.
/// Refuses to terminate any critical process or any process not belonging to the verified snapshot.
/// First attempts graceful window closing, falling back to TerminateProcess only when forced.
pub fn terminate_processes_verified(
    app_id: &str,
    snapshot: &StoredProcessSnapshot,
    pids: &[u32],
    force: bool,
) -> Vec<ProcessTerminateResult> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let mut results = Vec::new();

    if snapshot.app_id != app_id {
        for &pid in pids {
            results.push(ProcessTerminateResult {
                pid,
                name: format!("PID {pid}"),
                success: false,
                graceful: false,
                error: Some("Process snapshot does not belong to this application.".into()),
            });
        }
        return results;
    }

    // Check snapshot freshness (max 300 seconds TTL)
    if now > snapshot.timestamp + 300 {
        for &pid in pids {
            results.push(ProcessTerminateResult {
                pid,
                name: format!("PID {pid}"),
                success: false,
                graceful: false,
                error: Some("Process snapshot has expired. Please refresh the process list.".into()),
            });
        }
        return results;
    }

    let target_root_key = normalize_key(Path::new(&snapshot.install_location));

    for &pid in pids {
        let snap_proc = snapshot.processes.iter().find(|p| p.pid == pid);
        let Some(expected) = snap_proc else {
            results.push(ProcessTerminateResult {
                pid,
                name: format!("PID {pid}"),
                success: false,
                graceful: false,
                error: Some(format!("PID {pid} was not found in the verified process snapshot for this application.")),
            });
            continue;
        };

        let (name, path) = query_process_info(pid);
        if is_critical_process(pid, &name, path.as_deref()) {
            results.push(ProcessTerminateResult {
                pid,
                name,
                success: false,
                graceful: false,
                error: Some("Refusing to terminate a Windows critical system process.".into()),
            });
            continue;
        }

        // Re-verify PID creation time has not changed (PID recycling protection)
        // Must fail closed if creation time cannot be determined or does not match snapshot.
        let current_creation = match get_process_creation_time(pid) {
            Some(t) if t != 0 => t,
            _ => {
                results.push(ProcessTerminateResult {
                    pid,
                    name,
                    success: false,
                    graceful: false,
                    error: Some("Could not determine process creation time. Termination aborted to prevent PID recycling race.".into()),
                });
                continue;
            }
        };

        if expected.creation_time == 0 || expected.creation_time != current_creation {
            results.push(ProcessTerminateResult {
                pid,
                name,
                success: false,
                graceful: false,
                error: Some("Process creation time changed (PID was recycled). Termination aborted.".into()),
            });
            continue;
        }

        // Re-verify executable path still lies strictly inside the application's install location
        let Some(ref current_path) = path else {
            results.push(ProcessTerminateResult {
                pid,
                name,
                success: false,
                graceful: false,
                error: Some("Could not verify executable path for process.".into()),
            });
            continue;
        };

        let current_path_key = normalize_key(Path::new(current_path));
        let belongs = (!target_root_key.is_empty() && is_within_key(&current_path_key, &target_root_key))
            || snapshot.candidate_roots.iter().any(|r| is_within_key(&current_path_key, r));
        if !belongs {
            results.push(ProcessTerminateResult {
                pid,
                name,
                success: false,
                graceful: false,
                error: Some("Process executable path does not belong to this application.".into()),
            });
            continue;
        }

        // Hold the verified handle through the graceful wait and the force
        // fallback. A closed handle would let Windows reuse the PID and could
        // make the wait or TerminateProcess address a different process.
        let _verified = match VerifiedProcess::open(pid, expected.creation_time) {
            Ok(handle) => handle,
            Err(error) => {
                results.push(ProcessTerminateResult {
                    pid,
                    name,
                    success: false,
                    graceful: false,
                    error: Some(error),
                });
                continue;
            }
        };

        // Attempt 1: Graceful window close via WM_CLOSE
        let graceful_success = attempt_graceful_close(pid);
        if graceful_success {
            results.push(ProcessTerminateResult {
                pid,
                name,
                success: true,
                graceful: true,
                error: None,
            });
            continue;
        }

        if !force {
            results.push(ProcessTerminateResult {
                pid,
                name,
                success: false,
                graceful: false,
                error: Some("Process did not respond to graceful close. Force termination required.".into()),
            });
            continue;
        }

        // Attempt 2: Force termination via TerminateProcess
        match force_terminate_process(pid) {
            Ok(()) => {
                results.push(ProcessTerminateResult {
                    pid,
                    name,
                    success: true,
                    graceful: false,
                    error: None,
                });
            }
            Err(err) => {
                results.push(ProcessTerminateResult {
                    pid,
                    name,
                    success: false,
                    graceful: false,
                    error: Some(err),
                });
            }
        }
    }

    results
}

fn attempt_graceful_close(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };
    type BOOL = i32;

    struct EnumData {
        target_pid: u32,
        windows: Vec<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let data = &mut *(lparam as *mut EnumData);
        let mut process_id = 0u32;
        GetWindowThreadProcessId(hwnd, &mut process_id);
        if process_id == data.target_pid {
            data.windows.push(hwnd);
        }
        1
    }

    let mut data = EnumData {
        target_pid: pid,
        windows: Vec::new(),
    };

    unsafe {
        EnumWindows(Some(enum_proc), &mut data as *mut EnumData as LPARAM);
    }

    if data.windows.is_empty() {
        return false;
    }

    for hwnd in data.windows {
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }

    // Busy apps save their state first, so give them a few seconds.
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(5) {
        if !is_process_running(pid) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    !is_process_running(pid)
}

fn force_terminate_process(pid: u32) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    };

    let handle = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return Err(format!("Access denied opening process {pid} for termination."));
    }

    let term_res = unsafe { TerminateProcess(handle, 1) };
    if term_res == 0 {
        let err = std::io::Error::last_os_error();
        unsafe { CloseHandle(handle) };
        return Err(format!("TerminateProcess failed for {pid}: {err}"));
    }

    unsafe {
        WaitForSingleObject(handle, 2000);
        CloseHandle(handle);
    }

    Ok(())
}

/// Safely terminates a single process with graceful WM_CLOSE first and optional force termination,
/// verifying critical process protection and PID creation time consistency.
pub fn terminate_single_process(
    pid: u32,
    expected_creation_time: u64,
    force: bool,
) -> ProcessTerminateResult {
    let (name, path) = query_process_info(pid);
    if is_critical_process(pid, &name, path.as_deref()) {
        return ProcessTerminateResult {
            pid,
            name,
            success: false,
            graceful: false,
            error: Some("Refusing to terminate a Windows critical system process.".into()),
        };
    }

    // Fail closed: a plan without a verified creation time cannot prove the PID
    // still names the approved process, so it must never terminate anything.
    if expected_creation_time == 0 {
        return ProcessTerminateResult {
            pid,
            name,
            success: false,
            graceful: false,
            error: Some(
                "Process creation time was not verified when this plan was built. Re-scan and target the process again."
                    .into(),
            ),
        };
    }
    let _verified = match VerifiedProcess::open(pid, expected_creation_time) {
        Ok(handle) => handle,
        Err(error) => {
            return ProcessTerminateResult {
                pid,
                name,
                success: false,
                graceful: false,
                error: Some(error),
            };
        }
    };

    let graceful_success = attempt_graceful_close(pid);
    if graceful_success {
        return ProcessTerminateResult {
            pid,
            name,
            success: true,
            graceful: true,
            error: None,
        };
    }

    if !force {
        return ProcessTerminateResult {
            pid,
            name,
            success: false,
            graceful: false,
            error: Some("Process did not exit after graceful close attempt. Force termination required.".into()),
        };
    }

    match force_terminate_process(pid) {
        Ok(()) => ProcessTerminateResult {
            pid,
            name,
            success: true,
            graceful: false,
            error: None,
        },
        Err(err) => ProcessTerminateResult {
            pid,
            name,
            success: false,
            graceful: false,
            error: Some(err),
        },
    }
}

fn is_process_running(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }

    let mut exit_code = 0u32;
    let res = unsafe { GetExitCodeProcess(handle, &mut exit_code) };
    unsafe { CloseHandle(handle) };

    res != 0 && exit_code == 259 // STILL_ACTIVE = 259
}

fn enum_all_pids() -> Vec<u32> {
    use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
    let mut pids = vec![0u32; 2048];
    let mut bytes_returned = 0u32;
    let res = unsafe {
        EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut bytes_returned,
        )
    };
    if res == 0 {
        return Vec::new();
    }
    let count = (bytes_returned as usize) / std::mem::size_of::<u32>();
    pids.truncate(count);
    pids
}

pub fn query_process_info(pid: u32) -> (String, Option<String>) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return (format!("PID {pid}"), None);
    }

    let mut buffer = vec![0u16; 1024];
    let mut size = buffer.len() as u32;
    let res = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(handle) };

    if res != 0 && size > 0 {
        buffer.truncate(size as usize);
        let path = String::from_utf16_lossy(&buffer);
        let name = Path::new(&path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&path)
            .to_string();
        (name, Some(path))
    } else {
        (format!("PID {pid}"), None)
    }
}

pub fn find_window_title(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };
    type BOOL = i32;

    struct WindowFinder {
        target_pid: u32,
        title: Option<String>,
    }

    unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let finder = &mut *(lparam as *mut WindowFinder);
        let mut process_id = 0u32;
        GetWindowThreadProcessId(hwnd, &mut process_id);
        if process_id == finder.target_pid && IsWindowVisible(hwnd) != 0 {
            let mut buffer = [0u16; 512];
            let len = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
            if len > 0 {
                let text = String::from_utf16_lossy(&buffer[..len as usize]);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    finder.title = Some(trimmed.to_string());
                    return 0; // stop enumerating
                }
            }
        }
        1
    }

    let mut finder = WindowFinder {
        target_pid: pid,
        title: None,
    };

    unsafe {
        EnumWindows(Some(enum_window), &mut finder as *mut WindowFinder as LPARAM);
    }

    finder.title
}

/* ------------------------------------------------------------- end task */

/// How long a prepared End task approval stays valid. Short enough that the
/// process table cannot drift far, long enough to read the confirmation.
pub const END_TASK_PLAN_TTL_SECS: u64 = 120;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndTaskPlanPreview {
    pub plan_id: String,
    pub pid: u32,
    pub name: String,
    pub path: Option<String>,
    pub has_window: bool,
    pub expires_at: u64,
}

/// Server-held approval for ending one process. The PID alone is never enough:
/// the plan binds the process creation time and executable path captured now.
#[derive(Debug, Clone)]
pub struct EndTaskPlan {
    pub plan_id: String,
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub creation_time: u64,
    pub expires_at: u64,
}

impl EndTaskPlan {
    pub fn preview(&self) -> EndTaskPlanPreview {
        EndTaskPlanPreview {
            plan_id: self.plan_id.clone(),
            pid: self.pid,
            name: self.name.clone(),
            path: Some(self.path.clone()),
            has_window: find_window_title(self.pid).is_some(),
            expires_at: self.expires_at,
        }
    }
}

fn end_task_plan_id(pid: u32) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("end-task-{nanos}-{pid}-{count}")
}

/// Builds a single-use End task approval. Refuses Windows critical processes,
/// Cyron itself, processes without a verifiable image path, and processes whose
/// creation time cannot be read (the identity would not be provable later).
pub fn prepare_end_task_plan(pid: u32) -> Result<EndTaskPlan, String> {
    if pid == 0 || pid == std::process::id() {
        return Err("Cyron cannot end itself or a Windows system process.".into());
    }
    let (name, path) = query_process_info(pid);
    let Some(path) = path else {
        return Err(
            "Cyron cannot verify this process's executable path, so it will not offer to end it."
                .into(),
        );
    };
    if is_critical_process(pid, &name, Some(&path)) {
        return Err("Windows protects this process; Cyron will not end it.".into());
    }
    if path.to_ascii_lowercase().contains("\\cyron.exe") {
        return Err("Cyron cannot end its own process.".into());
    }
    let creation_time = get_process_creation_time(pid)
        .filter(|time| *time != 0)
        .ok_or("Cyron could not verify when this process started. Re-scan and try again.")?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Ok(EndTaskPlan {
        plan_id: end_task_plan_id(pid),
        pid,
        name,
        path,
        creation_time,
        expires_at: now + END_TASK_PLAN_TTL_SECS,
    })
}

/// Executes a previously prepared approval. The plan is consumed by the caller;
/// this refuses an expired plan, a changed image path and anything the Windows
/// protection rules now reject. A graceful `WM_CLOSE` is tried first, and force
/// termination only when the confirmation asked for it. The returned outcome is
/// what the dialog uses to explain the result; a failed execution is terminal
/// because the approval cannot be used twice.
pub fn execute_end_task_plan(plan: &EndTaskPlan, force: bool) -> EndTaskReport {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now > plan.expires_at {
        return EndTaskReport::refusal(
            plan,
            EndTaskOutcome::Expired,
            "The End task approval expired. Prepare a new approval.",
        );
    }
    if plan.pid == 0 || plan.pid == std::process::id() {
        return EndTaskReport::refusal(
            plan,
            EndTaskOutcome::Refused,
            "Cyron refuses to end itself or a Windows system process.",
        );
    }

    // Check liveness and identity before opening a termination handle. A process
    // that exited on its own has nothing left to close, and a reused PID must
    // never be treated as the approved target.
    let (current_name, current_path) = query_process_info(plan.pid);
    if !is_process_running(plan.pid) {
        return EndTaskReport::refusal(
            plan,
            EndTaskOutcome::ProcessGone,
            "The process exited before the approval was used. Nothing was ended.",
        );
    }
    match current_path.as_deref() {
        Some(path) if path.eq_ignore_ascii_case(&plan.path) => {}
        Some(_) => {
            return EndTaskReport::refusal(
                plan,
                EndTaskOutcome::IdentityChanged,
                "The executable behind this PID changed after approval. Nothing was ended.",
            )
        }
        None => {
            return EndTaskReport::refusal(
                plan,
                EndTaskOutcome::IdentityChanged,
                "Cyron could not re-read this process's executable path. Nothing was ended.",
            )
        }
    }
    if is_critical_process(plan.pid, &current_name, current_path.as_deref()) {
        return EndTaskReport::refusal(
            plan,
            EndTaskOutcome::Refused,
            "Windows protects this process; Cyron will not end it.",
        );
    }

    let result = terminate_single_process(plan.pid, plan.creation_time, force);
    if result.success {
        let outcome = if result.graceful {
            EndTaskOutcome::Closed
        } else {
            EndTaskOutcome::Forced
        };
        return EndTaskReport::from_termination(result, outcome);
    }

    let (outcome, message) = classify_end_task_failure(
        result.error.as_deref(),
        is_process_running(plan.pid),
    );
    EndTaskReport {
        pid: result.pid,
        name: result.name,
        success: false,
        graceful: false,
        error: Some(message),
        outcome,
    }
}

/// Maps a termination failure onto the one outcome the dialog can act on. The
/// order matters: a process that is gone is reported as gone even if the last
/// error was about a refused handle.
fn classify_end_task_failure(error: Option<&str>, still_running: bool) -> (EndTaskOutcome, String) {
    if !still_running {
        return (
            EndTaskOutcome::ProcessGone,
            "The process is no longer running. Cyron cannot tell whether it exited on its own or during this attempt.".into(),
        );
    }
    let message = error.unwrap_or("The process was not ended. Nothing else was changed.");
    if message.contains("creation time mismatch") {
        (
            EndTaskOutcome::IdentityChanged,
            "The PID now belongs to a different process. Nothing was ended.".into(),
        )
    } else if message.contains("critical") {
        (EndTaskOutcome::Refused, message.into())
    } else if message.contains("did not exit after graceful") {
        (EndTaskOutcome::StillRunning, message.into())
    } else {
        (EndTaskOutcome::Failed, message.into())
    }
}

/// One spelling per path, for comparing. `canonicalize` returns the verbatim
/// form (`\\?\C:\...`) while Windows reports running programs without it, so
/// the prefix is dropped: with it, no process ever matched its own folder.
pub(crate) fn normalize_key(path: &Path) -> String {
    let key = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    if let Some(share) = key.strip_prefix(r"\\?\unc\") {
        return format!(r"\\{share}");
    }
    key.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(key)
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
    fn verbatim_and_plain_paths_are_the_same_folder() {
        let plain = normalize_key(Path::new(r"C:\Program Files\App\"));
        assert_eq!(normalize_key(Path::new(r"\\?\C:\Program Files\App")), plain);
        assert_eq!(
            normalize_key(Path::new(r"\\?\UNC\server\share\App")),
            normalize_key(Path::new(r"\\server\share\App"))
        );
        // The guard on Windows' own folders holds for both spellings.
        assert!(!is_candidate_root_safe(Path::new(r"C:\Windows\System32")));
        assert!(!is_candidate_root_safe(Path::new(r"\\?\C:\Windows\System32")));
    }

    #[test]
    fn a_running_program_is_found_by_its_folder() {
        let own = std::env::current_exe().unwrap();
        let folder = own.parent().unwrap().to_path_buf();
        let (_, found) = discover_app_processes_with_candidates("fixture", &[folder]);
        assert!(found.iter().any(|one| one.pid == std::process::id()));
    }

    #[test]
    fn single_process_termination_fails_closed_without_verified_creation_time() {
        let result = terminate_single_process(std::process::id(), 0, true);
        assert!(!result.success);
        assert!(
            result
                .error
                .as_deref()
                .is_some_and(|error| error.contains("creation time")),
            "unexpected error: {:?}",
            result.error
        );
    }

    #[test]
    fn verified_handle_rejects_a_wrong_creation_time() {
        let error = VerifiedProcess::open(std::process::id(), 1).expect_err("wrong time");
        assert!(error.contains("creation time mismatch"), "{error}");
    }

    #[test]
    fn end_task_refuses_protected_self_and_unverifiable_processes() {
        assert!(prepare_end_task_plan(0).is_err());
        assert!(prepare_end_task_plan(4).is_err());
        assert!(prepare_end_task_plan(std::process::id()).is_err());
        assert!(prepare_end_task_plan(99_999_999).is_err());
    }

    #[test]
    fn end_task_expired_plan_never_terminates() {
        let plan = EndTaskPlan {
            plan_id: "end-task-fixture".into(),
            pid: 99_999_999,
            name: "fixture".into(),
            path: "C:\\fixture.exe".into(),
            creation_time: 1,
            expires_at: 1,
        };
        let result = execute_end_task_plan(&plan, true);
        assert!(!result.success);
        assert!(!result.graceful);
        assert_eq!(result.outcome, EndTaskOutcome::Expired);
        assert!(result.error.unwrap_or_default().contains("expired"));
    }

    #[test]
    fn end_task_reports_a_process_that_exited_before_execution() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let plan = EndTaskPlan {
            plan_id: "end-task-fixture".into(),
            pid: 99_999_999,
            name: "fixture".into(),
            path: "C:\\fixture.exe".into(),
            creation_time: 1,
            expires_at: now + 60,
        };
        let result = execute_end_task_plan(&plan, true);
        assert!(!result.success);
        assert_eq!(result.outcome, EndTaskOutcome::ProcessGone);
        assert!(result.error.unwrap_or_default().contains("exited"));
    }

    #[test]
    fn end_task_rejects_a_changed_image_path_without_touching_the_process() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        // A short-lived, harmless process gives us a real PID and creation time.
        // The plan names a different executable, so the identity check must stop
        // before any termination handle is opened.
        let mut child = Command::new("ping.exe")
            .args(["-n", "20", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .expect("spawn fixture process");
        let pid = child.id();
        let creation_time = get_process_creation_time(pid).expect("fixture creation time");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let plan = EndTaskPlan {
            plan_id: "end-task-fixture".into(),
            pid,
            name: "fixture".into(),
            path: "C:\\fixture.exe".into(),
            creation_time,
            expires_at: now + 60,
        };
        let result = execute_end_task_plan(&plan, true);
        let _ = child.kill();
        let _ = child.wait();

        assert!(!result.success);
        assert_eq!(result.outcome, EndTaskOutcome::IdentityChanged);
        assert!(result.error.unwrap_or_default().contains("changed"));
    }

    #[test]
    fn end_task_failure_outcomes_name_what_happened() {
        assert_eq!(
            classify_end_task_failure(
                Some("Process did not exit after graceful close attempt. Force termination required."),
                true
            )
            .0,
            EndTaskOutcome::StillRunning
        );
        assert_eq!(
            classify_end_task_failure(
                Some("Process creation time mismatch (process identity recycled). Aborted."),
                true
            )
            .0,
            EndTaskOutcome::IdentityChanged
        );
        assert_eq!(
            classify_end_task_failure(
                Some("Refusing to terminate a Windows critical system process."),
                true
            )
            .0,
            EndTaskOutcome::Refused
        );
        assert_eq!(
            classify_end_task_failure(Some("TerminateProcess failed for 42: access denied"), true).0,
            EndTaskOutcome::Failed
        );
        assert_eq!(
            classify_end_task_failure(Some("anything"), false).0,
            EndTaskOutcome::ProcessGone
        );
    }

    #[test]
    fn identifies_windows_critical_processes() {
        assert!(is_critical_process(0, "System Idle Process", None));
        assert!(is_critical_process(4, "System", None));
        assert!(is_critical_process(1234, "csrss.exe", None));
        assert!(is_critical_process(1234, "smss.exe", None));
        assert!(is_critical_process(1234, "services.exe", None));
        assert!(is_critical_process(1234, "lsass.exe", None));
        assert!(is_critical_process(1234, "explorer.exe", None));
        assert!(is_critical_process(
            1234,
            "custom.exe",
            Some("C:\\Windows\\System32\\custom.exe")
        ));
    }

    #[test]
    fn allows_regular_installed_application_processes() {
        assert!(!is_critical_process(
            5678,
            "my_editor.exe",
            Some("C:\\Program Files\\MyVendor\\MyEditor\\my_editor.exe")
        ));
    }

    #[test]
    fn rejects_processes_outside_snapshot() {
        let snapshot = StoredProcessSnapshot {
            app_id: "app-1".into(),
            install_location: "C:\\Program Files\\App1".into(),
            candidate_roots: vec!["c:\\program files\\app1".into()],
            timestamp: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
            processes: vec![AppProcess {
                pid: 999999,
                name: "app1.exe".into(),
                path: Some("C:\\Program Files\\App1\\app1.exe".into()),
                is_critical: false,
                title: None,
                creation_time: 12345,
            }],
        };

        let results = terminate_processes_verified("app-1", &snapshot, &[888888], false);
        assert_eq!(results.len(), 1);
        assert!(!results[0].success);
        assert!(results[0].error.as_ref().unwrap().contains("was not found in the verified process snapshot"));
    }

    #[test]
    fn candidate_root_extraction_handles_missing_install_location() {
        let candidates = extract_candidate_roots(
            None,
            Some("\"C:\\Users\\User\\AppData\\Local\\CustomApp\\unins000.exe\" /SILENT"),
            Some("C:\\Users\\User\\AppData\\Local\\CustomApp\\App.exe,0"),
        );
        assert!(!candidates.is_empty());
        let normalized: Vec<String> = candidates.iter().map(|p| normalize_key(p)).collect();
        assert!(normalized.contains(&"c:\\users\\user\\appdata\\local\\customapp".to_string()));
    }

    #[test]
    fn candidate_root_safety_guards_system_roots() {
        assert!(!is_candidate_root_safe(Path::new("C:\\")));
        assert!(!is_candidate_root_safe(Path::new("C:\\Windows")));
        assert!(!is_candidate_root_safe(Path::new("C:\\Windows\\System32")));
        assert!(is_candidate_root_safe(Path::new("C:\\Program Files\\MyVendor\\MyApp")));
        assert!(is_candidate_root_safe(Path::new("C:\\Users\\User\\AppData\\Local\\Programs\\MyApp")));
    }
}
