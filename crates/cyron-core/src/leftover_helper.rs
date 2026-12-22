//! The one step that needs an administrator, on its own.
//!
//! Cyron's window keeps running without raised rights. When leftovers need
//! them, Windows asks once, a second copy of Cyron removes exactly those
//! items without showing a window, and it exits. A copy started for anything
//! else does nothing.
//!
//! The request travels through a file the user could change, so its SHA-256
//! goes on the command line that Windows shows and starts. The helper still
//! trusts nothing in it: `leftover_cleanup` repeats every safety check, reads
//! the installed programs itself, and only acts on paths that pass.

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_CANCELLED, HWND, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE,
};

use crate::cleanup::{PurgeReport, RestoreReport};
use crate::leftover_cleanup::{self, CleanupOutcome, CleanupRequest};
use crate::leftover_guard::Installed;
use crate::leftover_store;
use crate::leftovers::{generate_crypto_nonce, hex_digest};

/// First command-line argument that turns Cyron into the helper.
pub const HELPER_ARG: &str = "--leftovers-helper";
const MAX_REQUEST: u64 = 4 * 1024 * 1024;
/// Long enough for a very large program on a slow drive.
const TIMEOUT_MS: u32 = 30 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "task")]
enum Task {
    Clean { request: CleanupRequest },
    PutBack { run_id: String },
    Purge { run_id: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Answer {
    Cleaned(Result<CleanupOutcome, String>),
    PutBack(Result<PlainRestore, String>),
    Purged(Result<PlainPurge, String>),
}

/// The report types only serialise, so these carry them across.
#[derive(Debug, Serialize, Deserialize)]
struct PlainRestore {
    restored: u64,
    skipped: u64,
    failed: u64,
    errors: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PlainPurge {
    removed_files: u64,
    freed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperError {
    /// The person answered No to Windows.
    Declined,
    Failed(String),
}

impl From<HelperError> for String {
    fn from(error: HelperError) -> Self {
        match error {
            HelperError::Declined => {
                "Windows didn't get your permission, so nothing changed.".into()
            }
            HelperError::Failed(why) => why,
        }
    }
}

/* ---------------------------------------------------------------- the ask */

/// Removes the request's items with administrator rights. Asks Windows for
/// them unless this process already has them.
pub fn clean(request: &CleanupRequest, data_dir: &Path) -> Result<CleanupOutcome, HelperError> {
    let task = Task::Clean { request: request.clone() };
    match ask(&task, data_dir)? {
        Answer::Cleaned(result) => result.map_err(HelperError::Failed),
        _ => Err(unexpected()),
    }
}

pub fn put_back(run_id: &str, data_dir: &Path) -> Result<RestoreReport, HelperError> {
    match ask(&Task::PutBack { run_id: run_id.into() }, data_dir)? {
        Answer::PutBack(result) => result
            .map(|report| RestoreReport {
                run_id: run_id.into(),
                restored: report.restored,
                skipped: report.skipped,
                failed: report.failed,
                errors: report.errors,
            })
            .map_err(HelperError::Failed),
        _ => Err(unexpected()),
    }
}

pub fn purge(run_id: &str, data_dir: &Path) -> Result<PurgeReport, HelperError> {
    match ask(&Task::Purge { run_id: run_id.into() }, data_dir)? {
        Answer::Purged(result) => result
            .map(|report| PurgeReport {
                run_id: run_id.into(),
                removed_files: report.removed_files,
                freed_bytes: report.freed_bytes,
            })
            .map_err(HelperError::Failed),
        _ => Err(unexpected()),
    }
}

fn unexpected() -> HelperError {
    HelperError::Failed("Cyron's helper gave an answer it shouldn't have.".into())
}

fn ask(task: &Task, data_dir: &Path) -> Result<Answer, HelperError> {
    if crate::mft::is_elevated() {
        return Ok(perform(task));
    }
    let failed = |why: String| HelperError::Failed(why);
    let json = serde_json::to_vec(task).map_err(|error| failed(error.to_string()))?;
    let nonce = generate_crypto_nonce(16);
    let file = data_dir.join(format!("leftovers-request-{nonce}.json"));
    fs::create_dir_all(data_dir)
        .and_then(|()| fs::write(&file, &json))
        .map_err(|error| failed(format!("Cyron couldn't prepare the removal: {error}")))?;
    let started = start_elevated(&[
        HELPER_ARG,
        &file.to_string_lossy(),
        &digest(&json),
        &nonce,
    ]);
    let _ = fs::remove_file(&file);
    started?;
    let answer = leftover_store::read_result(&nonce).ok_or_else(|| {
        failed("Cyron's helper stopped before it finished. Check Leftovers again.".into())
    })?;
    serde_json::from_slice(&answer).map_err(|_| unexpected())
}

fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex_digest(&Sha256::digest(bytes))
}

fn own_window() -> HWND {
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        if process == GetCurrentProcessId() {
            window
        } else {
            std::ptr::null_mut()
        }
    }
}

/// Starts this program elevated and waits until it is done.
fn start_elevated(arguments: &[&str]) -> Result<(), HelperError> {
    let wide = |text: &OsStr| text.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let program = std::env::current_exe()
        .map_err(|error| HelperError::Failed(format!("Cyron couldn't find itself: {error}")))?;
    let file = wide(program.as_os_str());
    // None of these can hold a quote: paths can't, and the rest is hex.
    let line = arguments
        .iter()
        .map(|argument| format!("\"{argument}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let line = wide(OsStr::new(&line));
    let verb = wide(OsStr::new("runas"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        hwnd: own_window(),
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: line.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let code = GetLastError();
            return Err(if code == ERROR_CANCELLED {
                HelperError::Declined
            } else {
                HelperError::Failed(format!(
                    "Windows couldn't ask for permission: {}",
                    std::io::Error::from_raw_os_error(code as i32)
                ))
            });
        }
        if info.hProcess.is_null() {
            return Err(HelperError::Failed("Windows didn't start Cyron's helper.".into()));
        }
        let waited = WaitForSingleObject(info.hProcess, TIMEOUT_MS);
        CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 {
            return Err(HelperError::Failed(
                "Removing is taking very long. Cyron's helper is still working; check Leftovers again later.".into(),
            ));
        }
    }
    Ok(())
}

/* ------------------------------------------------------------- the helper */

/// Entry point for `cyron.exe --leftovers-helper <file> <sha256> <nonce>`.
/// `args` is everything after the flag. Returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let [file, expected, nonce] = args else { return 2 };
    let is_hex = |text: &str, length: usize| {
        text.len() == length && text.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    if !is_hex(expected, 64) || !is_hex(nonce, 32) || !crate::mft::is_elevated() {
        return 2;
    }
    let Some(task) = read_task(&PathBuf::from(file), expected) else { return 3 };
    // Without a safe place there is nowhere to answer either.
    if leftover_store::prepare_protected().is_err() {
        return 4;
    }
    let answer = perform(&task);
    let written = serde_json::to_vec(&answer)
        .map_err(|error| error.to_string())
        .and_then(|json| leftover_store::write_result(nonce, &json));
    match written {
        Ok(()) => 0,
        Err(_) => 5,
    }
}

fn read_task(file: &Path, expected: &str) -> Option<Task> {
    let size = fs::metadata(file).ok()?.len();
    if size > MAX_REQUEST {
        return None;
    }
    let bytes = fs::read(file).ok()?;
    if !digest(&bytes).eq_ignore_ascii_case(expected) {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// Does the work in this process, which must be elevated.
fn perform(task: &Task) -> Answer {
    let root = leftover_store::prepare_protected();
    match task {
        Task::Clean { request } => Answer::Cleaned(root.and_then(|root| {
            leftover_cleanup::run(request, &root, true, &Installed::read(), &|_| {})
        })),
        Task::PutBack { run_id } => Answer::PutBack(root.and_then(|root| {
            leftover_cleanup::put_back(&root, run_id, true).map(|report| PlainRestore {
                restored: report.restored,
                skipped: report.skipped,
                failed: report.failed,
                errors: report.errors,
            })
        })),
        Task::Purge { run_id } => Answer::Purged(root.and_then(|root| {
            leftover_cleanup::purge(&root, run_id, true).map(|report| PlainPurge {
                removed_files: report.removed_files,
                freed_bytes: report.freed_bytes,
            })
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_request_is_refused() {
        let file = std::env::temp_dir().join(format!("cyron-request-{}.json", generate_crypto_nonce(6)));
        let task = Task::Purge { run_id: "leftovers-1".into() };
        let json = serde_json::to_vec(&task).unwrap();
        fs::write(&file, &json).unwrap();
        assert!(read_task(&file, &digest(&json)).is_some());
        fs::write(&file, serde_json::to_vec(&Task::Purge { run_id: "other".into() }).unwrap()).unwrap();
        assert!(read_task(&file, &digest(&json)).is_none());
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_helper_refuses_anything_but_a_request() {
        assert_eq!(main(&[]), 2);
        assert_eq!(main(&["x".into(), "y".into(), "z".into()]), 2);
        assert_eq!(main(&["x".into(), "0".repeat(64), "../../evil".into()]), 2);
    }
}
