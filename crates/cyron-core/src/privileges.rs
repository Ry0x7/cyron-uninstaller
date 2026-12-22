use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::w;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, ERROR_CANCELLED,
    ERROR_FILE_NOT_FOUND, HANDLE, HWND, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, TokenPrimary, SECURITY_ATTRIBUTES,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, CreateProcessWithTokenW, OpenMutexW, OpenProcess, OpenProcessToken,
    WaitForSingleObject, CREATE_NO_WINDOW, LOGON_WITH_PROFILE, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, GetWindowThreadProcessId, SW_SHOWNORMAL,
};

const RESTART_ARG: &str = "--privilege-restart";
const RESTART_TIMEOUT_MS: u32 = 30_000;

#[derive(Default)]
pub(crate) struct SessionWrites(Mutex<SessionWriteState>);

#[derive(Default)]
struct SessionWriteState {
    active: usize,
    restarting: bool,
}

pub(crate) struct SessionWrite<'a> {
    session: &'a SessionWrites,
    restart: bool,
}

impl SessionWrites {
    pub(crate) fn begin(&self) -> Result<SessionWrite<'_>, String> {
        self.enter(false)
    }

    pub(crate) fn restart(&self) -> Result<SessionWrite<'_>, String> {
        self.enter(true)
    }

    fn enter(&self, restart: bool) -> Result<SessionWrite<'_>, String> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| "Cyron's operation state is unavailable.")?;
        if state.restarting {
            return Err("Cyron is already restarting.".into());
        }
        if restart && state.active != 0 {
            return Err("Wait for the current operation to finish before restarting Cyron.".into());
        }
        if restart {
            state.restarting = true;
        } else {
            state.active += 1;
        }
        Ok(SessionWrite {
            session: self,
            restart,
        })
    }
}

impl Drop for SessionWrite<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.session.0.lock() {
            if self.restart {
                state.restarting = false;
            } else {
                state.active -= 1;
            }
        }
    }
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

fn restart_name(nonce: &str) -> Vec<u16> {
    wide(format!("Local\\Cyron.PrivilegeRestart.{nonce}"))
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn restart_lock(nonce: &str) -> io::Result<OwnedHandle> {
    let name = restart_name(nonce);
    let mut descriptor = null_mut();
    // Either interactive account can wait, including after a credential-based UAC prompt.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;SY)(A;;GA;;;OW)(A;;0x00100000;;;IU)"),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let (handle, error) = unsafe {
        let handle = CreateMutexW(&attributes, 1, name.as_ptr());
        let error = GetLastError();
        LocalFree(descriptor);
        (handle, error)
    };
    if handle.is_null() {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    let lock = owned(handle)?;
    if error == ERROR_ALREADY_EXISTS {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "restart already pending",
        ));
    }
    Ok(lock)
}

pub(crate) fn wait_for_restart(args: &[String]) -> io::Result<bool> {
    let [flag, nonce] = args else {
        return Ok(false);
    };
    if flag != RESTART_ARG
        || nonce.len() != 32
        || !nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Ok(false);
    }
    let name = restart_name(nonce);
    let lock = match owned(unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) }) {
        Ok(lock) => lock,
        Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => return Ok(true),
        Err(error) => return Err(error),
    };
    match unsafe { WaitForSingleObject(lock.as_raw_handle(), RESTART_TIMEOUT_MS) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(true),
        _ => Err(io::Error::other(
            "The previous Cyron session did not close.",
        )),
    }
}

// This call runs on the window thread, which owns the restart lock until the app closes.
pub(crate) fn launch(elevated: bool, owner: HWND) -> io::Result<Option<OwnedHandle>> {
    let executable = std::env::current_exe()?;
    let nonce = crate::leftovers::generate_crypto_nonce(16);
    let lock = restart_lock(&nonce)?;
    let parameters = format!("{RESTART_ARG} {nonce}");
    if elevated {
        let file = wide(&executable);
        let arguments = wide(parameters);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: owner,
            lpVerb: w!("runas"),
            lpFile: file.as_ptr(),
            lpParameters: arguments.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                return Ok(None);
            }
            return Err(error);
        }
    } else {
        launch_as_desktop_user(&executable, &parameters)?;
    }
    Ok(Some(lock))
}

fn launch_as_desktop_user(executable: &Path, parameters: &str) -> io::Result<()> {
    unsafe {
        let shell = GetShellWindow();
        let mut pid = 0;
        if shell.is_null() || GetWindowThreadProcessId(shell, &mut pid) == 0 {
            return Err(io::Error::other(
                "The Windows desktop session is unavailable.",
            ));
        }
        let process = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid))?;
        let mut token = null_mut();
        if OpenProcessToken(
            process.as_raw_handle(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut token,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let token = owned(token)?;
        if crate::mft::token_is_elevated(token.as_raw_handle())? {
            return Err(io::Error::other(
                "Windows Explorer is running as administrator.",
            ));
        }
        let mut primary = null_mut();
        if DuplicateTokenEx(
            token.as_raw_handle(),
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY,
            null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let primary = owned(primary)?;
        let file = wide(executable);
        let mut command_line = Vec::from([b'"' as u16]);
        command_line.extend(executable.as_os_str().encode_wide());
        command_line.extend(wide(format!("\" {parameters}")));
        let directory = wide(executable.parent().unwrap_or(executable).as_os_str());
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut child = PROCESS_INFORMATION::default();
        if CreateProcessWithTokenW(
            primary.as_raw_handle(),
            LOGON_WITH_PROFILE,
            file.as_ptr(),
            command_line.as_mut_ptr(),
            CREATE_NO_WINDOW,
            null(),
            directory.as_ptr(),
            &startup,
            &mut child,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        CloseHandle(child.hThread);
        CloseHandle(child.hProcess);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_and_mutations_are_mutually_exclusive() {
        let session = SessionWrites::default();
        let first_write = session.begin().unwrap();
        let second_write = session.begin().unwrap();
        assert!(session.restart().is_err());
        drop(first_write);
        assert!(session.restart().is_err());
        drop(second_write);
        let restart = session.restart().unwrap();
        assert!(session.begin().is_err());
        assert!(session.restart().is_err());
        drop(restart);
        assert!(session.begin().is_ok());
    }

    #[test]
    fn child_waits_until_the_previous_window_thread_exits() {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let nonce = crate::leftovers::generate_crypto_nonce(16);
        let (have_lock, wait_for_lock) = channel();
        let (exit_parent, wait_for_exit) = channel();
        let parent = std::thread::spawn({
            let nonce = nonce.clone();
            move || {
                let _lock = restart_lock(&nonce).unwrap();
                have_lock.send(()).unwrap();
                wait_for_exit.recv().unwrap();
            }
        });
        wait_for_lock.recv_timeout(Duration::from_secs(5)).unwrap();
        let (done, child_done) = channel();
        let child = std::thread::spawn(move || {
            done.send(wait_for_restart(&[RESTART_ARG.into(), nonce]))
                .unwrap();
        });
        assert!(child_done.recv_timeout(Duration::from_millis(50)).is_err());
        exit_parent.send(()).unwrap();
        parent.join().unwrap();
        assert!(child_done
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap());
        child.join().unwrap();
        assert!(!wait_for_restart(&[RESTART_ARG.into(), "wrong".into()]).unwrap());
    }
}
