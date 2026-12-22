//! Real End task integration tests.
//!
//! These tests drive the same `prepare_end_task_plan` and
//! `execute_end_task_plan` functions the UI commands call, against a disposable
//! process this test binary spawns itself. The helper is another copy of this
//! test executable, selected by `--ignored --exact`, so no external program is
//! killed and no user process is touched.
//!
//! The helper creates a real visible window. `graceful` lets Windows close it
//! through WM_CLOSE; `ignore` refuses WM_CLOSE so the force path can be proved.
//! Every success assertion is paired with an OS-side `Child::try_wait` check.

#![cfg(windows)]

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use cyron_core::process::{
    execute_end_task_plan, find_window_title, prepare_end_task_plan, EndTaskOutcome,
};

const HELPER_ENV: &str = "CYRON_END_TASK_HELPER";
const HELPER_TEST: &str = "end_task_window_helper";

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(Some(0)).collect()
}

/// The helper is the same test binary in a special ignored test. Running it
/// this way keeps the fixture on the same build, architecture and dependency
/// set as the code under test.
fn spawn_helper_at(executable: &Path, mode: &str) -> Child {
    Command::new(executable)
        .args(["--ignored", "--exact", HELPER_TEST, "--test-threads=1"])
        .env(HELPER_ENV, mode)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("could not spawn {}: {error}", executable.display()))
}

fn spawn_helper(mode: &str) -> Child {
    let executable = std::env::current_exe().expect("test executable path");
    spawn_helper_at(&executable, mode)
}

fn wait_for_window(child: &mut Child) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(title) = find_window_title(child.id()) {
            return title;
        }
        if let Some(status) = child.try_wait().expect("helper status") {
            panic!("helper exited before creating its window: {status}");
        }
        assert!(
            Instant::now() < deadline,
            "helper never created a visible window"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("helper status") {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn reap(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn graceful_close_ends_the_real_process_and_the_os_confirms_it() {
    let mut child = spawn_helper("graceful");
    let pid = child.id();
    let title = wait_for_window(&mut child);
    assert!(title.contains("Cyron End Task Fixture"), "{title}");

    let plan = prepare_end_task_plan(pid).expect("prepare a real End task plan");
    assert_eq!(plan.pid, pid);
    assert!(
        plan.name.to_ascii_lowercase().starts_with("end_task_real"),
        "unexpected plan name: {}",
        plan.name
    );
    assert!(
        plan.preview().has_window,
        "the fixture window must be visible"
    );
    assert!(plan.expires_at > 0);

    let report = execute_end_task_plan(&plan, false);
    let status = wait_for_exit(&mut child, Duration::from_secs(5));

    assert!(report.success, "graceful report: {report:?}");
    assert_eq!(report.outcome, EndTaskOutcome::Closed);
    assert!(report.graceful);
    assert_eq!(report.pid, pid);
    assert!(report.error.is_none());
    assert!(
        status.is_some(),
        "PID {pid} was still running after a graceful close"
    );
    assert!(status.expect("helper exit status").success());
}

#[test]
fn forced_close_ends_an_unresponsive_real_process_and_the_os_confirms_it() {
    let mut child = spawn_helper("ignore");
    let pid = child.id();
    wait_for_window(&mut child);

    let plan = prepare_end_task_plan(pid).expect("prepare a real End task plan");
    let report = execute_end_task_plan(&plan, true);
    let status = wait_for_exit(&mut child, Duration::from_secs(5));

    assert!(report.success, "forced report: {report:?}");
    assert_eq!(report.outcome, EndTaskOutcome::Forced);
    assert!(!report.graceful);
    assert_eq!(report.pid, pid);
    assert!(report.error.is_none());
    assert!(status.is_some(), "PID {pid} survived TerminateProcess");
}

#[test]
fn declining_force_leaves_the_process_alive_and_reports_still_running() {
    let mut child = spawn_helper("ignore");
    let pid = child.id();
    wait_for_window(&mut child);

    let plan = prepare_end_task_plan(pid).expect("prepare a real End task plan");
    let report = execute_end_task_plan(&plan, false);

    assert!(!report.success);
    assert_eq!(report.outcome, EndTaskOutcome::StillRunning);
    assert!(!report.graceful);
    assert!(
        report
            .error
            .as_deref()
            .is_some_and(|error| error.contains("Force termination required")),
        "unexpected error: {:?}",
        report.error
    );
    assert!(
        child.try_wait().expect("helper status").is_none(),
        "the process must still be running after a declined force close"
    );
    reap(&mut child);
}

#[test]
fn a_process_that_exits_before_execution_is_reported_as_gone() {
    let mut child = spawn_helper("graceful");
    let pid = child.id();
    wait_for_window(&mut child);

    let plan = prepare_end_task_plan(pid).expect("prepare a real End task plan");
    child.kill().expect("kill fixture");
    child.wait().expect("reap fixture");
    assert!(child.try_wait().expect("fixture status").is_some());

    let report = execute_end_task_plan(&plan, true);
    assert!(!report.success);
    assert_eq!(report.outcome, EndTaskOutcome::ProcessGone);
    assert!(
        report
            .error
            .as_deref()
            .is_some_and(|error| error.contains("exited before")),
        "unexpected error: {:?}",
        report.error
    );
}

#[test]
fn a_changed_image_path_is_refused_without_touching_the_process() {
    let mut child = spawn_helper("ignore");
    let pid = child.id();
    wait_for_window(&mut child);

    let mut plan = prepare_end_task_plan(pid).expect("prepare a real End task plan");
    plan.path = "C:\\cyron-end-task-does-not-exist\\different.exe".into();

    let report = execute_end_task_plan(&plan, true);
    assert!(!report.success);
    assert_eq!(report.outcome, EndTaskOutcome::IdentityChanged);
    assert!(
        report
            .error
            .as_deref()
            .is_some_and(|error| error.contains("changed")),
        "unexpected error: {:?}",
        report.error
    );
    assert!(
        child.try_wait().expect("helper status").is_none(),
        "identity refusal must not terminate the process"
    );
    reap(&mut child);
}

#[test]
fn a_real_process_with_a_protected_name_is_refused_before_any_action() {
    let source = std::env::current_exe().expect("test executable path");
    let parent = source.parent().expect("test executable directory");
    let protected: PathBuf = parent.join("csrss.exe");
    if protected.exists() {
        // Never overwrite an existing file. The name is the protection input,
        // so a uniquely named copy cannot stand in for this test.
        eprintln!(
            "skipping protected-name test: {} already exists",
            protected.display()
        );
        return;
    }
    fs::copy(&source, &protected).expect("copy the fixture beside its dependencies");

    let mut child = spawn_helper_at(&protected, "ignore");
    let pid = child.id();
    wait_for_window(&mut child);

    let result = prepare_end_task_plan(pid);
    let error = result.expect_err("a process named csrss.exe must be refused");
    assert!(
        error.to_ascii_lowercase().contains("protect"),
        "unexpected refusal: {error}"
    );
    assert!(
        child.try_wait().expect("helper status").is_none(),
        "a refused plan must not terminate the process"
    );

    reap(&mut child);
    let _ = fs::remove_file(&protected);
}

/* ------------------------------------------------------------ helper process */

fn helper_window() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostQuitMessage,
        RegisterClassW, ShowWindow, TranslateMessage, MSG, SW_SHOW, WM_CLOSE, WM_DESTROY,
        WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_CLOSE {
            let ignore = std::env::var(HELPER_ENV).as_deref() == Ok("ignore");
            if ignore {
                return 0;
            }
        }
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(window, message, wparam, lparam)
    }

    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    assert!(!instance.is_null(), "GetModuleHandleW failed");

    let class_name = wide("CyronEndTaskFixtureWindow");
    let title = wide("Cyron End Task Fixture");
    let window_class = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    assert_ne!(
        unsafe { RegisterClassW(&window_class) },
        0,
        "RegisterClassW failed"
    );

    let window = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            120,
            120,
            420,
            220,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    assert!(!window.is_null(), "CreateWindowExW failed");
    unsafe { ShowWindow(window, SW_SHOW) };

    let mut message: MSG = unsafe { std::mem::zeroed() };
    loop {
        let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    // The message loop only ends after WM_DESTROY. Exit without returning to
    // the test harness so the parent sees the process disappear promptly.
    std::process::exit(0);
}

/// Not a test in normal runs: the parent test spawns this exact ignored test as
/// a disposable GUI process. The mode comes from `CYRON_END_TASK_HELPER`.
#[test]
#[ignore = "spawned by the real End task integration tests"]
fn end_task_window_helper() {
    let mode = std::env::var(HELPER_ENV).unwrap_or_default();
    if mode != "graceful" && mode != "ignore" {
        return;
    }
    helper_window();
}
