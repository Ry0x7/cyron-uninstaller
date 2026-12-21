//! Starting a vendor uninstaller and knowing when it has really finished.
//!
//! Two things make this more than "spawn and wait":
//!
//! - Most programs installed for everyone need administrator rights to
//!   uninstall. Windows refuses a plain start with error 740, so the same
//!   validated command is started again through Windows' own permission
//!   prompt. Cyron never raises its own rights for this.
//! - Many uninstallers copy themselves to a temporary folder, start the copy
//!   and exit at once. The process Cyron started is then gone while the real
//!   uninstaller is still asking its first question, so its helpers are
//!   followed too.

use std::collections::HashSet;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessId, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub enum Launch {
    Started(Running),
    /// The user said no to Windows' permission prompt.
    PermissionDeclined,
}

pub enum Running {
    Plain(Child),
    Elevated(OwnedProcess),
}

pub struct OwnedProcess(HANDLE);

// The handle is owned by this value and only used through `&self` calls that
// Windows allows from any thread.
unsafe impl Send for OwnedProcess {}

impl Drop for OwnedProcess {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Starts the command, asking Windows for permission only when Windows says
/// the program needs it.
pub fn launch(executable: &str, arguments: &[String]) -> Result<Launch, String> {
    let folder = Path::new(executable).parent().filter(|folder| folder.is_dir());
    let mut command = Command::new(executable);
    command.args(arguments);
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    match command.spawn() {
        Ok(child) => Ok(Launch::Started(Running::Plain(child))),
        Err(error) if error.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED as i32) => {
            launch_with_prompt(executable, arguments, folder)
        }
        Err(error) => Err(format!("Failed to launch uninstaller: {error}")),
    }
}

fn launch_with_prompt(
    executable: &str,
    arguments: &[String],
    folder: Option<&Path>,
) -> Result<Launch, String> {
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let verb = wide("runas");
    let file = wide(executable);
    let parameters = wide(&command_line(arguments));
    let folder = folder.map(|folder| wide(&folder.to_string_lossy()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: parameters.as_ptr(),
        lpDirectory: folder.as_ref().map_or(std::ptr::null(), |folder| folder.as_ptr()),
        nShow: SW_SHOWNORMAL,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = unsafe { GetLastError() };
        if error == ERROR_CANCELLED {
            return Ok(Launch::PermissionDeclined);
        }
        return Err(format!(
            "Failed to launch uninstaller as administrator: {}",
            std::io::Error::from_raw_os_error(error as i32)
        ));
    }
    if info.hProcess.is_null() {
        return Err("Windows started the uninstaller but wouldn't let Cyron follow it.".into());
    }
    Ok(Launch::Started(Running::Elevated(OwnedProcess(info.hProcess))))
}

/// Joins arguments the way Windows programs split them again.
fn command_line(arguments: &[String]) -> String {
    let mut line = String::new();
    for argument in arguments {
        if !line.is_empty() {
            line.push(' ');
        }
        let quote = argument.is_empty() || argument.contains([' ', '\t', '"']);
        if !quote {
            line.push_str(argument);
            continue;
        }
        line.push('"');
        let mut slashes = 0;
        for character in argument.chars() {
            match character {
                '\\' => slashes += 1,
                '"' => {
                    line.push_str(&"\\".repeat(slashes * 2 + 1));
                    slashes = 0;
                    line.push('"');
                    continue;
                }
                _ => {
                    line.push_str(&"\\".repeat(slashes));
                    slashes = 0;
                    line.push(character);
                    continue;
                }
            }
        }
        line.push_str(&"\\".repeat(slashes * 2));
        line.push('"');
    }
    line
}

impl Running {
    pub fn id(&self) -> u32 {
        match self {
            Self::Plain(child) => child.id(),
            Self::Elevated(process) => unsafe { GetProcessId(process.0) },
        }
    }

    /// The exit code once the process has ended, or `None` while it runs.
    pub fn try_wait(&mut self) -> Result<Option<i32>, String> {
        match self {
            Self::Plain(child) => child
                .try_wait()
                .map(|status| status.map(|status| status.code().unwrap_or(-1)))
                .map_err(|error| format!("Error while monitoring uninstaller process: {error}")),
            Self::Elevated(process) => unsafe {
                if WaitForSingleObject(process.0, 0) != WAIT_OBJECT_0 {
                    return Ok(None);
                }
                let mut code = 0u32;
                if GetExitCodeProcess(process.0, &mut code) == 0 {
                    return Ok(Some(-1));
                }
                Ok(Some(code as i32))
            },
        }
    }

    pub fn stop(&mut self) {
        match self {
            Self::Plain(child) => {
                let _ = child.kill();
            }
            Self::Elevated(process) => unsafe {
                TerminateProcess(process.0, 1);
            },
        }
    }
}

/// The uninstaller and every process it has started so far. Only used to
/// wait: nothing in here is ever ended.
pub struct Family {
    members: HashSet<u32>,
}

impl Family {
    pub fn of(root: u32) -> Self {
        Self { members: HashSet::from([root]) }
    }

    /// Notes newly started helpers and says how many members still run.
    pub fn refresh(&mut self) -> usize {
        let running = running_processes();
        adopt(&mut self.members, &running);
        running.iter().filter(|(pid, _)| self.members.contains(pid)).count()
    }

    /// Waits for helpers to end. Stops early once the program is no longer
    /// listed: a goodbye page left open in a browser must not hold things up.
    pub fn wait(&mut self, mut still_listed: impl FnMut() -> bool, limit: Duration) {
        let started = Instant::now();
        while self.refresh() > 0 && started.elapsed() < limit && still_listed() {
            std::thread::sleep(Duration::from_millis(400));
        }
    }
}

/// Adds every process whose parent is already a member, however deep.
fn adopt(members: &mut HashSet<u32>, running: &[(u32, u32)]) {
    loop {
        let before = members.len();
        for (pid, parent) in running {
            if *pid != 0 && members.contains(parent) {
                members.insert(*pid);
            }
        }
        if members.len() == before {
            break;
        }
    }
}

/// `(process, parent)` for everything running now.
fn running_processes() -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_are_followed_however_deep_and_strangers_are_not() {
        let mut members = HashSet::from([10]);
        // 30's parent 20 is listed after it, as Windows may do.
        adopt(&mut members, &[(30, 20), (20, 10), (40, 99), (0, 10)]);
        assert_eq!(members, HashSet::from([10, 20, 30]));
        // The first process is gone; its helper's children still count.
        adopt(&mut members, &[(30, 20), (50, 30)]);
        assert!(members.contains(&50));
    }

    #[test]
    fn arguments_survive_being_joined() {
        let join = |list: &[&str]| {
            command_line(&list.iter().map(|one| one.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(join(&["/S", "/X{1234}"]), "/S /X{1234}");
        assert_eq!(join(&[r"/D=C:\My App\"]), r#""/D=C:\My App\\""#);
        assert_eq!(join(&[r#"say "hi""#, ""]), r#""say \"hi\"" """#);
    }

    #[test]
    fn a_missing_program_is_an_error_not_a_prompt() {
        assert!(launch(r"C:\nowhere\uninstall.exe", &[]).is_err());
    }

    #[test]
    fn follows_a_real_process_to_its_exit_code() {
        let shell = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
        let Ok(Launch::Started(mut running)) = launch(&shell, &["/c".into(), "exit 7".into()]) else {
            panic!("cmd.exe should start");
        };
        let started = Instant::now();
        let code = loop {
            if let Some(code) = running.try_wait().unwrap() {
                break code;
            }
            assert!(started.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(code, 7);
    }
}
