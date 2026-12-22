//! Services and scheduled tasks a removed program left behind.
//!
//! Both keep a program's files in use or start something that is gone, and
//! both need administrator rights to remove. Only entries that run a file from
//! the removed program's own folder count. Drivers are never touched: Windows
//! may not start without one that hooks into a device.

use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, CreateServiceW, DeleteService, OpenSCManagerW,
    OpenServiceW, QueryServiceStatusEx, SC_HANDLE, SERVICE_STATUS, SERVICE_STATUS_PROCESS,
};
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

use crate::leftover_guard::long_key;
use crate::secure_reg::{self, RegTree};

const WIN32_OWN: u32 = 0x10;
const WIN32_SHARE: u32 = 0x20;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn last_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

/// The program a command line starts, when it names a full path.
pub fn command_target(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let command = command.strip_prefix(r"\??\").unwrap_or(command);
    crate::health::startup_target_path(command).map(PathBuf::from)
}

fn runs_from(command: &str, folders: &[String]) -> bool {
    command_target(command).is_some_and(|target| {
        let target = long_key(&target);
        folders
            .iter()
            .any(|folder| target.len() > folder.len() && target.starts_with(&format!("{folder}\\")))
    })
}

/* ---------------------------------------------------------------- services */

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedService {
    pub name: String,
    pub settings: RegTree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundService {
    pub name: String,
    pub display_name: String,
}

/// `HKLM\SYSTEM\ControlSet001\Services`, without the CurrentControlSet link.
fn services_path() -> Option<String> {
    let current: u32 = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\Select")
        .ok()?
        .get_value("Current")
        .ok()?;
    Some(format!(r"HKLM\SYSTEM\ControlSet{current:03}\Services"))
}

/// Services whose program lives in one of `folders` (comparison keys).
pub fn find_services(folders: &[String]) -> Vec<FoundService> {
    let Some(path) = services_path() else { return Vec::new() };
    let Ok(list) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(&path[5..]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for name in list.enum_keys().flatten() {
        let Ok(entry) = list.open_subkey(&name) else { continue };
        let kind: u32 = entry.get_value("Type").unwrap_or(0);
        if kind & (WIN32_OWN | WIN32_SHARE) == 0 {
            continue;
        }
        let command: String = entry.get_value("ImagePath").unwrap_or_default();
        if runs_from(&command, folders) {
            // "@file.dll,-123" names a text inside a file; the plain name is clearer.
            let display_name = entry
                .get_value::<String, _>("DisplayName")
                .ok()
                .filter(|text| !text.trim().is_empty() && !text.starts_with('@'))
                .unwrap_or_else(|| name.clone());
            found.push(FoundService { name, display_name });
        }
    }
    found
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(access: u32) -> Result<Service, std::io::Error> {
    let handle = unsafe { OpenSCManagerW(null(), null(), access) };
    if handle.is_null() {
        return Err(last_error());
    }
    Ok(Service(handle))
}

pub fn service_exists(name: &str) -> bool {
    services_path().is_some_and(|path| secure_reg::exists(&format!("{path}\\{name}")))
}

/// Reads a service's settings after checking again that it runs from one of
/// `folders`.
pub fn save_service(name: &str, folders: &[String]) -> Result<SavedService, String> {
    if name.is_empty() || name.len() > 256 || name.contains(['\\', '/']) {
        return Err("That isn't a service name.".into());
    }
    if !find_services(folders).iter().any(|service| service.name.eq_ignore_ascii_case(name)) {
        return Err(format!("The service {name} doesn't belong to this program."));
    }
    let path = services_path().ok_or("Windows' service list couldn't be read.")?;
    let settings = secure_reg::read_tree(&format!("{path}\\{name}"), false)
        .map_err(|error| format!("The settings of the service {name} couldn't be saved: {error}"))?;
    Ok(SavedService { name: name.to_string(), settings })
}

/// Stops the service and removes its registration.
pub fn remove_service(name: &str) -> std::io::Result<()> {
    const STOP_QUERY_DELETE: u32 = 0x20 | 0x4 | 0x1_0000;
    let manager = manager(0x1)?;
    let handle = unsafe { OpenServiceW(manager.0, wide(name).as_ptr(), STOP_QUERY_DELETE) };
    if handle.is_null() {
        let error = last_error();
        // Already gone.
        return if error.raw_os_error() == Some(1060) { Ok(()) } else { Err(error) };
    }
    let service = Service(handle);
    stop(&service);
    if unsafe { DeleteService(service.0) } == 0 {
        let error = last_error();
        // Marked for deletion already: it goes when its last user closes it.
        if error.raw_os_error() != Some(1072) {
            return Err(error);
        }
    }
    Ok(())
}

fn stop(service: &Service) {
    let state = || {
        let mut status: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
        let mut needed = 0u32;
        let ok = unsafe {
            QueryServiceStatusEx(
                service.0,
                0,
                std::ptr::addr_of_mut!(status).cast(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        };
        (ok != 0).then_some(status.dwCurrentState)
    };
    const STOPPED: u32 = 1;
    if state().is_none_or(|state| state == STOPPED) {
        return;
    }
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    unsafe { ControlService(service.0, 1, &mut status) };
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if state().is_none_or(|state| state == STOPPED) {
            // The process may need a moment to let go of its files.
            std::thread::sleep(Duration::from_millis(300));
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Registers a saved service again. It isn't started: it starts the way it
/// always did, for most services at the next restart.
pub fn restore_service(saved: &SavedService) -> Result<(), String> {
    let settings = &saved.settings;
    let text = |name: &str| settings.string_value(name).filter(|value| !value.is_empty());
    let command = text("ImagePath").ok_or("The saved service has no program.")?;
    let kind = settings.dword_value("Type").unwrap_or(WIN32_OWN);
    if kind & (WIN32_OWN | WIN32_SHARE) == 0 {
        return Err("Only ordinary services can be put back.".into());
    }
    let manager = manager(0x1 | 0x2).map_err(|error| error.to_string())?;
    let command = wide(&command);
    let shown = wide(&text("DisplayName").unwrap_or_else(|| saved.name.clone()));
    let account = text("ObjectName").map(|name| wide(&name));
    let handle = unsafe {
        CreateServiceW(
            manager.0,
            wide(&saved.name).as_ptr(),
            shown.as_ptr(),
            0x1,
            kind,
            settings.dword_value("Start").unwrap_or(3),
            settings.dword_value("ErrorControl").unwrap_or(1),
            command.as_ptr(),
            null(),
            null_mut(),
            null(),
            account.as_ref().map_or(null(), |name| name.as_ptr()),
            null(),
        )
    };
    if handle.is_null() {
        let error = last_error();
        return Err(match error.raw_os_error() {
            Some(1073) => format!("A service called {} is already there.", saved.name),
            Some(1072) => format!("Restart your PC, then put {} back.", saved.name),
            _ => format!("The service {} couldn't be registered: {error}", saved.name),
        });
    }
    drop(Service(handle));
    let path = services_path().ok_or("Windows' service list couldn't be read.")?;
    secure_reg::merge_tree(&format!("{path}\\{}", saved.name), settings, false)
        .map_err(|error| format!("Some settings of {} couldn't be put back: {error}", saved.name))
}

/* ------------------------------------------------------------------- tasks */

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTask {
    /// `\Acme\Update`
    pub path: String,
    pub xml: String,
    pub security: Option<String>,
}

/// Programs a task runs. `None` when it does anything besides running
/// programs, so a mixed task is never treated as a leftover.
fn task_programs(xml: &str) -> Option<Vec<String>> {
    let actions = between(xml, "<Actions", "</Actions>")?;
    if ["<ComHandler", "<SendEmail", "<ShowMessage"].iter().any(|tag| actions.contains(tag)) {
        return None;
    }
    let mut programs = Vec::new();
    let mut rest = actions;
    while let Some(start) = rest.find("<Command>") {
        let after = &rest[start + 9..];
        let end = after.find("</Command>")?;
        programs.push(unescape(after[..end].trim()));
        rest = &after[end..];
    }
    (!programs.is_empty() && programs.len() == actions.matches("<Exec").count()).then_some(programs)
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)?;
    let to = text[from..].find(end)? + from;
    Some(&text[from..to])
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn task_belongs(path: &str, xml: &str, folders: &[String]) -> bool {
    !path.to_ascii_lowercase().starts_with(r"\microsoft\")
        && task_programs(xml).is_some_and(|programs| {
            programs.iter().all(|program| {
                let program = program.trim_matches('"');
                runs_from(&format!("\"{program}\""), folders)
            })
        })
}

mod com {
    use windows::core::{Result, BSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler};
    use windows::Win32::System::Variant::VARIANT;

    pub struct Scheduler {
        pub service: Option<ITaskService>,
        uninitialize: bool,
    }

    impl Scheduler {
        pub fn connect() -> Result<Self> {
            unsafe {
                let uninitialize = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
                let mut scheduler = Self { service: None, uninitialize };
                let service: ITaskService =
                    CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
                let empty = VARIANT::default();
                service.Connect(&empty, &empty, &empty, &empty)?;
                scheduler.service = Some(service);
                Ok(scheduler)
            }
        }

        pub fn folder(&self, path: &str) -> Result<ITaskFolder> {
            let service = self.service.as_ref().expect("connected");
            unsafe { service.GetFolder(&BSTR::from(path)) }
        }
    }

    impl Drop for Scheduler {
        fn drop(&mut self) {
            self.service = None;
            if self.uninitialize {
                unsafe { CoUninitialize() };
            }
        }
    }
}

fn text(value: &windows::core::BSTR) -> String {
    String::from_utf16_lossy(value)
}

/// Scheduled tasks that only run programs from `folders`.
pub fn find_tasks(folders: &[String]) -> Vec<String> {
    use windows::Win32::System::TaskScheduler::ITaskFolder;
    use windows::Win32::System::Variant::VARIANT;

    fn look(folder: &ITaskFolder, folders: &[String], depth: usize, found: &mut Vec<String>) {
        if depth > 8 || found.len() > 200 {
            return;
        }
        unsafe {
            if let Ok(tasks) = folder.GetTasks(1) {
                for index in 1..=tasks.Count().unwrap_or(0) {
                    let Ok(task) = tasks.get_Item(&VARIANT::from(index)) else { continue };
                    let (Ok(path), Ok(xml)) = (task.Path(), task.Xml()) else { continue };
                    let path = text(&path);
                    if task_belongs(&path, &text(&xml), folders) {
                        found.push(path);
                    }
                }
            }
            if let Ok(children) = folder.GetFolders(0) {
                for index in 1..=children.Count().unwrap_or(0) {
                    let Ok(child) = children.get_Item(&VARIANT::from(index)) else { continue };
                    let is_windows = child
                        .Path()
                        .is_ok_and(|path| text(&path).eq_ignore_ascii_case(r"\Microsoft"));
                    if !is_windows {
                        look(&child, folders, depth + 1, found);
                    }
                }
            }
        }
    }

    let mut found = Vec::new();
    if folders.is_empty() {
        return found;
    }
    if let Ok(scheduler) = com::Scheduler::connect() {
        if let Ok(root) = scheduler.folder("\\") {
            look(&root, folders, 0, &mut found);
        }
    }
    found
}

/// True as well when Windows can't say, so nothing is dropped by mistake.
pub fn task_exists(path: &str) -> bool {
    let Ok(scheduler) = com::Scheduler::connect() else { return true };
    let Ok(root) = scheduler.folder("\\") else { return true };
    const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
    const NO_FOLDER: i32 = 0x8007_0003_u32 as i32;
    // Let go of the task here: as part of the last expression it would outlive
    // `scheduler`, and be released after COM has shut down.
    let found = unsafe { root.GetTask(&windows::core::BSTR::from(path)) }.map(|_| ());
    found.map_or_else(|error| !matches!(error.code().0, NOT_FOUND | NO_FOLDER), |()| true)
}

/// Reads a task after checking again that it belongs to the program.
pub fn save_task(path: &str, folders: &[String]) -> Result<SavedTask, String> {
    let failed = |error: windows::core::Error| {
        format!("The scheduled task {path} couldn't be saved: {}", error.message())
    };
    let scheduler = com::Scheduler::connect().map_err(failed)?;
    let task = unsafe {
        scheduler.folder("\\").map_err(failed)?.GetTask(&windows::core::BSTR::from(path))
    }
    .map_err(failed)?;
    let xml = text(&unsafe { task.Xml() }.map_err(failed)?);
    if !task_belongs(path, &xml, folders) {
        return Err(format!("The scheduled task {path} doesn't belong to this program."));
    }
    const OWNER_GROUP_DACL: i32 = 7;
    let security = unsafe { task.GetSecurityDescriptor(OWNER_GROUP_DACL) }
        .ok()
        .map(|rules| text(&rules));
    Ok(SavedTask { path: path.to_string(), xml, security })
}

/// Stops and deletes a task. The error is a Windows error code.
pub fn remove_task(path: &str) -> Result<(), i32> {
    let code = |error: windows::core::Error| error.code().0 & 0xffff;
    let scheduler = com::Scheduler::connect().map_err(code)?;
    let root = scheduler.folder("\\").map_err(code)?;
    let name = windows::core::BSTR::from(path);
    unsafe {
        if let Ok(task) = root.GetTask(&name) {
            let _ = task.Stop(0);
        }
        root.DeleteTask(&name, 0).map_err(code)?;
        // Tidy the program's own, now empty, task folder. Windows refuses to
        // delete one that still holds something.
        if let Some((folder, _)) = path.rsplit_once('\\').filter(|(folder, _)| !folder.is_empty()) {
            let _ = root.DeleteFolder(&windows::core::BSTR::from(folder), 0);
        }
    }
    Ok(())
}

pub fn restore_task(saved: &SavedTask) -> Result<(), String> {
    use windows::core::BSTR;
    use windows::Win32::System::TaskScheduler::{TASK_CREATE, TASK_LOGON_NONE};
    use windows::Win32::System::Variant::VARIANT;
    let failed = |error: windows::core::Error| {
        format!("The scheduled task {} couldn't be put back: {}", saved.path, error.message())
    };
    let scheduler = com::Scheduler::connect().map_err(failed)?;
    let root = scheduler.folder("\\").map_err(failed)?;
    let empty = VARIANT::default();
    let security = saved
        .security
        .as_deref()
        .map(|text| VARIANT::from(BSTR::from(text)))
        .unwrap_or_default();
    unsafe {
        // The registration also recreates the task's folder.
        root.RegisterTask(
            &BSTR::from(saved.path.as_str()),
            &BSTR::from(saved.xml.as_str()),
            TASK_CREATE.0 as i32,
            &empty,
            &empty,
            TASK_LOGON_NONE,
            &security,
        )
        .or_else(|_| {
            root.RegisterTask(
                &BSTR::from(saved.path.as_str()),
                &BSTR::from(saved.xml.as_str()),
                TASK_CREATE.0 as i32,
                &empty,
                &empty,
                TASK_LOGON_NONE,
                &empty,
            )
        })
        .map(|_| ())
        .map_err(failed)
    }
}

/// Whether a start-with-Windows command is a leftover: its program is gone,
/// or is in a folder that is being removed.
pub fn startup_is_leftover(command: &str, folders: &[String]) -> bool {
    command_target(command).is_some_and(|target| {
        runs_from(command, folders)
            || (!Path::new(&target).exists() && !on_missing_drive(&target.to_string_lossy()))
    })
}

/// A program on a drive that isn't plugged in, or on a network share, isn't
/// gone just because it can't be seen.
pub fn on_missing_drive(path: &str) -> bool {
    let path = path.trim().trim_matches('"');
    if path.starts_with(r"\\") {
        return true;
    }
    match path.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => {
            !Path::new(&format!("{}:\\", *letter as char)).exists()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(actions: &str) -> String {
        format!("<Task><Actions Context=\"Author\">{actions}</Actions></Task>")
    }

    #[test]
    fn a_task_belongs_only_when_every_program_does() {
        let folders = vec![r"c:\nowhere\acme".to_string()];
        let ours = r"<Exec><Command>C:\Nowhere\Acme\up.exe</Command></Exec>";
        let quoted = r"<Exec><Command>&quot;C:\Nowhere\Acme\up date.exe&quot;</Command></Exec>";
        let other = r"<Exec><Command>C:\Windows\System32\cmd.exe</Command></Exec>";
        assert!(task_belongs(r"\Acme", &xml(ours), &folders));
        assert!(task_belongs(r"\Acme", &xml(quoted), &folders));
        assert!(!task_belongs(r"\Acme", &xml(&format!("{ours}{other}")), &folders));
        assert!(!task_belongs(r"\Acme", &xml(&format!("{ours}<ComHandler/>")), &folders));
        assert!(!task_belongs(r"\Microsoft\Windows\Acme", &xml(ours), &folders));
        assert!(!task_belongs(r"\Acme", &xml(""), &folders));
        assert!(!task_belongs(r"\Acme", &xml("<Exec></Exec>"), &folders));
    }

    #[test]
    fn a_program_on_an_unplugged_drive_is_not_gone() {
        let missing = (b'A'..=b'Z')
            .rev()
            .map(char::from)
            .find(|letter| !Path::new(&format!("{letter}:\\")).exists())
            .unwrap();
        assert!(!startup_is_leftover(&format!(r"{missing}:\Acme\acme.exe"), &[]));
        assert!(!startup_is_leftover(r"\\server\share\acme.exe", &[]));
        assert!(startup_is_leftover(r"C:\Nowhere at all\acme.exe", &[]));
    }

    #[test]
    fn a_sibling_folder_with_a_longer_name_is_not_ours() {
        let folders = vec![r"c:\nowhere\acme".to_string()];
        assert!(runs_from(r#""C:\Nowhere\Acme\svc.exe" -k"#, &folders));
        assert!(!runs_from(r"C:\Nowhere\Acme2\svc.exe", &folders));
        assert!(!runs_from(r"C:\Windows\System32\svchost.exe -k acme", &folders));
        assert!(!runs_from("svc.exe", &folders));
    }
}
